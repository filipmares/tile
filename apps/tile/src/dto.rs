//! Serializable mirrors of the `tile-platform` types that cross the Tauri
//! bridge.
//!
//! `PermissionStatus` and hotkey route types live in `tile-platform` and do not
//! derive serde, and that crate is owned by other agents, so we mirror them
//! here rather than editing it.

use serde::{Deserialize, Serialize};
use tile_core::{ActionTarget, Hotkey, WindowAction};
use tile_platform::{HotkeyBindingStatus, HotkeyRoute, PermissionStatus};

use crate::build_kind::BuildKind;
use crate::config_store::{ConfigRecovery, RecoveryKind};
use crate::permission::GrantStep;
use crate::update::{UpdateErrorKind, UpdateStatus};

/// Serializable form of [`BuildKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BuildKindDto {
    Development,
    Installed,
}

impl From<BuildKind> for BuildKindDto {
    fn from(kind: BuildKind) -> Self {
        match kind {
            BuildKind::Development => BuildKindDto::Development,
            BuildKind::Installed => BuildKindDto::Installed,
        }
    }
}

/// What the settings UI needs to know about the binary it is talking to: which
/// kind of build it is, and where that build keeps its config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfoDto {
    pub kind: BuildKindDto,
    /// `None` when no config directory could be resolved, in which case
    /// settings live in memory only for this run.
    pub config_dir: Option<String>,
}

/// Tells the settings UI that this launch could not load the saved settings
/// as-is: the file was unreadable and Tile started from defaults, some
/// settings were reset or cleared while the rest were kept, or the file came
/// from a newer Tile and only what this version understands was loaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigRecoveryDto {
    /// Why the saved file could not be loaded as-is.
    pub kind: ConfigRecoveryKindDto,
    /// Exact JSON field paths that could not be read and fell back to defaults
    /// (or were cleared, for unreadable shortcuts).
    pub reset_fields: Vec<String>,
    /// The file's declared `schemaVersion` when `kind` is `newer-version`.
    pub schema_version: Option<u32>,
    /// Where the original file was kept, or `None` when a `newer-version` file
    /// is still untouched on disk or an unreadable file could not be moved
    /// aside (in which case settings are not saved this session).
    pub backup_path: Option<String>,
}

/// Serializable form of [`RecoveryKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConfigRecoveryKindDto {
    Corrupt,
    PartialReset,
    NewerVersion,
}

impl From<RecoveryKind> for ConfigRecoveryKindDto {
    fn from(kind: RecoveryKind) -> Self {
        match kind {
            RecoveryKind::Corrupt => Self::Corrupt,
            RecoveryKind::PartialReset => Self::PartialReset,
            RecoveryKind::NewerVersion => Self::NewerVersion,
        }
    }
}

impl From<&ConfigRecovery> for ConfigRecoveryDto {
    fn from(recovery: &ConfigRecovery) -> Self {
        ConfigRecoveryDto {
            kind: recovery.kind.into(),
            reset_fields: recovery.reset_fields.clone(),
            schema_version: recovery.schema_version,
            backup_path: recovery
                .backup_path
                .as_ref()
                .map(|path| path.display().to_string()),
        }
    }
}

/// Serializable form of [`PermissionStatus`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionStatusDto {
    Granted,
    Denied,
    NotRequired,
}

impl From<PermissionStatus> for PermissionStatusDto {
    fn from(status: PermissionStatus) -> Self {
        match status {
            PermissionStatus::Granted => PermissionStatusDto::Granted,
            PermissionStatus::Denied => PermissionStatusDto::Denied,
            PermissionStatus::NotRequired => PermissionStatusDto::NotRequired,
        }
    }
}

/// Serializable form of [`GrantStep`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GrantStepDto {
    Prompt,
    OpenSettings,
}

impl From<GrantStep> for GrantStepDto {
    fn from(step: GrantStep) -> Self {
        match step {
            GrantStep::Prompt => GrantStepDto::Prompt,
            GrantStep::OpenSettings => GrantStepDto::OpenSettings,
        }
    }
}

