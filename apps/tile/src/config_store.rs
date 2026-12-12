//! Loading and atomically persisting the user [`Config`].
//!
//! The store never panics: a missing or corrupt file falls back to
//! [`Config::default`] so the tray app always starts. Fields are read one at a
//! time, so a single bad value resets only itself. An unreadable or partially
//! reset file is moved aside first (keeping the newest [`MAX_BACKUPS`] backups
//! across all backup kinds), so recovering never costs the user their only
//! copy. A file written by a newer Tile schema is left untouched on disk until
//! the user commits a settings change, at which point it is backed up to
//! `config.v<N>-backup-<timestamp>.json` before saving. Saves are atomic — the
//! JSON is written to a uniquely named sibling temp file, flushed to disk, and
//! then renamed over the real file, so a crash mid-write cannot leave an
//! unparseable config behind.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use directories::ProjectDirs;
use tile_core::{Config, CONFIG_FILE_NAME, CONFIG_SCHEMA_VERSION};

use crate::build_kind::BuildKind;

/// Resolves the platform config directory for Tile, e.g.
/// `%APPDATA%\Tile\Tile\config` on Windows and
/// `~/Library/Application Support/dev.Tile.Tile` on macOS.
///
/// A development build resolves to a *sibling* directory (`Tile-Development`)
/// instead, so running from a checkout can never rewrite — or be confused
/// with — the config of the copy the user installed. It is a separate
/// top-level directory rather than a subdirectory so that removing one leaves
/// the other untouched.
pub fn resolve_config_dir(kind: BuildKind) -> Option<PathBuf> {
    ProjectDirs::from("dev", "Tile", kind.project_app_name())
        .map(|dirs| dirs.config_dir().to_path_buf())
}

/// Full path to the config file inside `dir`.
pub fn config_file_path(dir: &Path) -> PathBuf {
    dir.join(CONFIG_FILE_NAME)
}

/// How a config load turned out, alongside the resulting [`Config`].
///
/// The distinction matters for first-run detection. Every outcome yields a
/// usable config, but only [`ConfigOrigin::Missing`] means Tile has genuinely
/// never run here. A corrupt or unreadable config belongs to someone who has
/// used Tile before, and re-onboarding them would be wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigOrigin {
    /// No config file exists. This is a first run.
    Missing,
    /// A config file was read and parsed.
    Loaded,
    /// A config file exists but could not be read or parsed.
    Corrupt,
}

/// Why a config file could not be loaded as-is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryKind {
    /// The file could not be read or parsed at all; Tile started from
    /// defaults.
    Corrupt,
    /// The file parsed, but some fields could not be read and were reset to
    /// their defaults.
    PartialReset,
    /// The file was written by a newer Tile. What this build understands was
    /// loaded into memory, and the file on disk is left untouched until a
    /// settings change is committed here.
    NewerVersion,
}

/// What happened to a config file that could not be fully read.
///
/// For [`RecoveryKind::Corrupt`] and [`RecoveryKind::PartialReset`], the old
/// file is moved aside immediately and `backup_path` is `None` only when that
/// backup failed (blocking saves for the session). For
/// [`RecoveryKind::NewerVersion`], the file stays untouched on disk until the
/// first settings save creates a versioned backup, so `backup_path` starts as
/// `None` and is populated once that deferred backup runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigRecovery {
    pub kind: RecoveryKind,
    /// Exact JSON field paths that could not be read and fell back to defaults
    /// (or were cleared, for unreadable shortcuts). Empty for
    /// [`RecoveryKind::Corrupt`] (where the whole file was unreadable) and for
    /// a [`RecoveryKind::NewerVersion`] file whose known fields all parsed.
    pub reset_fields: Vec<String>,
    /// The file's declared `schemaVersion` when `kind` is
    /// [`RecoveryKind::NewerVersion`].
    pub schema_version: Option<u32>,
    /// Where the original file was kept, or `None` when it has not been backed
    /// up yet (`NewerVersion` untouched on disk) or could not be moved aside
    /// (`Corrupt` / `PartialReset`, in which case nothing may be saved over it
    /// this session).
    pub backup_path: Option<PathBuf>,
}

/// How many config backups (`config.corrupt-*` and `config.v<N>-backup-*`) are
/// kept in total; older ones are deleted.
pub const MAX_BACKUPS: usize = 5;

