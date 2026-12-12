//! Inspectable, privacy-safe diagnostics snapshot and plain-text formatter.
//!
//! Everything that leaves Tile through `get_debug_info` passes through the
//! pure [`format_debug_info`] formatter here so unit tests can lock down every
//! section, unit label, and path-redaction invariant on any host OS.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tile_core::{Config, NoOpReason, Rect, Screen, WindowAction, CONFIG_SCHEMA_VERSION};
use tile_platform::{HookDiagnosticsSummary, HotkeyRoute, PermissionStatus};

use crate::build_kind::BuildKind;
use crate::config_store::{ConfigRecovery, RecoveryKind};
use crate::logging::PreviousSession;
use crate::state::{
    ActionTraceEntry, ActionTraceOutcome, ClampInfo, HotkeyStatus, ACTION_TRACE_CAPACITY,
};
use crate::update::UpdateStatus;

/// Complete, pure input to [`format_debug_info`].
#[derive(Debug, Clone)]
pub struct DebugSnapshot {
    pub version: &'static str,
    pub build_kind: BuildKind,
    pub os: &'static str,
    pub arch: &'static str,
    pub pid: u32,
    pub launched_by_login_item: bool,
    pub uptime: Duration,
    pub previous_session: PreviousSession,
    pub permission: Result<PermissionStatus, String>,
    /// `Some(true)` for a macOS `.app` bundle, `Some(false)` for an unbundled
    /// macOS binary, and `None` on platforms without app bundles.
    pub macos_bundled: Option<bool>,
    pub update_status: UpdateStatus,
    pub screens: Result<Vec<Screen>, String>,
    pub hotkey_status: HotkeyStatus,
    pub windows_hook_diagnostics: Option<HookDiagnosticsSummary>,
    pub config: Config,
    pub config_recovery: Option<ConfigRecovery>,
    pub saves_blocked: bool,
    pub config_dir: Option<PathBuf>,
    pub log_dir: Option<PathBuf>,
    pub home_dir: Option<PathBuf>,
    pub username: Option<String>,
    pub recent_actions: Vec<ActionTraceEntry>,
}

/// Platform-native coordinate unit label for geometry and gap values.
///
/// Windows uses physical pixels (`px`), macOS uses logical points (`pt`), and
/// unsupported hosts fall back to generic `units`.
pub fn coordinate_unit(os: &str) -> &'static str {
    match os {
        "windows" => "px",
        "macos" => "pt",
        _ => "units",
    }
}

