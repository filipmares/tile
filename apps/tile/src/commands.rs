//! The Tauri command surface exposed to the settings UI.
//!
//! Commands are intentionally thin: every real decision lives in
//! `tile_core::Engine` or on [`AppState`]. Mutating commands return the updated
//! [`Config`] so the UI always re-renders from the persisted truth rather than
//! guessing. When a change cannot be saved or applied they return a
//! [`SettingsError`] instead, having left the running app on its previous
//! settings.
//!
//! Every settings write runs inside one [`SettingsTransaction`], so the
//! settings and welcome windows can never interleave their writes, and every
//! committed write is announced as [`CONFIG_CHANGED`] so the other open window
//! re-renders instead of showing stale values.

use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime, State, Webview};
use tile_core::{
    Config, CycleSize, Gaps, Modifiers, ShortcutGroup, SubsequentExecutionMode, WindowAction,
};

use crate::autostart;
use crate::dto::{
    AccessibilityHelpDto, BuildInfoDto, ConfigRecoveryDto, GrantStepDto, HotkeyBindingStatusDto,
    HotkeyStatusDto, PermissionStatusDto, UpdateStatusDto, WelcomeStatusDto,
};
use crate::permission::GrantStep;
use crate::settings_error::SettingsError;
use crate::state::{AppState, SettingsTransaction};
use crate::update::{UpdateError, UpdateManager};
use tile_platform::PermissionStatus;

type Shared = Arc<AppState>;

/// Emitted after every committed settings write.
pub const CONFIG_CHANGED: &str = "tile://config-changed";

/// The payload of [`CONFIG_CHANGED`]. `source` is the label of the webview
/// that made the change, which already renders the reply and ignores its own
/// announcement.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigChanged<'a> {
    config: &'a Config,
    source: &'a str,
}

/// Sets the OS login item. A development build succeeds without touching it —
/// see [`crate::autostart`].
fn sync_autostart<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    enabled: bool,
) -> Result<(), SettingsError> {
    autostart::apply(app, state.build_kind(), enabled).map_err(SettingsError::login_item)
}

/// Runs one settings write inside a [`SettingsTransaction`] and, if anything
/// was committed, announces the new config before releasing it, so
/// announcements leave in commit order and a window never sees an older
/// change after a newer one. Emitting only queues a script for each webview
/// and never waits on the main thread, so it is safe under the lock. The tray
/// menu's shortcuts (when `sync_tray`) are updated after the release, since
/// changing a menu can wait on the main thread. A write that fails half-way,
/// like a restore whose login item could not move, is still announced.
fn write<R: Runtime, T>(
    app: &AppHandle<R>,
    webview: &Webview<R>,
    state: &AppState,
    sync_tray: bool,
    change: impl FnOnce(&SettingsTransaction<'_>) -> Result<T, SettingsError>,
) -> Result<T, SettingsError> {
    let (result, committed) = {
        let txn = state.settings_transaction();
        let before = txn.revision();
        let result = change(&txn);
        let committed = txn.revision() != before;
        if committed {
            let config = txn.config();
            let payload = ConfigChanged {
                config: &config,
                source: webview.label(),
            };
            if let Err(err) = app.emit(CONFIG_CHANGED, payload) {
                log::warn!("could not announce the settings change: {err}");
            }
        }
        (result, committed)
    };
    if committed && sync_tray {
        crate::tray::sync_bindings(app);
    }
    result
}

#[tauri::command]
pub fn get_config(state: State<'_, Shared>) -> Config {
    state.config()
}

/// Which kind of build this is, and where it keeps its config. Read once by
/// the UI at boot: it is fixed for the lifetime of the process.
#[tauri::command]
pub fn get_build_info(state: State<'_, Shared>) -> BuildInfoDto {
    BuildInfoDto {
        kind: state.build_kind().into(),
        config_dir: state.config_dir().map(|dir| dir.display().to_string()),
    }
}

/// The notice owed to the user when this launch could not read their saved
/// settings, or `None` once dismissed (or when nothing went wrong).
#[tauri::command]
pub fn get_config_recovery(state: State<'_, Shared>) -> Option<ConfigRecoveryDto> {
    state
        .config_recovery()
        .as_ref()
        .map(ConfigRecoveryDto::from)
}

#[tauri::command]
pub fn dismiss_config_recovery(state: State<'_, Shared>) {
    state.dismiss_config_recovery();
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RevealTarget {
    RevealFile(std::path::PathBuf),
    OpenDir(std::path::PathBuf),
}

fn recovery_reveal_target(
    recovery: Option<&crate::config_store::ConfigRecovery>,
    config_dir: Option<&std::path::Path>,
) -> Option<RevealTarget> {
    if let Some(path) = recovery.and_then(|r| r.backup_path.clone()) {
        return Some(RevealTarget::RevealFile(path));
    }
    let dir = config_dir?;
    if recovery.is_some_and(|r| r.kind == crate::config_store::RecoveryKind::NewerVersion) {
        let config_path = crate::config_store::config_file_path(dir);
        if config_path.exists() {
            return Some(RevealTarget::RevealFile(config_path));
        }
    }
    Some(RevealTarget::OpenDir(dir.to_path_buf()))
}

/// Shows the kept backup in the file manager, reveals the untouched newer-schema
/// `config.json` when no backup has been created yet, or opens the settings
/// folder as a fallback. The path comes from app state, never from the UI.
#[tauri::command]
pub fn reveal_config_backup<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, Shared>,
) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;

    let recovery = state.config_recovery();
    let result = match recovery_reveal_target(recovery.as_ref(), state.config_dir()) {
        Some(RevealTarget::RevealFile(path)) => app.opener().reveal_item_in_dir(path),
        Some(RevealTarget::OpenDir(dir)) => app
            .opener()
            .open_path(dir.display().to_string(), None::<&str>),
        None => return Err("Tile has no settings folder on this machine.".into()),
    };
    result.map_err(|err| err.to_string())
}