/// A loaded [`Config`] and the [`ConfigOrigin`] it came from.
#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub config: Config,
    pub origin: ConfigOrigin,
    /// Set when an existing file could not be loaded as-is.
    pub recovery: Option<ConfigRecovery>,
}

impl LoadedConfig {
    /// Whether this load represents a genuine first run.
    pub fn is_first_run(&self) -> bool {
        self.origin == ConfigOrigin::Missing
    }
}

/// Loads the config from `dir`, never failing. A missing file yields
/// [`Config::default`].
///
/// Fields are read one at a time, so a wrong-typed value resets only itself.
/// A file that cannot be read at all or has fields that had to be reset is
/// moved aside to `config.corrupt-<unix-seconds>.json` before this returns,
/// and replaced with the recovered config. A file from a newer schema version
/// is left untouched on disk until a settings change is saved. See
/// [`ConfigRecovery`].
pub fn load_from_dir(dir: &Path) -> LoadedConfig {
    let path = config_file_path(dir);
    let (mut config, origin, recovery) = match fs::read_to_string(&path) {
        Ok(contents) => match Config::from_json_lenient(&contents) {
            Ok(loaded) => {
                if !loaded.migration_notes.is_empty() {
                    log::info!(
                        "migrated config at {} ({})",
                        path.display(),
                        loaded.migration_notes.join("; ")
                    );
                }
                if !loaded.reset_fields.is_empty() {
                    log::warn!(
                        "config at {} has unreadable settings ({}); reset them to defaults",
                        path.display(),
                        loaded.reset_fields.join(", ")
                    );
                }
                let recovery = if loaded.is_newer_schema() {
                    log::warn!(
                        "config at {} has schema version {}, newer than the supported {}; \
                         loading what this build understands and leaving the file untouched \
                         until settings are changed",
                        path.display(),
                        loaded.schema_version,
                        CONFIG_SCHEMA_VERSION
                    );
                    Some(ConfigRecovery {
                        kind: RecoveryKind::NewerVersion,
                        reset_fields: loaded.reset_fields,
                        schema_version: Some(loaded.schema_version),
                        backup_path: None,
                    })
                } else if !loaded.reset_fields.is_empty() {
                    Some(back_up(
                        dir,
                        &path,
                        RecoveryKind::PartialReset,
                        loaded.reset_fields,
                    ))
                } else {
                    None
                };
                (loaded.config, ConfigOrigin::Loaded, recovery)
            }
            Err(err) => {
                log::warn!(
                    "config at {} is corrupt ({err}); falling back to defaults",
                    path.display()
                );
                let recovery = back_up(dir, &path, RecoveryKind::Corrupt, Vec::new());
                (Config::default(), ConfigOrigin::Corrupt, Some(recovery))
            }
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            log::info!("no config at {}; using defaults", path.display());
            (Config::default(), ConfigOrigin::Missing, None)
        }
        Err(err) => {
            log::warn!(
                "could not read config at {} ({err}); using defaults",
                path.display()
            );
            let recovery = back_up(dir, &path, RecoveryKind::Corrupt, Vec::new());
            (Config::default(), ConfigOrigin::Corrupt, Some(recovery))
        }
    };

    if let Some(recovery) = &recovery {
        // Whoever owned an unreadable file has used Tile before; the welcome
        // walkthrough is not owed to them on this launch or the next. A file
        // that was read field by field keeps its own `orientationShown`.
        if recovery.kind == RecoveryKind::Corrupt {
            config.orientation_shown = true;
        }
        // For Corrupt and PartialReset, put a readable config in place once
        // the old file is safely aside so the next launch neither repeats this
        // notice nor mistakes the user for a first run. NewerVersion files
        // stay untouched on disk until the user explicitly changes a setting.
        if recovery.kind != RecoveryKind::NewerVersion && recovery.backup_path.is_some() {
            if let Err(err) = save_to_dir(dir, &config) {
                log::error!("could not write the recovered config after backing up: {err}");
            }
        }
    }
    LoadedConfig {
        config,
        origin,
        recovery,
    }
}