/// Formats `time` as an ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
pub fn format_utc_timestamp(time: SystemTime) -> String {
    let Ok(duration) = time.duration_since(UNIX_EPOCH) else {
        return "1970-01-01T00:00:00.000Z".into();
    };
    let total_secs = duration.as_secs();
    let millis = duration.subsec_millis();
    let days = (total_secs / 86_400) as i64;
    let secs_of_day = total_secs % 86_400;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Formats an elapsed uptime concisely (e.g. `42s`, `3m 12s`, `1h 04m 09s`, `2d 3h 00m 05s`).
pub fn format_uptime(duration: Duration) -> String {
    let total = duration.as_secs();
    let days = total / 86_400;
    let hours = (total % 86_400) / 3_600;
    let minutes = (total % 3_600) / 60;
    let seconds = total % 60;
    if days > 0 {
        format!("{days}d {hours}h {minutes:02}m {seconds:02}s")
    } else if hours > 0 {
        format!("{hours}h {minutes:02}m {seconds:02}s")
    } else if minutes > 0 {
        format!("{minutes}m {seconds:02}s")
    } else {
        format!("{seconds}s")
    }
}

/// Strips user-identifying directory prefixes from a filesystem path so pasted
/// diagnostics never leak OS usernames, machine names, or redirected profile
/// roots (such as `\\server\profiles\alice.V6\AppData\Roaming\...`).
///
/// Paths under `home_dir` collapse that prefix to `~` when the remainder only
/// contains standard non-user segments. Any other path replaces everything
/// before the first known OS/Tile anchor (`AppData`, `Library`, `.config`,
/// `.local`, `Tile`, `Tile-Development`, `dev.Tile.Tile`,
/// `dev.Tile.Tile-Development`) with `<redacted>`, or keeps only the basename
/// when no anchor is present.
pub fn redact_path(path: &Path, home_dir: Option<&Path>, username: Option<&str>) -> String {
    let raw = path.to_string_lossy();
    let raw = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let windows_style = is_windows_path(raw);
    let sep = if windows_style { '\\' } else { '/' };
    let username = username.filter(|name| !name.is_empty());

    if let Some(home) = home_dir {
        let home_raw = home.to_string_lossy();
        let home_raw = home_raw.strip_prefix(r"\\?\").unwrap_or(&home_raw);
        if let Some(collapsed) = strip_home_prefix(raw, home_raw, windows_style) {
            return sanitize_relative_segments(&collapsed, username, windows_style);
        }
    }

    if let Some(anchored) = redact_before_known_anchor(raw, sep) {
        return sanitize_relative_segments(&anchored, username, windows_style);
    }

    // Unknown layout outside `home_dir` with no recognized OS/Tile anchor:
    // keep only a known Tile filename/folder leaf so suffixed account folders
    // like `\\server\profiles\alice.V6` can never leak.
    let leaf = raw
        .rsplit(['/', '\\'])
        .find(|segment| !segment.is_empty())
        .filter(|segment| is_known_tile_leaf(segment));
    match leaf {
        Some(name) => format!("<redacted>{sep}{name}"),
        None => "<redacted>".into(),
    }
}

fn is_known_tile_leaf(segment: &str) -> bool {
    let lower = segment.to_ascii_lowercase();
    matches!(lower.as_str(), "config" | "logs" | "config.json")
        || (lower.starts_with("config.corrupt-") && lower.ends_with(".json"))
        || (lower.starts_with("config.v") && lower.contains("-backup-") && lower.ends_with(".json"))
        || (lower.starts_with("tile") && lower.ends_with(".log"))
}

fn is_windows_path(path: &str) -> bool {
    path.contains('\\')
        || (path.len() >= 2
            && path.as_bytes()[0].is_ascii_alphabetic()
            && path.as_bytes()[1] == b':')
}

fn trim_trailing_seps(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        path
    } else {
        trimmed
    }
}

fn strip_home_prefix(path: &str, home: &str, case_insensitive: bool) -> Option<String> {
    let home = trim_trailing_seps(home);
    if home.is_empty() || home == "/" || home == "\\" || home.ends_with(':') {
        return None;
    }

    let mut path_chars = path.char_indices();
    for home_ch in home.chars() {
        let (_, path_ch) = path_chars.next()?;
        let same = if (home_ch == '/' || home_ch == '\\') && (path_ch == '/' || path_ch == '\\') {
            true
        } else if case_insensitive {
            home_ch.eq_ignore_ascii_case(&path_ch)
        } else {
            home_ch == path_ch
        };
        if !same {
            return None;
        }
    }

    match path_chars.next() {
        None => Some("~".into()),
        Some((idx, ch)) if ch == '/' || ch == '\\' => Some(format!("~{}", &path[idx..])),
        Some(_) => None,
    }
}

/// Well-known OS app-data anchors checked before Tile directory names so a
/// username like `tile` in `C:\Users\tile\AppData\...` cannot anchor early.
const OS_DATA_ANCHORS: &[&str] = &["AppData", "Library", ".config", ".local"];

/// Tile-owned directory names anchored when no OS app-data directory precedes
/// them (e.g. a custom portable or redirected folder directly containing `Tile`).
const TILE_ANCHORS: &[&str] = &[
    "dev.Tile.Tile",
    "dev.Tile.Tile-Development",
    "Tile-Development",
    "Tile",
];

fn redact_before_known_anchor(path: &str, sep: char) -> Option<String> {
    find_anchor_offset(path, OS_DATA_ANCHORS)
        .or_else(|| find_anchor_offset(path, TILE_ANCHORS))
        .map(|offset| format!("<redacted>{sep}{}", &path[offset..]))
}

fn find_anchor_offset(path: &str, anchors: &[&str]) -> Option<usize> {
    let mut start = 0usize;
    for (idx, ch) in path.char_indices() {
        if ch == '/' || ch == '\\' {
            let segment = &path[start..idx];
            if !segment.is_empty() && anchors.iter().any(|a| a.eq_ignore_ascii_case(segment)) {
                return Some(start);
            }
            start = idx + ch.len_utf8();
        }
    }
    if start < path.len() {
        let segment = &path[start..];
        if anchors.iter().any(|a| a.eq_ignore_ascii_case(segment)) {
            return Some(start);
        }
    }
    None
}

/// Fixed Tile/OS path components that must not be redacted even if the user's
/// account name happens to collide with one of them.
fn is_fixed_tile_component(segment: &str) -> bool {
    const FIXED: &[&str] = &[
        "~",
        "<redacted>",
        "Tile",
        "Tile-Development",
        "dev.Tile.Tile",
        "dev.Tile.Tile-Development",
        "config",
        "data",
        "logs",
        "AppData",
        "Roaming",
        "Local",
        "Library",
        "Application Support",
        ".config",
        ".local",
        "share",
    ];
    FIXED
        .iter()
        .any(|known| known.eq_ignore_ascii_case(segment))
}

fn matches_username(segment: &str, username: Option<&str>, case_insensitive: bool) -> bool {
    username.is_some_and(|user| {
        !is_fixed_tile_component(segment)
            && if case_insensitive {
                segment.eq_ignore_ascii_case(user)
            } else {
                segment == user
            }
    })
}

fn sanitize_relative_segments(
    path: &str,
    username: Option<&str>,
    case_insensitive: bool,
) -> String {
    let Some(user) = username else {
        return path.to_owned();
    };
    let mut out = String::with_capacity(path.len());
    let mut start = 0usize;
    for (idx, ch) in path.char_indices() {
        if ch == '/' || ch == '\\' {
            let segment = &path[start..idx];
            if matches_username(segment, Some(user), case_insensitive) {
                out.push_str("<user>");
            } else {
                out.push_str(segment);
            }
            out.push(ch);
            start = idx + ch.len_utf8();
        }
    }
    if start < path.len() {
        let segment = &path[start..];
        if matches_username(segment, Some(user), case_insensitive) {
            out.push_str("<user>");
        } else {
            out.push_str(segment);
        }
    }
    out
}

/// Renders a complete, privacy-safe plain-text diagnostics report.
pub fn format_debug_info(snapshot: &DebugSnapshot) -> String {
    let unit = coordinate_unit(snapshot.os);
    let mut out = String::new();

    // 1. App & session
    let _ = writeln!(out, "Tile Debug Info");
    let _ = writeln!(
        out,
        "version: {} ({})",
        snapshot.version,
        build_kind_label(snapshot.build_kind)
    );
    let _ = writeln!(out, "platform: {} {}", snapshot.os, snapshot.arch);
    let _ = writeln!(out, "pid: {}", snapshot.pid);
    let _ = writeln!(
        out,
        "launch_source: {}",
        if snapshot.launched_by_login_item {
            "login item"
        } else {
            "manual"
        }
    );
    let _ = writeln!(out, "uptime: {}", format_uptime(snapshot.uptime));
    let _ = writeln!(
        out,
        "previous_session: {}",
        format_previous_session(&snapshot.previous_session)
    );

    // 2. Permission & updates
    let _ = writeln!(
        out,
        "permission: {}",
        format_permission(&snapshot.permission, snapshot.macos_bundled)
    );
    let _ = writeln!(
        out,
        "update_status: {}",
        format_update_status(&snapshot.update_status)
    );

    // 3. Displays
    let _ = writeln!(out);
    match &snapshot.screens {
        Ok(screens) => {
            let ordered = Screen::geometrically_ordered(screens);
            let _ = writeln!(out, "Displays ({}, units: {unit}):", ordered.len());
            if ordered.is_empty() {
                let _ = writeln!(out, "  none");
            } else {
                for (index, screen) in ordered.iter().enumerate() {
                    let primary = if screen.is_primary { " [primary]" } else { "" };
                    let refresh = screen
                        .refresh_rate_hz
                        .map(|hz| format!("{hz}Hz"))
                        .unwrap_or_else(|| "unknown".into());
                    let _ = writeln!(
                        out,
                        "  {index}{primary}: frame={} work={} scale={:.2}x refresh={refresh}",
                        format_rect(screen.frame, unit),
                        format_rect(screen.work_area, unit),
                        screen.scale_factor
                    );
                }
            }
        }
        Err(err) => {
            let _ = writeln!(out, "Displays: unavailable ({err})");
        }
    }

    // 4. Hotkeys
    let _ = writeln!(out);
    let report = snapshot.hotkey_status.report.as_ref();
    let _ = writeln!(out, "Hotkeys:");
    let _ = writeln!(
        out,
        "  hook_installed: {}",
        report.is_some_and(|r| r.hook_installed)
    );
    let _ = writeln!(
        out,
        "  hook_unavailable: {}",
        report.is_some_and(|r| r.hook_unavailable)
    );
    let _ = writeln!(
        out,
        "  compose_modifiers: {}",
        snapshot
            .config
            .compose_modifiers()
            .map(|mods| mods.to_string())
            .unwrap_or_else(|| "none".into())
    );
    let _ = writeln!(
        out,
        "  apply_error: {}",
        snapshot
            .hotkey_status
            .apply_error
            .as_deref()
            .unwrap_or("none")
    );
    if let Some(warning) = report.and_then(|r| r.warning.as_deref()) {
        let _ = writeln!(out, "  warning: {warning}");
    }
    let _ = writeln!(out, "  actions (action: hotkey | route | reason):");
    for action in WindowAction::ALL {
        let configured = snapshot.config.binding(action);
        let live = report.and_then(|r| r.bindings.iter().find(|b| b.binding.action == action));
        match (configured, live) {
            (_, Some(status)) => {
                let reason = status.reason.as_deref().unwrap_or("-");
                let _ = writeln!(
                    out,
                    "    {}: {} | {} | {reason}",
                    action.id(),
                    status.binding.hotkey,
                    hotkey_route_label(status.route)
                );
            }
            (Some(hotkey), None) => {
                let _ = writeln!(out, "    {}: {hotkey} | unknown | -", action.id());
            }
            (None, None) => {
                let _ = writeln!(out, "    {}: unbound | unbound | -", action.id());
            }
        }
    }

    // 5. Windows hook diagnostics (present on Windows only)
    if let Some(diag) = snapshot.windows_hook_diagnostics {
        let _ = writeln!(out);
        let _ = writeln!(out, "Windows hook diagnostics:");
        let _ = writeln!(
            out,
            "  events: {}, swallowed: {}, tile_tagged: {}",
            diag.events, diag.swallowed, diag.tile_tagged
        );
        let _ = writeln!(
            out,
            "  alt_tab_down: {}, alt_tab_swallowed: {}",
            diag.alt_tab_down, diag.alt_tab_swallowed
        );
        let _ = writeln!(
            out,
            "  max_handling_us: {}, max_downstream_us: {}, tracked_swallowed: {}",
            diag.max_handling_us, diag.max_downstream_us, diag.tracked_swallowed
        );
    }

    // 6. Config summary (paths redacted)
    let _ = writeln!(out);
    let _ = writeln!(out, "Config:");
    let _ = writeln!(out, "  schemaVersion: {CONFIG_SCHEMA_VERSION}");
    let g = snapshot.config.gaps;
    let _ = writeln!(
        out,
        "  gaps ({unit}): window={}, top={}, bottom={}, left={}, right={}",
        format_num(g.window),
        format_num(g.edge_top),
        format_num(g.edge_bottom),
        format_num(g.edge_left),
        format_num(g.edge_right),
    );
    let sizes: Vec<&str> = snapshot.config.cycle_sizes.iter().map(|s| s.id()).collect();
    let _ = writeln!(
        out,
        "  cycling: mode={}, sizes=[{}]",
        snapshot.config.subsequent_execution_mode.id(),
        sizes.join(", ")
    );
    let _ = writeln!(
        out,
        "  animation: enabled={}, duration={}ms",
        snapshot.config.animation.enabled, snapshot.config.animation.duration_ms
    );
    let _ = writeln!(
        out,
        "  launch_on_login: {}",
        snapshot.config.launch_on_login
    );
    let home = snapshot.home_dir.as_deref();
    let user = snapshot.username.as_deref();
    let _ = writeln!(
        out,
        "  recovery: {}",
        format_recovery(
            snapshot.config_recovery.as_ref(),
            snapshot.saves_blocked,
            home,
            user
        )
    );
    let _ = writeln!(
        out,
        "  config_dir: {}",
        snapshot
            .config_dir
            .as_deref()
            .map(|p| redact_path(p, home, user))
            .unwrap_or_else(|| "<memory only>".into())
    );
    let _ = writeln!(
        out,
        "  log_dir: {}",
        snapshot
            .log_dir
            .as_deref()
            .map(|p| redact_path(p, home, user))
            .unwrap_or_else(|| "<none>".into())
    );

    // 7. Recent sanitized action ring buffer
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "Recent actions ({}/{ACTION_TRACE_CAPACITY}):",
        snapshot.recent_actions.len()
    );
    if snapshot.recent_actions.is_empty() {
        let _ = writeln!(out, "  none");
    } else {
        for entry in &snapshot.recent_actions {
            let ts = format_utc_timestamp(entry.timestamp);
            let composed = if entry.composed { " [composed]" } else { "" };
            let outcome = format_action_outcome(entry.outcome, unit);
            let _ = writeln!(out, "  {ts} | {}{composed} | {outcome}", entry.target.id());
        }
    }

    out
}