/// What the permission panel needs to guide the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessibilityHelpDto {
    /// What the primary grant button does next.
    pub grant_step: GrantStepDto,
    /// The running `.app` bundle, or `None` for an unbundled development
    /// binary (and on platforms without bundles).
    pub app_bundle: Option<String>,
}

/// Serializable form of one binding's current native route.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyBindingStatusDto {
    pub hotkey: Hotkey,
    pub action: WindowAction,
    pub route: HotkeyRouteDto,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HotkeyRouteDto {
    Registered,
    Intercepted,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyStatusDto {
    pub bindings: Vec<HotkeyBindingStatusDto>,
    pub hook_installed: bool,
    /// The keyboard hook keeps failing, so intercepted shortcuts do nothing
    /// until it recovers.
    pub hook_unavailable: bool,
    pub apply_error: Option<String>,
}

/// Serializable update state consumed by the tray-adjacent settings UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum UpdateStatusDto {
    Unavailable,
    Idle,
    Checking,
    Current,
    Available {
        version: String,
        notes: Option<String>,
        date: Option<String>,
    },
    Downloading {
        version: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    ReadyToRelaunch {
        version: String,
    },
    /// Only the cause crosses to the UI; the raw updater text stays in the log.
    Error {
        kind: UpdateErrorKind,
    },
}

impl From<UpdateStatus> for UpdateStatusDto {
    fn from(status: UpdateStatus) -> Self {
        match status {
            UpdateStatus::Unavailable => Self::Unavailable,
            UpdateStatus::Idle => Self::Idle,
            UpdateStatus::Checking => Self::Checking,
            UpdateStatus::Current => Self::Current,
            UpdateStatus::Available {
                version,
                notes,
                date,
            } => Self::Available {
                version,
                notes,
                date,
            },
            UpdateStatus::Downloading {
                version,
                downloaded_bytes,
                total_bytes,
            } => Self::Downloading {
                version,
                downloaded_bytes,
                total_bytes,
            },
            #[cfg(target_os = "macos")]
            UpdateStatus::ReadyToRelaunch { version } => Self::ReadyToRelaunch { version },
            UpdateStatus::Error { kind } => Self::Error { kind },
        }
    }
}

impl From<HotkeyRoute> for HotkeyRouteDto {
    fn from(route: HotkeyRoute) -> Self {
        match route {
            HotkeyRoute::Registered => Self::Registered,
            HotkeyRoute::Intercepted => Self::Intercepted,
            HotkeyRoute::Unavailable => Self::Unavailable,
        }
    }
}

impl From<&HotkeyBindingStatus> for HotkeyBindingStatusDto {
    fn from(status: &HotkeyBindingStatus) -> Self {
        Self {
            hotkey: status.binding.hotkey,
            action: status.binding.action,
            route: status.route.into(),
            reason: status.reason.clone(),
        }
    }
}

/// What the welcome window needs to know about the machine it is running on,
/// so it can only ask the user to do things that would actually work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WelcomeStatusDto {
    /// Connected displays. One means there is nowhere to throw a window to.
    pub screen_count: usize,
    /// Whether something Tile could move is focused right now.
    pub has_movable_window: bool,
    /// Which display the window a shortcut would move is on, counted left to
    /// right, so the stage can start its pane on the screen the user is
    /// actually looking at rather than always on the leftmost one. Falls back
    /// to the primary display when `has_movable_window` is false, since there
    /// is then no window to take the answer from.
    pub current_screen: usize,
    pub display_neighbors: Vec<std::collections::BTreeMap<WindowAction, usize>>,
}