/// Moves a corrupt or partially reset config out of the way so it survives the
/// next save, then trims old backups.
fn back_up(
    dir: &Path,
    path: &Path,
    kind: RecoveryKind,
    reset_fields: Vec<String>,
) -> ConfigRecovery {
    let backup = unused_backup_path(dir, backup_file_name(unix_seconds()));
    let backup_path = match fs::rename(path, &backup) {
        Ok(()) => {
            log::warn!("moved the original config to {}", backup.display());
            Some(backup)
        }
        Err(rename_err) => match fs::copy(path, &backup) {
            Ok(_) => {
                log::warn!(
                    "could not move the original config ({rename_err}); copied it to {}",
                    backup.display()
                );
                Some(backup)
            }
            Err(copy_err) => {
                log::error!(
                    "could not back up the original config at {} (move: {rename_err}; \
                     copy: {copy_err}); settings will not be saved this session",
                    path.display()
                );
                None
            }
        },
    };
    if let Some(keep) = &backup_path {
        prune_backups(dir, keep);
    }
    ConfigRecovery {
        kind,
        reset_fields,
        schema_version: None,
        backup_path,
    }
}

/// Backs up an untouched newer-schema `config.json` in `dir` to
/// `config.v<schema_version>-backup-<timestamp>.json`, atomically writes
/// `config` over `config.json`, and prunes older backups past [`MAX_BACKUPS`].
///
/// If `config.json` no longer exists on disk, writes `config` directly and
/// returns `Ok(None)`. If backing up fails, `config.json` is never touched. If
/// writing `config` fails after creating the backup, the redundant backup is
/// removed so repeated failed saves neither litter the directory nor prune
/// older backups, leaving `config.json` intact for a later retry.
pub fn save_replacing_newer_version(
    dir: &Path,
    schema_version: u32,
    config: &Config,
) -> io::Result<Option<PathBuf>> {
    let path = config_file_path(dir);
    let backup = match fs::read(&path) {
        Ok(bytes) => {
            let backup = unused_backup_path(
                dir,
                versioned_backup_file_name(schema_version, unix_seconds()),
            );
            write_synced(&backup, &bytes)?;
            Some(backup)
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(err),
    };
    if let Err(err) = save_to_dir(dir, config) {
        if let Some(backup) = backup {
            let _ = fs::remove_file(&backup);
        }
        return Err(err);
    }
    if let Some(backup) = &backup {
        log::warn!(
            "backed up newer-schema (v{schema_version}) config to {}",
            backup.display()
        );
        prune_backups(dir, backup);
    }
    Ok(backup)
}

fn split_config_file_name() -> (&'static str, Option<&'static str>) {
    let path = Path::new(CONFIG_FILE_NAME);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("config");
    let ext = path.extension().and_then(|ext| ext.to_str());
    (stem, ext)
}

fn format_backup_name(tag: &str) -> String {
    let (stem, ext) = split_config_file_name();
    match ext {
        Some(ext) => format!("{stem}.{tag}.{ext}"),
        None => format!("{stem}.{tag}"),
    }
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn parse_timestamp_and_suffix(rest: &str) -> Option<(u64, u32)> {
    match rest.split_once('-') {
        Some((ts, n)) if is_ascii_digits(ts) && is_ascii_digits(n) => {
            Some((ts.parse().ok()?, n.parse().ok()?))
        }
        None if is_ascii_digits(rest) => Some((rest.parse().ok()?, 0)),
        _ => None,
    }
}

/// Sort key for a backup file name: `(timestamp, same-second suffix)`, or
/// `None` for anything that is not one of our backups.
///
/// Matches both `config.corrupt-<ts>[-<n>].json` and
/// `config.v<version>-backup-<ts>[-<n>].json`.
fn backup_sort_key(name: &str) -> Option<(u64, u32)> {
    let (stem, ext) = split_config_file_name();
    let rest = name.strip_prefix(stem)?.strip_prefix('.')?;
    let body = match ext {
        Some(ext) => rest.strip_suffix(ext)?.strip_suffix('.')?,
        None => rest,
    };
    if let Some(ts_part) = body.strip_prefix("corrupt-") {
        return parse_timestamp_and_suffix(ts_part);
    }
    if let Some(after_v) = body.strip_prefix('v') {
        let (version, ts_part) = after_v.split_once("-backup-")?;
        if !is_ascii_digits(version) {
            return None;
        }
        let _: u32 = version.parse().ok()?;
        return parse_timestamp_and_suffix(ts_part);
    }
    None
}

/// Keeps `keep` plus the newest `MAX_BACKUPS - 1` other backups in `dir`, so
/// the cap holds even if the clock moved backwards since older backups.
fn prune_backups(dir: &Path, keep: &Path) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => {
            log::warn!("could not list config backups to prune: {err}");
            return;
        }
    };
    let mut backups: Vec<((u64, u32), PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let key = backup_sort_key(entry.file_name().to_str()?)?;
            Some((key, entry.path()))
        })
        .filter(|(_, path)| path != keep)
        .collect();
    backups.sort_by_key(|(key, _)| std::cmp::Reverse(*key));
    for (_, path) in backups.into_iter().skip(MAX_BACKUPS.saturating_sub(1)) {
        match fs::remove_file(&path) {
            Ok(()) => log::info!("removed old config backup {}", path.display()),
            Err(err) => log::warn!(
                "could not remove old config backup {}: {err}",
                path.display()
            ),
        }
    }
}