/// Sets the modifier combination shared by `group` (`placement` or `displays`).
/// Refuses an empty modifier or a modifier that would make bound keys collide
/// across groups.
#[tauri::command]
pub fn set_group_modifiers<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    state: State<'_, Shared>,
    group: ShortcutGroup,
    modifiers: Modifiers,
) -> Result<Config, SettingsError> {
    write(&app, &webview, &state, true, |txn| {
        txn.set_group_modifiers(group, modifiers)
    })
}

#[tauri::command]
pub fn set_gaps<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    state: State<'_, Shared>,
    gaps: Gaps,
) -> Result<Config, SettingsError> {
    write(&app, &webview, &state, false, |txn| {
        txn.update_config(|config| config.gaps = gaps)
    })
}

/// Sets what a repeated press of an already-satisfied shortcut does, and which
/// sizes it cycles through. The two travel together because a mode of
/// "cycle sizes" with no sizes selected is indistinguishable from "do nothing".
#[tauri::command]
pub fn set_cycling<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    state: State<'_, Shared>,
    mode: SubsequentExecutionMode,
    sizes: Vec<CycleSize>,
) -> Result<Config, SettingsError> {
    write(&app, &webview, &state, false, |txn| {
        txn.update_config(|config| {
            config.subsequent_execution_mode = mode;
            config.cycle_sizes = sizes;
        })
    })
}

/// Turns the animated snap on or off.
///
/// The on/off choice matters most to someone who finds the motion distracting
/// or is working over a remote-desktop session. Duration has its own control
/// alongside it; frame pacing matches the target display's refresh rate.
#[tauri::command]
pub fn set_animation<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    state: State<'_, Shared>,
    enabled: bool,
) -> Result<Config, SettingsError> {
    write(&app, &webview, &state, false, |txn| {
        txn.update_config(|config| config.animation.enabled = enabled)
    })
}

/// Sets how long a snap takes. `update_config` normalizes afterwards, so an
/// out-of-range value clamps exactly as a hand-edited one does.
#[tauri::command]
pub fn set_animation_duration<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    state: State<'_, Shared>,
    duration_ms: u32,
) -> Result<Config, SettingsError> {
    write(&app, &webview, &state, false, |txn| {
        txn.update_config(|config| config.animation.duration_ms = duration_ms)
    })
}

/// Changes the OS login item first and only then records the preference, so
/// the checkbox never claims a login item the OS refused to create. Both
/// happen in one transaction, so another window cannot write in between.
#[tauri::command]
pub fn set_launch_on_login<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    state: State<'_, Shared>,
    enabled: bool,
) -> Result<Config, SettingsError> {
    write(&app, &webview, &state, false, |txn| {
        txn.set_launch_on_login(enabled, &mut |on| sync_autostart(&app, &state, on))
    })
}