/// An action the user just performed, reported to the welcome window.
///
/// `has_window` is the honest part: an action that found nothing to act on
/// still succeeds, and a walkthrough that ticked a step off for it would be
/// lying. `moved` is narrower — it says the window actually went somewhere, so
/// `moved: false` alongside `had_window: true` means the window was already in
/// position rather than that anything failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionPerformedDto {
    pub action: ActionTarget,
    /// True when single-hold composition produced this step (a width-preserving
    /// side-rail move or a vertical-center `CenterHalf` step).
    pub composed: bool,
    pub moved: bool,
    pub had_window: bool,
    /// The display the window is on, or heading for, counted left to right.
    /// The stage follows it, so the miniature keeps mirroring the real window
    /// even when Tile moved one the walkthrough never knew about. `None` only
    /// when there was no window to act on: a no-op still reports the display
    /// the window is already sitting on.
    pub screen: Option<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The settings UI branches on these exact strings; they are the wire
    /// contract with `ui/src/types.ts`.
    #[test]
    fn build_info_serializes_the_shape_the_ui_expects() {
        let json = serde_json::to_string(&BuildInfoDto {
            kind: BuildKind::Development.into(),
            config_dir: Some("/tmp/tile".to_string()),
        })
        .unwrap();
        assert_eq!(json, r#"{"kind":"development","configDir":"/tmp/tile"}"#);
    }

    #[test]
    fn an_installed_build_serializes_as_installed() {
        let json = serde_json::to_string(&BuildInfoDto {
            kind: BuildKind::Installed.into(),
            config_dir: None,
        })
        .unwrap();
        assert_eq!(json, r#"{"kind":"installed","configDir":null}"#);
    }

    #[test]
    fn update_status_serializes_the_ui_contract() {
        let available = UpdateStatusDto::from(UpdateStatus::Available {
            version: "1.2.3".into(),
            notes: Some("What changed".into()),
            date: None,
        });
        assert_eq!(
            serde_json::to_string(&available).unwrap(),
            r#"{"status":"available","version":"1.2.3","notes":"What changed","date":null}"#
        );

        let progress = UpdateStatusDto::from(UpdateStatus::Downloading {
            version: "1.2.3".into(),
            downloaded_bytes: 512,
            total_bytes: Some(1024),
        });
        assert_eq!(
            serde_json::to_string(&progress).unwrap(),
            r#"{"status":"downloading","version":"1.2.3","downloadedBytes":512,"totalBytes":1024}"#
        );

        let failed = UpdateStatusDto::from(UpdateStatus::Error {
            kind: crate::update::UpdateErrorKind::Signature,
        });
        assert_eq!(
            serde_json::to_string(&failed).unwrap(),
            r#"{"status":"error","kind":"signature"}"#
        );
    }

    #[test]
    fn config_recovery_serializes_the_ui_contract() {
        let partial = ConfigRecoveryDto::from(&ConfigRecovery {
            kind: RecoveryKind::PartialReset,
            reset_fields: vec!["gap".into(), "keys.left-half".into()],
            schema_version: None,
            backup_path: Some(std::path::PathBuf::from("/tmp/config.corrupt-42.json")),
        });
        assert_eq!(
            serde_json::to_string(&partial).unwrap(),
            r#"{"kind":"partial-reset","resetFields":["gap","keys.left-half"],"schemaVersion":null,"backupPath":"/tmp/config.corrupt-42.json"}"#
        );

        let newer = ConfigRecoveryDto::from(&ConfigRecovery {
            kind: RecoveryKind::NewerVersion,
            reset_fields: vec![],
            schema_version: Some(3),
            backup_path: None,
        });
        assert_eq!(
            serde_json::to_string(&newer).unwrap(),
            r#"{"kind":"newer-version","resetFields":[],"schemaVersion":3,"backupPath":null}"#
        );
    }

    #[test]
    fn action_performed_serializes_the_ui_contract() {
        let dto = ActionPerformedDto {
            action: ActionTarget::Corner(tile_core::Corner::TopRight),
            composed: true,
            moved: true,
            had_window: true,
            screen: Some(0),
        };
        assert_eq!(
            serde_json::to_string(&dto).unwrap(),
            r#"{"action":"top-right","composed":true,"moved":true,"hadWindow":true,"screen":0}"#
        );
    }
}