fn build_kind_label(kind: BuildKind) -> &'static str {
    match kind {
        BuildKind::Installed => "installed",
        BuildKind::Development => "development",
    }
}

fn format_previous_session(session: &PreviousSession) -> String {
    match session {
        PreviousSession::Clean => "clean".into(),
        PreviousSession::Unclean {
            previous: Some(info),
        } => format!("unclean ({info})"),
        PreviousSession::Unclean { previous: None } => "unclean".into(),
        PreviousSession::Unknown => "unknown".into(),
    }
}

fn format_permission(
    permission: &Result<PermissionStatus, String>,
    macos_bundled: Option<bool>,
) -> String {
    let base = match permission {
        Ok(PermissionStatus::Granted) => "granted".to_string(),
        Ok(PermissionStatus::Denied) => "denied".to_string(),
        Ok(PermissionStatus::NotRequired) => "not-required".to_string(),
        Err(err) => format!("unknown ({err})"),
    };
    match macos_bundled {
        Some(true) => format!("{base} (bundled)"),
        Some(false) => format!("{base} (unbundled)"),
        None => base,
    }
}

fn format_update_status(status: &UpdateStatus) -> String {
    match status {
        UpdateStatus::Unavailable => "unavailable".into(),
        UpdateStatus::Idle => "idle".into(),
        UpdateStatus::Checking => "checking".into(),
        UpdateStatus::Current => "current".into(),
        UpdateStatus::Available { version, .. } => format!("available ({version})"),
        UpdateStatus::Downloading {
            version,
            downloaded_bytes,
            total_bytes: Some(total),
        } => format!("downloading ({version}, {downloaded_bytes}/{total} bytes)"),
        UpdateStatus::Downloading {
            version,
            downloaded_bytes,
            total_bytes: None,
        } => format!("downloading ({version}, {downloaded_bytes} bytes)"),
        #[cfg(target_os = "macos")]
        UpdateStatus::ReadyToRelaunch { version } => format!("ready-to-relaunch ({version})"),
        UpdateStatus::Error { kind } => format!("error ({})", kind.short_cause()),
    }
}