/// Claims the one-time first-run orientation. Returns `true` at most once per
/// installation, and records that fact before returning, so reopening the
/// welcome screen or relaunching never re-triggers a first run. Not announced:
/// it is bookkeeping, not a setting either window shows.
#[tauri::command]
pub fn take_orientation(state: State<'_, Shared>) -> bool {
    state.take_orientation()
}

/// Opens the settings window. Used by the welcome screen, which is a window of
/// its own and so cannot simply scroll the user to the controls.
#[tauri::command]
pub fn open_settings<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, Shared>,
) -> Result<(), String> {
    crate::window::open_settings(&app, state.build_kind()).map_err(|err| err.to_string())
}

/// Reopens the welcome screen on demand, from the settings footer.
///
/// This command must be asynchronous even though the window operation itself
/// is synchronous. On Windows, a synchronous IPC command runs inside WebView2's
/// message callback; building another WebView there waits on the event loop
/// that is still servicing that callback and deadlocks. Returning a future lets
/// the callback finish before the queued main-thread operation runs.
#[tauri::command]
pub async fn open_welcome<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    let (sender, mut receiver) = tauri::async_runtime::channel(1);
    let handle = app.clone();

    app.run_on_main_thread(move || {
        let result = crate::window::open_welcome(&handle).map_err(|err| err.to_string());
        if result.is_ok() {
            if let Err(err) = crate::window::close_settings(&handle) {
                log::warn!("could not close the settings window: {err}");
            }
        }
        if sender.try_send(result).is_err() {
            log::error!("could not return the welcome window result to the settings window");
        }
    })
    .map_err(|err| err.to_string())?;

    receiver
        .recv()
        .await
        .ok_or_else(|| "the welcome window operation did not complete".to_string())?
}

/// Lets the welcome window take the keyboard for its closing slide.
///
/// The walkthrough is keyboard-driven from the first slide to the last, but the
/// first four slides are driven by *global* shortcuts, which do not need this
/// window focused — and must not have it, or Tile would be moving the very
/// window the user is being taught with. The closing slide is the one step
/// whose key is an ordinary keystroke, so it is the one step that needs the
/// window to actually be listening.
#[tauri::command]
pub fn focus_welcome<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    crate::window::focus_welcome(&app).map_err(|err| err.to_string())
}

/// Closes the welcome window, returning Tile to the menu bar first.
///
/// The closing slide promotes Tile to a regular app so the window can hold the
/// keyboard; this hands that back. It is a command rather than a window event
/// handler because registering `on_window_event` for this window — on the
/// handle or on the builder — stops it from ever appearing, so the close has to
/// be the thing that announces itself.
#[tauri::command]
pub fn close_welcome<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    crate::window::close_welcome(&app).map_err(|err| err.to_string())
}

/// Restores every default. If the login item cannot be changed, everything
/// else is still restored and launch-at-login keeps its current value, so the
/// preference keeps matching the OS; the error says so.
#[tauri::command]
pub fn reset_to_defaults<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    state: State<'_, Shared>,
) -> Result<Config, SettingsError> {
    write(&app, &webview, &state, true, |txn| {
        txn.restore_defaults(&mut |on| sync_autostart(&app, &state, on))
    })
}

/// Puts back the settings the last [`reset_to_defaults`] replaced, or returns
/// `None` once any other change has been made since, from any window, so an
/// undo can never overwrite a newer choice. The login item is handled as in
/// reset: if it cannot be changed, it keeps its current value and the error
/// says so.
#[tauri::command]
pub fn undo_reset_to_defaults<R: Runtime>(
    app: AppHandle<R>,
    webview: Webview<R>,
    state: State<'_, Shared>,
) -> Result<Option<Config>, SettingsError> {
    write(&app, &webview, &state, true, |txn| {
        txn.undo_restore_defaults(&mut |on| sync_autostart(&app, &state, on))
    })
}

#[tauri::command]
pub fn perform_action(state: State<'_, Shared>, action: WindowAction) -> Result<(), String> {
    state
        .perform_action(action)
        .map(|_| ())
        .map_err(|err| err.to_string())
}