/// The backup name for a corrupt or partially reset config found at
/// `timestamp`, e.g. `config.corrupt-1767225600.json`.
pub fn backup_file_name(timestamp: u64) -> String {
    format_backup_name(&format!("corrupt-{timestamp}"))
}

/// The backup name for a newer-schema config (`schemaVersion = N`) backed up
/// at `timestamp`, e.g. `config.v3-backup-1767225600.json`.
pub fn versioned_backup_file_name(schema_version: u32, timestamp: u64) -> String {
    format_backup_name(&format!("v{schema_version}-backup-{timestamp}"))
}

/// A backup path in `dir` that does not exist yet. Two backups created in the
/// same second must not have the second one replace the first.
fn unused_backup_path(dir: &Path, base_name: String) -> PathBuf {
    let first = dir.join(&base_name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = base_name
        .rsplit_once('.')
        .unwrap_or((base_name.as_str(), ""));
    (1u32..)
        .map(|n| {
            if ext.is_empty() {
                dir.join(format!("{stem}-{n}"))
            } else {
                dir.join(format!("{stem}-{n}.{ext}"))
            }
        })
        .find(|candidate| !candidate.exists())
        .unwrap_or(first)
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// A temp file name no other save — in this process or another — is using.
fn unique_temp_path(dir: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    dir.join(format!(
        "{CONFIG_FILE_NAME}.{}-{nanos}-{n}.tmp",
        std::process::id()
    ))
}

/// Serializes `config` and writes it atomically into `dir`, creating the
/// directory if necessary.
pub fn save_to_dir(dir: &Path, config: &Config) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let json = config
        .to_json()
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?;

    let final_path = config_file_path(dir);
    let tmp_path = unique_temp_path(dir);

    let result = write_synced(&tmp_path, json.as_bytes())
        // `rename` replaces the destination atomically on both Windows and Unix.
        .and_then(|()| fs::rename(&tmp_path, &final_path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

/// Writes `bytes` to a new file at `path` and flushes it to disk, so the
/// rename that follows can never publish a file whose contents are still only
/// in the OS cache. Removes any partial file if writing or syncing fails.
fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    let result = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A throwaway directory under the OS temp dir, cleaned up on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let dir = env::temp_dir().join(format!("tile-cfg-test-{pid}-{n}"));
            fs::create_dir_all(&dir).expect("create temp dir");
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_file_yields_defaults() {
        let dir = TempDir::new();
        assert_eq!(load_from_dir(&dir.0).config, Config::default());
    }

    #[test]
    fn corrupt_file_yields_defaults() {
        let dir = TempDir::new();
        fs::write(config_file_path(&dir.0), b"{ not json ]").unwrap();
        let config = load_from_dir(&dir.0).config;
        assert_eq!(
            config,
            Config {
                orientation_shown: true,
                ..Config::default()
            }
        );
    }

    fn backups_in(dir: &Path) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| backup_sort_key(name).is_some())
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn backup_names_carry_the_timestamp() {
        assert_eq!(
            backup_file_name(1_767_225_600),
            "config.corrupt-1767225600.json"
        );
        assert_eq!(
            versioned_backup_file_name(3, 1_767_225_600),
            "config.v3-backup-1767225600.json"
        );
    }

    #[test]
    fn a_corrupt_config_is_backed_up_byte_for_byte() {
        let dir = TempDir::new();
        let broken = b"{ \"gap\": 12, oops";
        fs::write(config_file_path(&dir.0), broken).unwrap();

        let loaded = load_from_dir(&dir.0);

        let backup = loaded
            .recovery
            .as_ref()
            .and_then(|recovery| recovery.backup_path.clone())
            .expect("the corrupt file should have been backed up");
        assert_eq!(backups_in(&dir.0), vec![backup.clone()]);
        assert_eq!(fs::read(&backup).unwrap(), broken);
    }

    #[test]
    fn saving_after_a_corrupt_load_leaves_the_backup_alone() {
        let dir = TempDir::new();
        let broken = b"not json at all";
        fs::write(config_file_path(&dir.0), broken).unwrap();
        let loaded = load_from_dir(&dir.0);
        let backup = loaded.recovery.unwrap().backup_path.unwrap();

        let config = Config {
            gaps: tile_core::Gaps::uniform(7.0),
            ..loaded.config
        };
        save_to_dir(&dir.0, &config).unwrap();

        assert_eq!(fs::read(&backup).unwrap(), broken);
        assert_eq!(load_from_dir(&dir.0).config, config);
    }

    /// The fresh defaults written in place of the broken file mean the next
    /// launch is an ordinary one: no second notice, no second backup, and no
    /// first-run welcome.
    #[test]
    fn the_launch_after_a_recovery_is_ordinary() {
        let dir = TempDir::new();
        fs::write(config_file_path(&dir.0), b"][").unwrap();
        load_from_dir(&dir.0);

        let next = load_from_dir(&dir.0);
        assert_eq!(next.origin, ConfigOrigin::Loaded);
        assert!(next.recovery.is_none());
        assert!(!next.is_first_run());
        assert!(next.config.orientation_shown);
        assert_eq!(backups_in(&dir.0).len(), 1);
    }

    #[test]
    fn a_second_backup_in_the_same_second_does_not_replace_the_first() {
        let dir = TempDir::new();
        let first = unused_backup_path(&dir.0, backup_file_name(42));
        fs::write(&first, b"first").unwrap();
        let second = unused_backup_path(&dir.0, backup_file_name(42));
        assert_ne!(first, second);
        assert_eq!(
            second.file_name().unwrap().to_str().unwrap(),
            "config.corrupt-42-1.json"
        );

        let v_first = unused_backup_path(&dir.0, versioned_backup_file_name(3, 42));
        fs::write(&v_first, b"first").unwrap();
        let v_second = unused_backup_path(&dir.0, versioned_backup_file_name(3, 42));
        assert_ne!(v_first, v_second);
        assert_eq!(
            v_second.file_name().unwrap().to_str().unwrap(),
            "config.v3-backup-42-1.json"
        );
    }

    #[test]
    fn a_missing_config_needs_no_recovery() {
        let dir = TempDir::new();
        let loaded = load_from_dir(&dir.0);
        assert!(loaded.recovery.is_none());
        assert!(backups_in(&dir.0).is_empty());
    }

    /// Only a genuinely absent config means Tile has never run here.
    #[test]
    fn a_missing_config_is_a_first_run() {
        let dir = TempDir::new();
        let loaded = load_from_dir(&dir.0);
        assert_eq!(loaded.origin, ConfigOrigin::Missing);
        assert!(loaded.is_first_run());
    }

    #[test]
    fn an_existing_config_is_not_a_first_run() {
        let dir = TempDir::new();
        save_to_dir(&dir.0, &Config::default()).unwrap();
        let loaded = load_from_dir(&dir.0);
        assert_eq!(loaded.origin, ConfigOrigin::Loaded);
        assert!(!loaded.is_first_run());
    }

    /// A user whose config broke has still used Tile before. Re-onboarding
    /// them would be worse than showing nothing.
    #[test]
    fn a_corrupt_config_is_not_a_first_run() {
        let dir = TempDir::new();
        fs::write(config_file_path(&dir.0), b"{ not json ]").unwrap();
        let loaded = load_from_dir(&dir.0);
        assert_eq!(loaded.origin, ConfigOrigin::Corrupt);
        assert!(!loaded.is_first_run());
    }

    /// An older config written before orientation existed must not trigger it.
    #[test]
    fn a_legacy_config_without_the_marker_is_not_a_first_run() {
        let dir = TempDir::new();
        fs::write(
            config_file_path(&dir.0),
            br#"{"bindings":{},"gap":8,"launchOnLogin":true}"#,
        )
        .unwrap();
        let loaded = load_from_dir(&dir.0);
        assert_eq!(loaded.origin, ConfigOrigin::Loaded);
        assert!(!loaded.is_first_run());
        assert!(!loaded.config.orientation_shown);
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = TempDir::new();
        let config = Config {
            gaps: tile_core::Gaps::uniform(42.0),
            launch_on_login: true,
            ..Default::default()
        };
        save_to_dir(&dir.0, &config).unwrap();
        assert_eq!(load_from_dir(&dir.0).config, config);
        let written: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(config_file_path(&dir.0)).unwrap()).unwrap();
        assert_eq!(written["schemaVersion"], CONFIG_SCHEMA_VERSION);
    }

    #[test]
    fn a_legacy_config_without_a_schema_version_loads_without_recovery() {
        let dir = TempDir::new();
        fs::write(
            config_file_path(&dir.0),
            br#"{"gap":8,"launchOnLogin":false,"orientationShown":true}"#,
        )
        .unwrap();
        let loaded = load_from_dir(&dir.0);
        assert_eq!(loaded.origin, ConfigOrigin::Loaded);
        assert!(loaded.recovery.is_none());
        assert!(!loaded.config.launch_on_login);
        assert!(backups_in(&dir.0).is_empty());
    }

    #[test]
    fn a_wrong_typed_field_resets_only_that_field_and_keeps_a_backup() {
        let dir = TempDir::new();
        let original =
            br#"{"schemaVersion":2,"launchOnLogin":false,"gap":"wide","keys":{"left-half":99}}"#;
        fs::write(config_file_path(&dir.0), original).unwrap();

        let loaded = load_from_dir(&dir.0);

        assert_eq!(loaded.origin, ConfigOrigin::Loaded);
        assert!(!loaded.is_first_run());
        assert!(!loaded.config.launch_on_login);
        assert_eq!(loaded.config.gaps, Config::default().gaps);
        let recovery = loaded.recovery.expect("a partial reset is reported");
        assert_eq!(recovery.kind, RecoveryKind::PartialReset);
        assert_eq!(recovery.schema_version, None);
        assert_eq!(
            recovery.reset_fields,
            vec!["gap".to_string(), "keys.left-half".to_string()]
        );
        let backup = recovery.backup_path.expect("the original is kept");
        assert_eq!(fs::read(&backup).unwrap(), original);
        // The recovered config replaces the file, so the next launch is quiet.
        let next = load_from_dir(&dir.0);
        assert!(next.recovery.is_none());
        assert!(!next.config.launch_on_login);
    }

    #[test]
    fn a_partial_reset_keeps_a_readable_orientation_marker() {
        let dir = TempDir::new();
        fs::write(
            config_file_path(&dir.0),
            br#"{"orientationShown":false,"gap":"wide"}"#,
        )
        .unwrap();
        let loaded = load_from_dir(&dir.0);
        assert!(loaded.recovery.is_some());
        assert!(!loaded.config.orientation_shown);
    }

    #[test]
    fn legacy_v1_config_with_retired_actions_loads_without_recovery() {
        let dir = TempDir::new();
        let legacy = br#"{
            "schemaVersion": 1,
            "bindings": {
                "left-half": { "modifiers": 6, "key": "left" },
                "first-third": { "modifiers": 6, "key": "a" },
                "top-left": null
            },
            "sizeStep": 40,
            "animation": { "enabled": true, "durationMs": 200, "fps": 120 }
        }"#;
        fs::write(config_file_path(&dir.0), legacy).unwrap();
        let loaded = load_from_dir(&dir.0);
        assert_eq!(loaded.origin, ConfigOrigin::Loaded);
        assert!(loaded.recovery.is_none());
        assert!(backups_in(&dir.0).is_empty());
        assert_eq!(
            loaded.config.key(tile_core::WindowAction::LeftHalf),
            Some(tile_core::KeyCode::Left)
        );
    }

    #[test]
    fn a_newer_schema_version_is_loaded_without_touching_disk() {
        let dir = TempDir::new();
        let newer_version = CONFIG_SCHEMA_VERSION + 1;
        let original = format!(
            r#"{{"schemaVersion":{newer_version},"launchOnLogin":false,"futureThing":[1]}}"#
        );
        let path = config_file_path(&dir.0);
        fs::write(&path, &original).unwrap();

        let loaded = load_from_dir(&dir.0);

        assert_eq!(loaded.origin, ConfigOrigin::Loaded);
        assert!(!loaded.is_first_run());
        assert!(!loaded.config.launch_on_login);
        let recovery = loaded.recovery.expect("a newer file is reported");
        assert_eq!(recovery.kind, RecoveryKind::NewerVersion);
        assert_eq!(recovery.schema_version, Some(newer_version));
        assert!(recovery.reset_fields.is_empty());
        assert!(recovery.backup_path.is_none());
        assert!(backups_in(&dir.0).is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn a_newer_schema_version_with_a_bad_field_reports_exact_reset_fields() {
        let dir = TempDir::new();
        let newer_version = CONFIG_SCHEMA_VERSION + 1;
        let original = format!(
            r#"{{"schemaVersion":{newer_version},"launchOnLogin":"maybe","keys":{{"right-half":true}}}}"#
        );
        let path = config_file_path(&dir.0);
        fs::write(&path, &original).unwrap();

        let recovery = load_from_dir(&dir.0).recovery.unwrap();

        assert_eq!(recovery.kind, RecoveryKind::NewerVersion);
        assert_eq!(recovery.schema_version, Some(newer_version));
        assert_eq!(
            recovery.reset_fields,
            vec!["keys.right-half".to_string(), "launchOnLogin".to_string()]
        );
        assert!(recovery.backup_path.is_none());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn save_replacing_newer_version_backs_up_writes_and_prunes_shared_cap() {
        let dir = TempDir::new();
        let newer_version = CONFIG_SCHEMA_VERSION + 1;
        let original = format!(r#"{{"schemaVersion":{newer_version},"futureThing":[1]}}"#);
        let path = config_file_path(&dir.0);
        fs::write(&path, &original).unwrap();

        // Pre-seed a mix of corrupt and versioned backups past MAX_BACKUPS.
        let seeded: Vec<PathBuf> = (1..=MAX_BACKUPS as u64 + 1)
            .map(|ts| {
                let name = if ts % 2 == 0 {
                    versioned_backup_file_name(newer_version + 1, ts)
                } else {
                    backup_file_name(ts)
                };
                let p = dir.0.join(name);
                fs::write(&p, b"old").unwrap();
                p
            })
            .collect();
        let unrelated = dir.0.join("config.v3-backup-notes.txt");
        fs::write(&unrelated, b"keep me").unwrap();

        let next_config = Config {
            gaps: tile_core::Gaps::uniform(12.0),
            ..Config::default()
        };
        let backup = save_replacing_newer_version(&dir.0, newer_version, &next_config)
            .unwrap()
            .expect("backup should be created");

        let name = backup.file_name().unwrap().to_str().unwrap();
        assert!(
            name.starts_with(&format!("config.v{newer_version}-backup-")),
            "unexpected backup name: {name}"
        );
        assert_eq!(fs::read_to_string(&backup).unwrap(), original);
        assert_eq!(load_from_dir(&dir.0).config, next_config);
        let remaining = backups_in(&dir.0);
        assert_eq!(remaining.len(), MAX_BACKUPS);
        assert!(remaining.contains(&backup));
        for pruned in &seeded[..2] {
            assert!(!pruned.exists(), "{} should be pruned", pruned.display());
        }
        for kept in &seeded[2..] {
            assert!(kept.exists(), "{} should be kept", kept.display());
        }
        assert!(unrelated.exists());
    }

    #[test]
    fn save_replacing_newer_version_writes_config_without_backup_when_missing() {
        let dir = TempDir::new();
        let next_config = Config {
            gaps: tile_core::Gaps::uniform(9.0),
            ..Config::default()
        };
        assert_eq!(
            save_replacing_newer_version(&dir.0, CONFIG_SCHEMA_VERSION + 1, &next_config).unwrap(),
            None
        );
        assert!(backups_in(&dir.0).is_empty());
        assert_eq!(load_from_dir(&dir.0).config, next_config);
    }

    #[test]
    fn only_the_newest_backups_are_kept() {
        let dir = TempDir::new();
        let old: Vec<PathBuf> = (1..=MAX_BACKUPS as u64 + 2)
            .map(|ts| {
                let path = dir.0.join(backup_file_name(ts));
                fs::write(&path, b"old").unwrap();
                path
            })
            .collect();
        let unrelated = dir.0.join("config.corrupt-notes.txt");
        fs::write(&unrelated, b"keep me").unwrap();
        fs::write(config_file_path(&dir.0), b"{ broken").unwrap();

        let backup = load_from_dir(&dir.0)
            .recovery
            .and_then(|r| r.backup_path)
            .unwrap();

        let remaining: Vec<PathBuf> = backups_in(&dir.0)
            .into_iter()
            .filter(|path| *path != unrelated)
            .collect();
        assert_eq!(remaining.len(), MAX_BACKUPS);
        assert!(remaining.contains(&backup));
        // The oldest three went; the newest four survived alongside the new one.
        for path in &old[..3] {
            assert!(!path.exists(), "{} should be pruned", path.display());
        }
        for path in &old[3..] {
            assert!(path.exists(), "{} should be kept", path.display());
        }
        assert!(unrelated.exists());
    }

    #[test]
    fn the_cap_holds_when_older_backups_look_newer() {
        let dir = TempDir::new();
        let future = u64::MAX / 2;
        for n in 0..MAX_BACKUPS as u64 {
            fs::write(dir.0.join(backup_file_name(future + n)), b"old").unwrap();
        }
        let keep = dir.0.join(backup_file_name(1));
        fs::write(&keep, b"new").unwrap();

        prune_backups(&dir.0, &keep);

        let remaining = backups_in(&dir.0);
        assert_eq!(remaining.len(), MAX_BACKUPS);
        assert!(remaining.contains(&keep));
        assert!(!dir.0.join(backup_file_name(future)).exists());
    }

    #[test]
    fn backup_sort_keys_order_same_second_suffixes() {
        assert_eq!(backup_sort_key("config.corrupt-42.json"), Some((42, 0)));
        assert_eq!(backup_sort_key("config.corrupt-42-3.json"), Some((42, 3)));
        assert_eq!(backup_sort_key("config.v3-backup-42.json"), Some((42, 0)));
        assert_eq!(backup_sort_key("config.v3-backup-42-2.json"), Some((42, 2)));
        assert_eq!(backup_sort_key("config.json"), None);
        assert_eq!(backup_sort_key("config.corrupt-x.json"), None);
        assert_eq!(backup_sort_key("config.corrupt-+42.json"), None);
        assert_eq!(backup_sort_key("config.v-backup-42.json"), None);
        assert_eq!(backup_sort_key("config.vx-backup-42.json"), None);
        assert_eq!(backup_sort_key("config.v3-backup-x.json"), None);
        assert_eq!(backup_sort_key("config.v3-backup-42-1-2.json"), None);
        assert_eq!(backup_sort_key("config.v3-backup-notes.txt"), None);
    }

    #[test]
    fn save_creates_missing_directory() {
        let dir = TempDir::new();
        let nested = dir.0.join("a").join("b");
        save_to_dir(&nested, &Config::default()).unwrap();
        assert!(config_file_path(&nested).exists());
    }

    #[test]
    fn save_leaves_no_temp_file_behind() {
        let dir = TempDir::new();
        save_to_dir(&dir.0, &Config::default()).unwrap();
        save_to_dir(&dir.0, &Config::default()).unwrap();
        let leftovers: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
    }

    #[test]
    fn temp_file_names_are_unique() {
        let dir = Path::new("unused");
        assert_ne!(unique_temp_path(dir), unique_temp_path(dir));
    }

    #[test]
    fn save_overwrites_existing_config() {
        let dir = TempDir::new();
        save_to_dir(&dir.0, &Config::default()).unwrap();
        let config = Config {
            gaps: tile_core::Gaps::uniform(99.0),
            ..Default::default()
        };
        save_to_dir(&dir.0, &config).unwrap();
        assert_eq!(
            load_from_dir(&dir.0).config.gaps,
            tile_core::Gaps::uniform(99.0)
        );
    }

    #[test]
    fn a_development_build_never_shares_the_installed_config_directory() {
        let installed = resolve_config_dir(BuildKind::Installed);
        let development = resolve_config_dir(BuildKind::Development);
        // Both resolve on every supported host; if one ever does not, the app
        // falls back to in-memory defaults rather than crossing the streams.
        assert!(installed.is_some(), "installed config dir should resolve");
        assert!(development.is_some(), "dev config dir should resolve");
        assert_ne!(installed, development);
        // Sibling directories, not one nested inside the other.
        let (installed, development) = (installed.unwrap(), development.unwrap());
        assert!(!development.starts_with(&installed));
        assert!(!installed.starts_with(&development));
    }
}