fn hotkey_route_label(route: HotkeyRoute) -> &'static str {
    match route {
        HotkeyRoute::Registered => "registered",
        HotkeyRoute::Intercepted => "intercepted",
        HotkeyRoute::Unavailable => "unavailable",
    }
}

fn format_recovery(
    recovery: Option<&ConfigRecovery>,
    saves_blocked: bool,
    home: Option<&Path>,
    username: Option<&str>,
) -> String {
    let Some(recovery) = recovery else {
        return "none".into();
    };
    let kind = match recovery.kind {
        RecoveryKind::Corrupt => "corrupt",
        RecoveryKind::PartialReset => "partial-reset",
        RecoveryKind::NewerVersion => "newer-version",
    };
    let backup = match recovery.backup_path.as_deref() {
        Some(path) => redact_path(path, home, username),
        None if recovery.kind == RecoveryKind::NewerVersion => "deferred".into(),
        None => "none".into(),
    };
    let reset_fields = if recovery.reset_fields.is_empty() {
        "none".into()
    } else {
        format!("[{}]", recovery.reset_fields.join(", "))
    };
    match recovery.schema_version {
        Some(version) => format!(
            "{kind} (file_schema=v{version}, reset_fields={reset_fields}, saves_blocked={saves_blocked}, backup={backup})"
        ),
        None => format!(
            "{kind} (reset_fields={reset_fields}, saves_blocked={saves_blocked}, backup={backup})"
        ),
    }
}