/// Reports what the welcome walkthrough can honestly ask for on this machine.
#[tauri::command]
pub fn get_welcome_status(state: State<'_, Shared>) -> Result<WelcomeStatusDto, String> {
    let screen_count = state.screen_count().map_err(|err| err.to_string())?;
    let has_movable_window = state.has_movable_window().map_err(|err| err.to_string())?;
    let current_screen = state
        .current_screen_index()
        .map_err(|err| err.to_string())?;
    Ok(WelcomeStatusDto {
        screen_count,
        has_movable_window,
        current_screen,
        display_neighbors: state.display_neighbors().map_err(|err| err.to_string())?,
    })
}

#[tauri::command]
pub fn get_permission_status<R: Runtime>(
    app: AppHandle<R>,
    prompt: bool,
) -> Result<PermissionStatusDto, String> {
    crate::permission::refresh(&app, prompt)
        .map(PermissionStatusDto::from)
        .map_err(|err| err.to_string())
}

/// What the settings window needs to explain how to grant Accessibility.
#[tauri::command]
pub fn get_accessibility_help(state: State<'_, Shared>) -> AccessibilityHelpDto {
    AccessibilityHelpDto {
        grant_step: state.grant_step().into(),
        app_bundle: crate::permission::running_app_bundle().map(|path| path.display().to_string()),
    }
}

/// The settings window's primary grant button. Every press ends with the
/// Privacy & Security pane open, so it can never be a silent no-op. The first
/// press this session also asks macOS for its one-time prompt, which lists Tile
/// in the pane; macOS may already have used that prompt in an earlier launch,
/// in which case it shows nothing. Returns which step this was.
#[tauri::command]
pub fn request_accessibility<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, Shared>,
) -> Result<GrantStepDto, String> {
    let step = state.grant_step();
    if step == GrantStep::Prompt {
        let status = crate::permission::refresh(&app, true).map_err(|err| err.to_string())?;
        if status != PermissionStatus::Denied {
            return Ok(step.into());
        }
    }
    crate::permission::open_accessibility_settings()?;
    Ok(step.into())
}

#[tauri::command]
pub fn open_accessibility_settings() -> Result<(), String> {
    crate::permission::open_accessibility_settings()
}

/// Shows the running `Tile.app` in Finder, so it can be dragged into the
/// Accessibility list when it is missing. The path comes from the running
/// process, never from the UI.
#[tauri::command]
pub fn reveal_app_bundle<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;

    let bundle = crate::permission::running_app_bundle()
        .ok_or("This copy of Tile is not running from an app bundle.")?;
    app.opener()
        .reveal_item_in_dir(bundle)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub fn get_hotkey_status(state: State<'_, Shared>) -> HotkeyStatusDto {
    hotkey_status_dto(state.hotkey_status())
}

/// The status as the settings UI reads it, both on request and from the
/// `hotkey-status-changed` event.
pub fn hotkey_status_dto(status: crate::state::HotkeyStatus) -> HotkeyStatusDto {
    let report = status.report.as_ref();
    HotkeyStatusDto {
        bindings: report
            .map(|report| {
                report
                    .bindings
                    .iter()
                    .map(HotkeyBindingStatusDto::from)
                    .collect()
            })
            .unwrap_or_default(),
        hook_installed: report.is_some_and(|report| report.hook_installed),
        hook_unavailable: report.is_some_and(|report| report.hook_unavailable),
        apply_error: status.apply_error,
    }
}

#[tauri::command]
pub fn get_update_status(manager: State<'_, Arc<UpdateManager>>) -> UpdateStatusDto {
    manager.status().into()
}

/// Opens the active log folder in the file manager. The path comes strictly
/// from backend state, never from the UI.
#[tauri::command]
pub fn open_log_folder<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;

    let dir = crate::logging::active_log_dir()
        .ok_or_else(|| "Tile has no log folder on this machine.".to_string())?;
    app.opener()
        .open_path(dir.display().to_string(), None::<&str>)
        .map_err(|err| err.to_string())
}