fn format_action_outcome(outcome: ActionTraceOutcome, unit: &str) -> String {
    match outcome {
        ActionTraceOutcome::Moved { screen, clamped } => {
            let display = match screen {
                Some(idx) => format!("display {idx}"),
                None => "display unknown".into(),
            };
            match clamped {
                Some(clamp) => format!("moved ({display}, {})", format_clamp(clamp, unit)),
                None => format!("moved ({display})"),
            }
        }
        ActionTraceOutcome::NoOp(reason) => format!("noop ({})", noop_reason_label(reason)),
        ActionTraceOutcome::NoWindow => "no_window".into(),
        ActionTraceOutcome::PermissionDenied => "permission_denied".into(),
        ActionTraceOutcome::Failed(kind) => format!("failed ({kind})"),
    }
}

fn noop_reason_label(reason: NoOpReason) -> &'static str {
    match reason {
        NoOpReason::AlreadyInPosition => "already-in-position",
        NoOpReason::NoHistory => "no-history",
        NoOpReason::NoScreen => "no-screen",
    }
}

fn format_clamp(clamp: ClampInfo, unit: &str) -> String {
    let size_changed = (clamp.planned.width - clamp.actual.width).abs() > 2.0
        || (clamp.planned.height - clamp.actual.height).abs() > 2.0;
    if size_changed {
        format!(
            "clamped {}x{} -> {}x{} {unit}",
            format_num(clamp.planned.width),
            format_num(clamp.planned.height),
            format_num(clamp.actual.width),
            format_num(clamp.actual.height),
        )
    } else {
        format!(
            "clamped @({},{}) -> @({},{}) {unit}",
            format_num(clamp.planned.x),
            format_num(clamp.planned.y),
            format_num(clamp.actual.x),
            format_num(clamp.actual.y),
        )
    }
}

fn format_rect(rect: Rect, unit: &str) -> String {
    format!(
        "({}, {}, {}x{} {unit})",
        format_num(rect.x),
        format_num(rect.y),
        format_num(rect.width),
        format_num(rect.height),
    )
}

fn format_num(v: f64) -> String {
    if v.fract().abs() < 1e-6 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

/// Resolves the current OS home directory and account name for path redaction.
pub fn current_user_redaction_context() -> (Option<PathBuf>, Option<String>) {
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    let username = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .filter(|name| !name.is_empty());
    (home, username)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tile_core::{Corner, Gaps};
    use tile_platform::{HotkeyApplyReport, HotkeyBinding, HotkeyBindingStatus};

    use crate::update::UpdateErrorKind;

    #[test]
    fn utc_timestamps_handle_epoch_leap_day_and_milliseconds() {
        assert_eq!(format_utc_timestamp(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");

        // 2024-02-29T23:59:59.999Z = 1709251199s + 999ms
        let leap = UNIX_EPOCH + Duration::new(1_709_251_199, 999_000_000);
        assert_eq!(format_utc_timestamp(leap), "2024-02-29T23:59:59.999Z");

        // 2026-12-11T15:33:59.123Z = 1797003239s + 123ms
        let recent = UNIX_EPOCH + Duration::new(1_797_003_239, 123_000_000);
        assert_eq!(format_utc_timestamp(recent), "2026-12-11T15:33:59.123Z");
    }

    #[test]
    fn uptime_formatting_scales_across_seconds_minutes_hours_and_days() {
        assert_eq!(format_uptime(Duration::from_secs(0)), "0s");
        assert_eq!(format_uptime(Duration::from_secs(45)), "45s");
        assert_eq!(format_uptime(Duration::from_secs(192)), "3m 12s");
        assert_eq!(format_uptime(Duration::from_secs(7_501)), "2h 05m 01s");
        assert_eq!(format_uptime(Duration::from_secs(100_809)), "1d 4h 00m 09s");
    }

    #[test]
    fn path_redaction_never_leaks_usernames_on_windows_macos_or_redirected_dirs() {
        // Windows home prefix (including case mismatch and \\?\ prefix)
        assert_eq!(
            redact_path(
                Path::new(r"\\?\C:\Users\Alice\AppData\Roaming\Tile\Tile\config"),
                Some(Path::new(r"C:\Users\alice")),
                Some("alice"),
            ),
            r"~\AppData\Roaming\Tile\Tile\config"
        );

        // macOS home prefix with spaces in username
        assert_eq!(
            redact_path(
                Path::new("/Users/Alice Smith/Library/Application Support/dev.Tile.Tile/logs"),
                Some(Path::new("/Users/Alice Smith")),
                Some("Alice Smith"),
            ),
            "~/Library/Application Support/dev.Tile.Tile/logs"
        );

        // Prefix boundary: /Users/al must not strip /Users/alice
        assert_eq!(
            redact_path(
                Path::new("/Users/alice/Library/Application Support/dev.Tile.Tile"),
                Some(Path::new("/Users/al")),
                Some("alice"),
            ),
            "<redacted>/Library/Application Support/dev.Tile.Tile"
        );

        // Missing home_dir still strips everything before OS/Tile anchors
        assert_eq!(
            redact_path(
                Path::new(r"C:\Users\bob\AppData\Roaming\Tile\Tile\data\logs"),
                None,
                None,
            ),
            r"<redacted>\AppData\Roaming\Tile\Tile\data\logs"
        );
        assert_eq!(
            redact_path(Path::new("/home/bob/.local/share/tile/logs"), None, None),
            "<redacted>/.local/share/tile/logs"
        );

        // Redirected UNC roaming profile with domain/version suffix (.V6)
        assert_eq!(
            redact_path(
                Path::new(r"\\server\profiles\alice.V6\AppData\Roaming\Tile\Tile\config"),
                Some(Path::new(r"C:\Users\alice")),
                Some("alice"),
            ),
            r"<redacted>\AppData\Roaming\Tile\Tile\config"
        );

        // Redirected profile outside C:\Users
        assert_eq!(
            redact_path(
                Path::new(r"D:\Profiles\charlie\AppData\Roaming\Tile\Tile\config"),
                Some(Path::new(r"C:\Users\charlie")),
                Some("charlie"),
            ),
            r"<redacted>\AppData\Roaming\Tile\Tile\config"
        );

        // Account named "tile" does not anchor early or mangle Tile's directories
        assert_eq!(
            redact_path(
                Path::new(r"C:\Users\tile\AppData\Roaming\Tile\Tile\config"),
                None,
                Some("tile"),
            ),
            r"<redacted>\AppData\Roaming\Tile\Tile\config"
        );

        // Unknown path with no recognized anchor keeps only known Tile leaves,
        // never a suffixed account folder such as `alice.V6`.
        assert_eq!(
            redact_path(
                Path::new(r"\\corp\share\alice.V6\custom\config.corrupt-1.json"),
                Some(Path::new(r"C:\Users\alice")),
                Some("alice"),
            ),
            r"<redacted>\config.corrupt-1.json"
        );
        assert_eq!(
            redact_path(
                Path::new(r"\\server\profiles\alice.V6"),
                Some(Path::new(r"C:\Users\alice")),
                Some("alice"),
            ),
            "<redacted>"
        );
    }

    fn sample_snapshot(os: &'static str) -> DebugSnapshot {
        let config = Config {
            gaps: Gaps {
                window: 8.0,
                edge_top: 4.0,
                edge_bottom: 0.0,
                edge_left: 4.0,
                edge_right: 4.0,
            },
            ..Config::default()
        };
        let bindings = config
            .active_bindings()
            .into_iter()
            .map(|(hotkey, action)| HotkeyBindingStatus {
                binding: HotkeyBinding {
                    hotkey,
                    action,
                    repeat: false,
                },
                route: if action == WindowAction::LeftHalf {
                    HotkeyRoute::Intercepted
                } else {
                    HotkeyRoute::Registered
                },
                reason: (action == WindowAction::LeftHalf)
                    .then(|| "already owned by Windows or another application".into()),
            })
            .collect();

        DebugSnapshot {
            version: "0.11.2",
            build_kind: BuildKind::Installed,
            os,
            arch: if os == "macos" { "aarch64" } else { "x86_64" },
            pid: 4242,
            launched_by_login_item: true,
            uptime: Duration::from_secs(3_665),
            previous_session: PreviousSession::Unclean {
                previous: Some("pid=1111 version=0.11.1".into()),
            },
            permission: Ok(if os == "macos" {
                PermissionStatus::Granted
            } else {
                PermissionStatus::NotRequired
            }),
            macos_bundled: (os == "macos").then_some(true),
            update_status: UpdateStatus::Error {
                kind: UpdateErrorKind::Offline,
            },
            screens: Ok(vec![
                Screen {
                    id: "right".into(),
                    frame: Rect::new(1920.0, 0.0, 1440.0, 900.0),
                    work_area: Rect::new(1920.0, 0.0, 1440.0, 860.0),
                    scale_factor: 1.0,
                    is_primary: false,
                    refresh_rate_hz: None,
                },
                Screen {
                    id: "left".into(),
                    frame: Rect::new(0.0, 0.0, 1920.0, 1080.0),
                    work_area: Rect::new(0.0, 0.0, 1920.0, 1040.0),
                    scale_factor: 1.5,
                    is_primary: true,
                    refresh_rate_hz: Some(144),
                },
            ]),
            hotkey_status: HotkeyStatus {
                report: Some(HotkeyApplyReport {
                    bindings,
                    hook_installed: true,
                    hook_unavailable: false,
                    warning: None,
                    revision: 2,
                }),
                apply_error: None,
            },
            windows_hook_diagnostics: (os == "windows").then_some(HookDiagnosticsSummary {
                events: 250,
                swallowed: 12,
                tile_tagged: 6,
                alt_tab_down: 3,
                alt_tab_swallowed: 0,
                max_handling_us: 48,
                max_downstream_us: 190,
                tracked_swallowed: 0,
            }),
            config,
            config_recovery: Some(ConfigRecovery {
                kind: RecoveryKind::PartialReset,
                reset_fields: vec!["gap".into(), "keys.left-half".into()],
                schema_version: None,
                backup_path: Some(PathBuf::from(if os == "macos" {
                    "/Users/secretuser/Library/Application Support/dev.Tile.Tile/config.corrupt-1.json"
                } else {
                    r"C:\Users\secretuser\AppData\Roaming\Tile\Tile\config\config.corrupt-1.json"
                })),
            }),
            saves_blocked: false,
            config_dir: Some(PathBuf::from(if os == "macos" {
                "/Users/secretuser/Library/Application Support/dev.Tile.Tile"
            } else {
                r"C:\Users\secretuser\AppData\Roaming\Tile\Tile\config"
            })),
            log_dir: Some(PathBuf::from(if os == "macos" {
                "/Users/secretuser/Library/Application Support/dev.Tile.Tile/logs"
            } else {
                r"C:\Users\secretuser\AppData\Roaming\Tile\Tile\data\logs"
            })),
            home_dir: Some(PathBuf::from(if os == "macos" {
                "/Users/secretuser"
            } else {
                r"C:\Users\secretuser"
            })),
            username: Some("secretuser".into()),
            recent_actions: vec![
                ActionTraceEntry {
                    timestamp: UNIX_EPOCH + Duration::new(1_797_003_239, 0),
                    target: WindowAction::LeftHalf.into(),
                    composed: false,
                    outcome: ActionTraceOutcome::Moved {
                        screen: Some(0),
                        clamped: Some(ClampInfo {
                            planned: Rect::new(0.0, 0.0, 640.0, 1040.0),
                            actual: Rect::new(0.0, 0.0, 800.0, 1040.0),
                        }),
                    },
                },
                ActionTraceEntry {
                    timestamp: UNIX_EPOCH + Duration::new(1_797_003_240, 250_000_000),
                    target: Corner::TopLeft.into(),
                    composed: true,
                    outcome: ActionTraceOutcome::Moved {
                        screen: Some(0),
                        clamped: None,
                    },
                },
                ActionTraceEntry {
                    timestamp: UNIX_EPOCH + Duration::new(1_797_003_241, 0),
                    target: WindowAction::Restore.into(),
                    composed: false,
                    outcome: ActionTraceOutcome::NoOp(NoOpReason::NoHistory),
                },
                ActionTraceEntry {
                    timestamp: UNIX_EPOCH + Duration::new(1_797_003_242, 0),
                    target: WindowAction::Maximize.into(),
                    composed: false,
                    outcome: ActionTraceOutcome::NoWindow,
                },
                ActionTraceEntry {
                    timestamp: UNIX_EPOCH + Duration::new(1_797_003_243, 0),
                    target: WindowAction::RightHalf.into(),
                    composed: false,
                    outcome: ActionTraceOutcome::PermissionDenied,
                },
            ],
        }
    }

    #[test]
    fn windows_debug_info_includes_all_sections_uses_px_and_redacts_paths() {
        let text = format_debug_info(&sample_snapshot("windows"));

        assert!(text.contains("version: 0.11.2 (installed)"));
        assert!(text.contains("platform: windows x86_64"));
        assert!(text.contains("pid: 4242"));
        assert!(text.contains("launch_source: login item"));
        assert!(text.contains("uptime: 1h 01m 05s"));
        assert!(text.contains("previous_session: unclean (pid=1111 version=0.11.1)"));
        assert!(text.contains("permission: not-required"));
        assert!(text.contains("update_status: error (offline)"));
        assert!(text.contains("Displays (2, units: px):"));
        assert!(text.contains(
            "  0 [primary]: frame=(0, 0, 1920x1080 px) work=(0, 0, 1920x1040 px) scale=1.50x refresh=144Hz"
        ));
        assert!(text.contains(
            "  1: frame=(1920, 0, 1440x900 px) work=(1920, 0, 1440x860 px) scale=1.00x refresh=unknown"
        ));
        assert!(text.contains("hook_installed: true"));
        assert!(text.contains("hook_unavailable: false"));
        assert!(text.contains("apply_error: none"));
        assert!(text.contains("center-half: unbound | unbound | -"));
        for action in WindowAction::ALL {
            assert!(
                text.contains(&format!("    {}: ", action.id())),
                "missing action {}",
                action.id()
            );
        }
        assert!(text.contains("Windows hook diagnostics:"));
        assert!(text.contains("events: 250, swallowed: 12, tile_tagged: 6"));
        assert!(text.contains("alt_tab_down: 3, alt_tab_swallowed: 0"));
        assert!(text.contains("max_handling_us: 48, max_downstream_us: 190"));
        assert!(text.contains("schemaVersion: 2"));
        assert!(text.contains("gaps (px): window=8, top=4, bottom=0, left=4, right=4"));
        assert!(text.contains("recovery: partial-reset (reset_fields=[gap, keys.left-half], saves_blocked=false, backup=~\\AppData\\Roaming\\Tile\\Tile\\config\\config.corrupt-1.json)"));
        assert!(text.contains("Recent actions (5/16):"));
        assert!(text.contains(
            "2026-12-11T15:33:59.000Z | left-half | moved (display 0, clamped 640x1040 -> 800x1040 px)"
        ));
        assert!(text.contains("top-left [composed] | moved (display 0)"));
        assert!(text.contains("restore | noop (no-history)"));
        assert!(text.contains("maximize | no_window"));
        assert!(text.contains("right-half | permission_denied"));
        assert!(
            !text.contains("secretuser"),
            "username must never appear in debug output:\n{text}"
        );
    }

    #[test]
    fn macos_debug_info_uses_pt_omits_windows_hook_section_and_shows_bundle_state() {
        let mut snap = sample_snapshot("macos");
        snap.launched_by_login_item = false;
        snap.previous_session = PreviousSession::Clean;
        snap.macos_bundled = Some(false);
        snap.permission = Ok(PermissionStatus::Denied);
        snap.config_recovery = Some(ConfigRecovery {
            kind: RecoveryKind::NewerVersion,
            reset_fields: Vec::new(),
            schema_version: Some(3),
            backup_path: None,
        });
        snap.recent_actions.clear();

        let text = format_debug_info(&snap);

        assert!(text.contains("platform: macos aarch64"));
        assert!(text.contains("launch_source: manual"));
        assert!(text.contains("previous_session: clean"));
        assert!(text.contains("permission: denied (unbundled)"));
        assert!(text.contains("Displays (2, units: pt):"));
        assert!(text.contains("gaps (pt):"));
        assert!(text.contains(
            "recovery: newer-version (file_schema=v3, reset_fields=none, saves_blocked=false, backup=deferred)"
        ));
        assert!(
            !text.contains(" px"),
            "macOS debug info must never report native units as px:\n{text}"
        );
        assert!(
            !text.contains("Windows hook diagnostics:"),
            "macOS debug info must omit Windows hook diagnostics"
        );
        assert!(text.contains("Recent actions (0/16):\n  none"));
        assert!(
            !text.contains("secretuser"),
            "username must never appear in macOS debug output:\n{text}"
        );
    }
}