/// Returns a privacy-safe plain-text diagnostics report for bug reports and
/// local troubleshooting.
#[tauri::command]
pub fn get_debug_info<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, Shared>,
    updates: State<'_, Arc<UpdateManager>>,
) -> String {
    let permission = crate::permission::refresh(&app, false).map_err(|err| err.to_string());
    let screens = state.screens().map_err(|err| err.to_string());
    let (home_dir, username) = crate::diagnostics::current_user_redaction_context();
    let launched_by_login_item = autostart::launched_by_login_item(std::env::args().skip(1));
    let snapshot = crate::diagnostics::DebugSnapshot {
        version: env!("CARGO_PKG_VERSION"),
        build_kind: state.build_kind(),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        pid: std::process::id(),
        launched_by_login_item,
        uptime: state.uptime(),
        previous_session: crate::logging::previous_session(),
        permission,
        macos_bundled: cfg!(target_os = "macos")
            .then(|| crate::permission::running_app_bundle().is_some()),
        update_status: updates.status(),
        screens,
        hotkey_status: state.hotkey_status(),
        windows_hook_diagnostics: state.hook_diagnostics(),
        config: state.config(),
        config_recovery: state.initial_config_recovery(),
        saves_blocked: state.saves_blocked(),
        config_dir: state.config_dir().map(std::path::Path::to_path_buf),
        log_dir: crate::logging::active_log_dir().map(std::path::Path::to_path_buf),
        home_dir,
        username,
        recent_actions: state.recent_actions(),
    };
    crate::diagnostics::format_debug_info(&snapshot)
}

/// Opens the dedicated update window, optionally starting a check on arrival.
/// Used by the About window, whose only update affordance is to hand the user
/// over to the screen that can actually install one.
#[tauri::command]
pub fn open_update_window<R: Runtime>(
    app: AppHandle<R>,
    check_for_updates: bool,
) -> Result<(), String> {
    crate::window::open_updates(&app, check_for_updates).map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn check_for_updates<R: Runtime>(
    app: AppHandle<R>,
    manager: State<'_, Arc<UpdateManager>>,
) -> Result<UpdateStatusDto, UpdateError> {
    let manager = manager.inner().clone();
    manager.check(&app).await.map(UpdateStatusDto::from)
}

#[tauri::command]
pub async fn install_update<R: Runtime>(
    app: AppHandle<R>,
    manager: State<'_, Arc<UpdateManager>>,
    relaunch_after_install: bool,
) -> Result<UpdateStatusDto, UpdateError> {
    let manager = manager.inner().clone();
    manager
        .install(&app, relaunch_after_install)
        .await
        .map(UpdateStatusDto::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_store::{config_file_path, ConfigRecovery, RecoveryKind};

    #[test]
    fn recovery_reveal_target_prefers_backup_then_untouched_newer_config_then_dir() {
        let dir = std::env::temp_dir().join(format!(
            "tile-reveal-target-{}-{}",
            std::process::id(),
            line!()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let config_path = config_file_path(&dir);
        let backup_path = dir.join("config.v3-backup-42.json");

        // Kept backup always wins.
        let with_backup = ConfigRecovery {
            kind: RecoveryKind::NewerVersion,
            reset_fields: vec![],
            schema_version: Some(3),
            backup_path: Some(backup_path.clone()),
        };
        assert_eq!(
            recovery_reveal_target(Some(&with_backup), Some(&dir)),
            Some(RevealTarget::RevealFile(backup_path))
        );

        // Untouched newer-version file reveals config.json when present...
        let untouched_newer = ConfigRecovery {
            kind: RecoveryKind::NewerVersion,
            reset_fields: vec![],
            schema_version: Some(3),
            backup_path: None,
        };
        std::fs::write(&config_path, b"{}").unwrap();
        assert_eq!(
            recovery_reveal_target(Some(&untouched_newer), Some(&dir)),
            Some(RevealTarget::RevealFile(config_path.clone()))
        );

        // ...and falls back to the config dir if config.json was removed.
        std::fs::remove_file(&config_path).unwrap();
        assert_eq!(
            recovery_reveal_target(Some(&untouched_newer), Some(&dir)),
            Some(RevealTarget::OpenDir(dir.clone()))
        );

        // Backup-failed corrupt config opens the directory.
        let corrupt_no_backup = ConfigRecovery {
            kind: RecoveryKind::Corrupt,
            reset_fields: vec![],
            schema_version: None,
            backup_path: None,
        };
        assert_eq!(
            recovery_reveal_target(Some(&corrupt_no_backup), Some(&dir)),
            Some(RevealTarget::OpenDir(dir.clone()))
        );

        // Without a config dir or backup, there is nothing to reveal.
        assert_eq!(recovery_reveal_target(Some(&untouched_newer), None), None);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
