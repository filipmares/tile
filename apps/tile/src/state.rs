//! Shared application state and the action pipeline that is the heart of Tile.
//!
//! Threading model:
//! * The **main thread** runs Tauri's event loop and owns tray/menu handling.
//!   On macOS the hotkey backend must be constructed here (Carbon
//!   `RegisterEventHotKey` needs the main thread's run loop), which is why the
//!   backend is built inside Tauri's `setup` closure.
//! * A single **worker thread** owns the [`std::sync::mpsc::Receiver`] end of
//!   the action channel, which carries both hotkey presses and tray menu
//!   clicks as [`ActionRequest`]s, and drains it through
//!   [`AppState::perform_action_preemptible`].
//! * The window backend, engine and hotkey backend are each behind a [`Mutex`]
//!   inside [`AppState`], which Tauri manages, so both the worker thread and
//!   the command handlers (settings window) drive the same pipeline.
//!
//! # Why an animated move still holds both locks
//!
//! With animation enabled, a single action occupies the backend and engine
//! locks for the configured animation duration — 250 ms by default on macOS and
//! 220 ms elsewhere, see [`tile_core::AnimationConfig`] — rather than for one
//! `SetWindowPos`. That is deliberate.
//!
//! [`tile_core::Engine::plan`] plans against the window's *current* frame, and
//! [`tile_core::Engine::commit`] has to run before the next `plan` for size
//! cycling and Restore to work. Animating on a separate thread would break
//! both: a second hotkey would plan against a meaningless mid-flight rectangle,
//! and the first move would commit after the second was already planned. Keeping
//! the pipeline strictly sequential means animation changes *nothing* about the
//! engine's view of the world.
//!
//! The cost is bounded and invisible: the only other users of these locks are
//! the settings commands, which are user-driven and infrequent, and the
//! permission monitor, which checks every few seconds. Rapid hotkeys are handled by
//! preemption instead of by queueing — see
//! [`AppState::perform_action_preemptible`].

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use tile_core::{
    ActionTarget, AnimationConfig, AnimationParams, Animator, Config, Engine, Modifiers,
    NoOpReason, Plan, Rect, Screen, ShortcutGroup, WindowAction, WindowId, WindowRollback,
    WindowSnapshot,
};
use tile_platform::{
    AnimationSession, HookDiagnosticsReader, HookDiagnosticsSummary, HotkeyApplyReport,
    HotkeyBackend, HotkeyBinding, PermissionStatus, PlatformError, WindowBackend,
};

use crate::animate::{self, Interruption, Pacer, SleepPacer};
use crate::build_kind::BuildKind;
use crate::config_store;
use crate::permission::{GrantStep, PermissionTracker, Transition};
use crate::ratelimit::RateLimiter;
use crate::settings_error::SettingsError;

/// Maximum number of sanitized action outcomes retained in memory for diagnostics.
pub const ACTION_TRACE_CAPACITY: usize = 16;

/// How long a `PermissionDenied` dialog is suppressed after being shown once.
const PERMISSION_DIALOG_COOLDOWN: Duration = Duration::from_secs(20);

/// How long a failed tray-menu action stays quiet after telling the user once.
const MENU_NOTICE_COOLDOWN: Duration = Duration::from_secs(10);

/// Recorded when the OS or target application clamped a moved window away from
/// Tile's planned rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampInfo {
    pub planned: Rect,
    pub actual: Rect,
}

impl ClampInfo {
    /// Returns `Some` when `actual` differs from `planned` by more than Tile's
    /// applied tolerance (2 native units).
    pub fn detect(planned: Rect, actual: Rect) -> Option<Self> {
        if planned.approx_eq(&actual, 2.0) {
            None
        } else {
            Some(Self { planned, actual })
        }
    }
}

/// Sanitized outcome of one action in the bounded diagnostics ring buffer.
/// Never carries window titles, app content, or raw file paths.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ActionTraceOutcome {
    Moved {
        screen: Option<usize>,
        clamped: Option<ClampInfo>,
    },
    NoOp(NoOpReason),
    NoWindow,
    PermissionDenied,
    Failed(&'static str),
}

/// One sanitized entry in the bounded recent-actions ring buffer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionTraceEntry {
    pub timestamp: SystemTime,
    pub target: ActionTarget,
    pub composed: bool,
    pub outcome: ActionTraceOutcome,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HotkeyStatus {
    pub report: Option<HotkeyApplyReport>,
    pub apply_error: Option<String>,
}

/// Locks a mutex, recovering the guard even if a previous holder panicked, so a
/// poisoned lock can never crash the tray app.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Everything the app needs to service hotkeys, tray clicks and commands.
pub struct AppState {
    backend: Mutex<Box<dyn WindowBackend>>,
    hotkeys: Mutex<Box<dyn HotkeyBackend>>,
    engine: Mutex<Engine>,
    build_kind: BuildKind,
    config_dir: Option<PathBuf>,
    hotkey_status: Mutex<HotkeyStatus>,
    /// Told after every apply so the app can push the new status out.
    hotkey_status_notifier: Mutex<Option<Box<dyn Fn() + Send>>>,
    permission_dialog_limiter: Mutex<RateLimiter>,
    menu_notice_limiter: Mutex<RateLimiter>,
    /// The shared Accessibility permission state. See [`crate::permission`].
    permission: Mutex<PermissionTracker>,
    /// Whether the one-time first-run orientation is still owed to the user.
    /// Set once at startup and cleared as soon as the settings UI claims it,
    /// so a reopened settings window never shows it twice in one session.
    orientation_pending: AtomicBool,
    /// An unreadable, partially reset, or newer-schema config notice, until
    /// the user dismisses it.
    config_recovery: Mutex<Option<config_store::ConfigRecovery>>,
    /// Schema version of a newer-schema `config.json` that was left untouched
    /// on disk at startup and must be backed up before the first save
    /// overwrites it — even if the user dismissed the notice first.
    pending_newer_backup: Mutex<Option<u32>>,
    /// Recovery metadata retained for diagnostics even after the user dismisses
    /// the Settings banner, updated if a deferred newer-schema backup runs.
    diagnostic_config_recovery: Mutex<Option<config_store::ConfigRecovery>>,
    /// Set when an unreadable or partially reset config could not be moved
    /// aside. Saving would overwrite the user's only copy, so nothing is
    /// written this session.
    saves_blocked: bool,
    /// When this `AppState` was created, used for diagnostic uptime reporting.
    started_at: Instant,
    /// Lock-free reader for platform hook diagnostics (Windows only), stored
    /// outside the `hotkeys` mutex so inspecting it never blocks.
    hook_diagnostics: Option<HookDiagnosticsReader>,
    /// Bounded ring buffer of recent sanitized action outcomes.
    action_trace: Mutex<VecDeque<ActionTraceEntry>>,
    /// The config a restore-defaults replaced, until any other settings
    /// change makes undoing it unsafe.
    reset_undo: Mutex<Option<Config>>,
    /// Serializes settings writes across every window; see
    /// [`SettingsTransaction`].
    settings: Mutex<()>,
    /// Bumped by every committed settings write, so a caller can tell whether
    /// a transaction changed anything and other windows need telling.
    revision: AtomicU64,
}

/// Changes the OS login item, as the settings commands do. Injected so the
/// transaction can be exercised without a running app.
pub type LoginItem<'a> = dyn FnMut(bool) -> Result<(), SettingsError> + 'a;

/// Exclusive access to the settings for one whole read, login item, save and
/// apply sequence.
///
/// The settings and welcome windows can both be open and both write, so a
/// change like launch at login — which reads the old value, moves the OS
/// login item, saves, and may have to move the login item back — must not
/// interleave with another window's write. Every settings write holds one of
/// these from its first read to its last side effect.
///
/// Nothing done under it may wait on the main thread: Tauri runs synchronous
/// commands there, so a holder that blocked on it would deadlock against the
/// next command. Tray menu updates happen after it is dropped; emitting an
/// event only queues work and is safe under it. The lock is not reentrant:
/// while holding one, use its methods, never the [`AppState`] conveniences
/// that take their own.
pub struct SettingsTransaction<'a> {
    state: &'a AppState,
    _guard: MutexGuard<'a, ()>,
}

impl AppState {
    pub fn new(
        backend: Box<dyn WindowBackend>,
        hotkeys: Box<dyn HotkeyBackend>,
        config: Config,
        build_kind: BuildKind,
        config_dir: Option<PathBuf>,
        orientation_pending: bool,
    ) -> Self {
        let hook_diagnostics = hotkeys.diagnostics_reader();
        Self {
            backend: Mutex::new(backend),
            hotkeys: Mutex::new(hotkeys),
            engine: Mutex::new(Engine::new(config)),
            build_kind,
            config_dir,
            hotkey_status: Mutex::new(HotkeyStatus::default()),
            hotkey_status_notifier: Mutex::new(None),
            permission_dialog_limiter: Mutex::new(RateLimiter::new(PERMISSION_DIALOG_COOLDOWN)),
            menu_notice_limiter: Mutex::new(RateLimiter::new(MENU_NOTICE_COOLDOWN)),
            permission: Mutex::new(PermissionTracker::new()),
            orientation_pending: AtomicBool::new(orientation_pending),
            config_recovery: Mutex::new(None),
            pending_newer_backup: Mutex::new(None),
            diagnostic_config_recovery: Mutex::new(None),
            saves_blocked: false,
            started_at: Instant::now(),
            hook_diagnostics,
            action_trace: Mutex::new(VecDeque::with_capacity(ACTION_TRACE_CAPACITY)),
            reset_undo: Mutex::new(None),
            settings: Mutex::new(()),
            revision: AtomicU64::new(0),
        }
    }

    /// Starts a settings write, waiting for any other window's to finish.
    pub fn settings_transaction(&self) -> SettingsTransaction<'_> {
        SettingsTransaction {
            state: self,
            _guard: lock(&self.settings),
        }
    }

    /// Records that this launch could not load the saved config as-is.
    ///
    /// For `Corrupt` and `PartialReset`, a missing backup means the old file
    /// could not be kept, so saving is switched off for the session. For
    /// `NewerVersion`, the file was intentionally left untouched on disk and
    /// will be backed up lazily on the first settings save.
    pub fn with_config_recovery(mut self, recovery: Option<config_store::ConfigRecovery>) -> Self {
        self.saves_blocked = recovery.as_ref().is_some_and(|recovery| {
            recovery.kind != config_store::RecoveryKind::NewerVersion
                && recovery.backup_path.is_none()
        });
        let pending_newer = recovery.as_ref().and_then(|recovery| {
            (recovery.kind == config_store::RecoveryKind::NewerVersion
                && recovery.backup_path.is_none())
            .then(|| {
                recovery
                    .schema_version
                    .unwrap_or(tile_core::CONFIG_SCHEMA_VERSION + 1)
            })
        });
        self.pending_newer_backup = Mutex::new(pending_newer);
        self.diagnostic_config_recovery = Mutex::new(recovery.clone());
        self.config_recovery = Mutex::new(recovery);
        self
    }

    /// Startup config recovery metadata, retained even after the user dismisses
    /// the Settings banner (and reflecting any deferred newer-schema backup).
    pub fn initial_config_recovery(&self) -> Option<config_store::ConfigRecovery> {
        lock(&self.diagnostic_config_recovery).clone()
    }

    /// Whether config writes are suppressed for this session because a corrupt
    /// config could not be backed up.
    pub fn saves_blocked(&self) -> bool {
        self.saves_blocked
    }

    /// Elapsed time since this process initialized its state.
    pub fn uptime(&self) -> Duration {
        self.started_at.elapsed()
    }

    /// Snapshot of connected displays from the window backend.
    pub fn screens(&self) -> tile_platform::Result<Vec<Screen>> {
        lock(&self.backend).screens()
    }

    /// Non-blocking snapshot of platform hook diagnostic counters, when
    /// supported by the active hotkey backend.
    pub fn hook_diagnostics(&self) -> Option<HookDiagnosticsSummary> {
        self.hook_diagnostics.as_ref().map(|read| read())
    }

    /// Sanitized recent action outcomes, oldest first, capped at
    /// [`ACTION_TRACE_CAPACITY`].
    pub fn recent_actions(&self) -> Vec<ActionTraceEntry> {
        lock(&self.action_trace).iter().copied().collect()
    }

    fn push_action_traces(&self, entries: Vec<ActionTraceEntry>) {
        if entries.is_empty() {
            return;
        }
        let mut trace = lock(&self.action_trace);
        for entry in entries {
            if trace.len() >= ACTION_TRACE_CAPACITY {
                trace.pop_front();
            }
            trace.push_back(entry);
        }
    }

    /// The pending notice about an unreadable config, if it has not been
    /// dismissed yet.
    pub fn config_recovery(&self) -> Option<config_store::ConfigRecovery> {
        lock(&self.config_recovery).clone()
    }

    /// Dismisses the notice for the rest of this session. The backup itself is
    /// left exactly where it is.
    pub fn dismiss_config_recovery(&self) {
        lock(&self.config_recovery).take();
    }

    /// Whether the first-run orientation still needs showing, without
    /// consuming it.
    pub fn orientation_pending(&self) -> bool {
        self.orientation_pending.load(Ordering::Relaxed)
    }

    /// Claims the pending orientation in a transaction of its own; see
    /// [`SettingsTransaction::take_orientation`].
    pub fn take_orientation(&self) -> bool {
        self.settings_transaction().take_orientation()
    }

    /// Whether this binary is a local development build or an installed one.
    pub fn build_kind(&self) -> BuildKind {
        self.build_kind
    }

    /// Where the config is being read from and written to, if anywhere.
    pub fn config_dir(&self) -> Option<&Path> {
        self.config_dir.as_deref()
    }

    /// A snapshot of the current configuration.
    pub fn config(&self) -> Config {
        lock(&self.engine).config.clone()
    }

    /// The last confirmed native routes and the latest apply error, if any.
    pub fn hotkey_status(&self) -> HotkeyStatus {
        lock(&self.hotkey_status).clone()
    }

    /// Reports the OS permission status, optionally prompting the user. The
    /// prompt must only ever be requested from the main thread.
    pub fn permission_status(&self, prompt: bool) -> tile_platform::Result<PermissionStatus> {
        lock(&self.backend).permission_status(prompt)
    }

    /// Checks trust and records it in the shared tracker, returning the
    /// transition it caused. Callers should go through
    /// [`crate::permission::refresh`], which acts on that transition.
    ///
    /// The tracker stays locked across the check (tracker, then backend — the
    /// only order these two are ever taken in), so two concurrent checks can
    /// never record their answers out of order and invent a transition.
    pub fn refresh_permission(
        &self,
        prompt: bool,
    ) -> tile_platform::Result<(PermissionStatus, Option<(Transition, u64)>)> {
        let mut tracker = lock(&self.permission);
        if prompt {
            tracker.mark_prompted();
        }
        let status = self.permission_status(prompt)?;
        let transition = tracker
            .observe(status)
            .map(|transition| (transition, tracker.generation()));
        Ok((status, transition))
    }

    /// The latest permission transition's generation. See
    /// [`crate::permission::refresh`].
    pub fn permission_generation(&self) -> u64 {
        lock(&self.permission).generation()
    }

    /// Whether Tile is known to lack the permission it needs right now.
    pub fn permission_blocked(&self) -> bool {
        lock(&self.permission).is_blocked()
    }

    /// What the settings window's grant button should do next.
    pub fn grant_step(&self) -> GrantStep {
        lock(&self.permission).grant_step()
    }

    /// How long the permission monitor should wait before checking again.
    pub fn permission_poll_interval(&self) -> Duration {
        lock(&self.permission).poll_interval()
    }

    /// How many displays are connected right now.
    ///
    /// The welcome window asks so it can leave out the "send it to your other
    /// display" step on a laptop with nothing plugged in, rather than teaching
    /// a shortcut that would do nothing.
    pub fn screen_count(&self) -> tile_platform::Result<usize> {
        Ok(lock(&self.backend).screens()?.len())
    }

    /// Directional destinations in the same geometric order as the welcome
    /// stage. Resolve them with the engine's geometry rather than guessing in JS.
    pub fn display_neighbors(
        &self,
    ) -> tile_platform::Result<Vec<std::collections::BTreeMap<WindowAction, usize>>> {
        let screens = lock(&self.backend).screens()?;
        let ordered = Screen::geometrically_ordered(&screens);
        Ok(ordered
            .iter()
            .map(|screen| {
                WindowAction::ALL
                    .iter()
                    .filter_map(|action| {
                        let direction = action.display_direction()?;
                        let destination = Screen::in_direction(&screens, screen, direction)?;
                        let index = ordered.iter().position(|s| s.id == destination.id)?;
                        Some((*action, index))
                    })
                    .collect()
            })
            .collect())
    }

    /// Whether anything Tile could move is focused right now.
    ///
    /// Tile skips its own windows, so this stays true while the welcome window
    /// itself is in front — it reports the window that would actually move.
    pub fn has_movable_window(&self) -> tile_platform::Result<bool> {
        Ok(lock(&self.backend).focused_window()?.is_some())
    }

    /// Where the window a shortcut would move is sitting, as an index into
    /// [`Screen::geometrically_ordered`].
    ///
    /// The welcome stage draws one miniature per display, left to right. It has
    /// to start its pane on the display the real window is actually on, or the
    /// first shortcut moves a window on one screen while the mirror of it moves
    /// on another. Geometric order rather than the backend's enumeration for
    /// the same reason display throws use it: the OS lists displays in an order
    /// that says nothing about where they sit, and the main display is often
    /// not the leftmost one.
    ///
    /// Falls back to the primary display when nothing movable is focused, which
    /// is where a window would most likely open.
    pub fn current_screen_index(&self) -> tile_platform::Result<usize> {
        // One lock for both reads: a display unplugged between them would
        // otherwise yield an index into a screen list that no longer exists.
        let backend = lock(&self.backend);
        let screens = backend.screens()?;
        let focused = backend.focused_window()?;

        if let Some(window) = &focused {
            if let Some(index) = screen_index(&screens, window.frame) {
                return Ok(index);
            }
        }

        let fallback = screens
            .iter()
            .find(|screen| screen.is_primary)
            .or_else(|| screens.first());

        Ok(fallback
            .and_then(|screen| {
                Screen::geometrically_ordered(&screens)
                    .iter()
                    .position(|ordered| ordered.id == screen.id)
            })
            .unwrap_or(0))
    }

    /// Runs the full pipeline for `action`: read the focused window and
    /// screens, ask the engine for a [`Plan`], apply it, and commit history
    /// using the frame the backend actually produced.
    ///
    /// Callers with no source of further actions (the settings
    /// window) use this; the hotkey worker uses
    /// [`AppState::perform_action_preemptible`] so a second press can steer an
    /// animation that is still in flight.
    pub fn perform_action(&self, action: WindowAction) -> tile_platform::Result<ActionOutcome> {
        self.perform_action_preemptible(action, &mut || None, &mut |_| {})
    }

    /// As [`AppState::perform_action`], but able to pick up further actions
    /// that are already queued or arrive while a window is still animating.
    ///
    /// `next` is polled without blocking — the hotkey worker passes a
    /// non-blocking receive on its channel. Queued hotkey presses for the same
    /// window are resolved through the composer and coalesced so redundant
    /// intermediate OS moves are skipped without losing composition transitions
    /// or pre-Tile restore history.
    ///
    /// `observe` is told about each action the moment its fate is decided,
    /// which is *before* the window has begun travelling. Two things make
    /// that the right moment rather than an optimistic one. The verdict is
    /// already final — planning is what decides it, and by then the window
    /// has been found and successfully opened for animation, so a report of
    /// `Moved` has survived three real round-trips with the OS rather than
    /// being assumed. And a burst of presses produces one return value but
    /// several decisions: everything after the first is absorbed by `next` to
    /// retarget the flight, so a caller watching only the return value would
    /// never hear about them at all.
    pub fn perform_action_preemptible(
        &self,
        request: impl Into<ActionRequest>,
        next: &mut dyn FnMut() -> Option<ActionRequest>,
        observe: &mut dyn FnMut(ActionReport),
    ) -> tile_platform::Result<ActionOutcome> {
        let request = request.into();
        let mut trace = TraceCollector::default();
        let result = {
            let backend = lock(&self.backend);
            let mut engine = lock(&self.engine);

            let animation = engine.config.animation;
            if !animation.enabled {
                apply_coalesced_traced(
                    backend.as_ref(),
                    &mut engine,
                    request,
                    next,
                    observe,
                    &mut trace,
                )
            } else {
                animated_pipeline_traced(
                    backend.as_ref(),
                    &mut engine,
                    request,
                    animation,
                    &mut SleepPacer::new(),
                    next,
                    observe,
                    &mut trace,
                )
            }
        };
        self.push_action_traces(trace.entries);
        result
    }

    /// Applies the currently bound hotkeys and records their last confirmed
    /// routes plus any apply error.
    pub fn apply_hotkeys(&self) -> HotkeyStatus {
        let config = lock(&self.engine).config.clone();
        let bindings: Vec<_> = config
            .active_bindings()
            .into_iter()
            .map(|(hotkey, action)| HotkeyBinding {
                hotkey,
                action,
                repeat: false,
            })
            .collect();
        let compose_modifiers = config.compose_modifiers();
        let result = lock(&self.hotkeys).apply(&bindings, compose_modifiers);
        let snapshot = {
            let mut status = lock(&self.hotkey_status);
            match result {
                Ok(report) => {
                    if let Some(warning) = &report.warning {
                        log::warn!("hotkeys applied with a cleanup warning: {warning}");
                    }
                    status.apply_error = None;
                    // Recovery may already have published something newer
                    // between the backend replying and this line.
                    if status
                        .report
                        .as_ref()
                        .map_or(true, |current| report.revision >= current.revision)
                    {
                        status.report = Some(report);
                    }
                }
                Err(err) => {
                    log::error!("failed to apply hotkeys: {err}");
                    if matches!(err, PlatformError::HotkeyStateUnknown(_)) {
                        status.report = None;
                    }
                    status.apply_error = Some(err.to_string());
                }
            }
            status.clone()
        };
        self.notify_hotkey_status();
        snapshot
    }

    /// Adopts a report the hotkey backend published on its own, after a
    /// recovery or a change in the keyboard hook's health. Returns whether it
    /// was newer than what is held; an older one lost a race with an apply.
    pub fn record_published_hotkeys(&self, report: HotkeyApplyReport) -> bool {
        let mut status = lock(&self.hotkey_status);
        let newer = status
            .report
            .as_ref()
            .map_or(true, |current| report.revision > current.revision);
        if newer {
            status.report = Some(report);
        }
        newer
    }

    /// Installs the callback told after every apply. It must not block.
    pub fn set_hotkey_status_notifier(&self, notifier: Box<dyn Fn() + Send>) {
        *lock(&self.hotkey_status_notifier) = Some(notifier);
    }

    fn notify_hotkey_status(&self) {
        if let Some(notifier) = lock(&self.hotkey_status_notifier).as_ref() {
            notifier();
        }
    }

    /// Writes `config` to the config directory. Without one, settings live in
    /// memory only — already logged at startup — and that is not an error.
    ///
    /// When an untouched newer-schema config is still on disk, backs it up to
    /// `config.v<N>-backup-<timestamp>.json` before replacing it, and only
    /// clears backup protection once both backup and save succeed.
    fn persist(&self, config: &Config) -> std::io::Result<()> {
        let Some(dir) = self.config_dir.as_deref() else {
            log::warn!("no config directory resolved; not persisting settings");
            return Ok(());
        };
        // Deliberate, and already explained by the config-recovery notice.
        if self.saves_blocked {
            log::warn!("not saving settings: the unreadable config could not be backed up first");
            return Ok(());
        }
        let mut pending_backup = lock(&self.pending_newer_backup);
        if let Some(schema_version) = *pending_backup {
            let backup = config_store::save_replacing_newer_version(dir, schema_version, config)?;
            *pending_backup = None;
            let mut recovery = lock(&self.config_recovery);
            match backup {
                Some(path) => {
                    if let Some(notice) = recovery.as_mut() {
                        notice.backup_path = Some(path.clone());
                    }
                    if let Some(diag) = lock(&self.diagnostic_config_recovery).as_mut() {
                        diag.backup_path = Some(path);
                    }
                }
                None => {
                    // The newer-schema file disappeared before this save, so
                    // there is neither an untouched file nor a backup to show.
                    if recovery
                        .as_ref()
                        .is_some_and(|r| r.kind == config_store::RecoveryKind::NewerVersion)
                    {
                        *recovery = None;
                    }
                }
            }
            return Ok(());
        }
        drop(pending_backup);
        config_store::save_to_dir(dir, config)
    }

    /// Changes the config in a transaction of its own; see
    /// [`SettingsTransaction::update_config`].
    #[cfg(test)]
    pub fn update_config(&self, mutate: impl FnOnce(&mut Config)) -> Result<Config, SettingsError> {
        self.settings_transaction().update_config(mutate)
    }

    #[cfg(test)]
    pub fn set_group_modifiers(
        &self,
        group: ShortcutGroup,
        modifiers: Modifiers,
    ) -> Result<Config, SettingsError> {
        self.settings_transaction()
            .set_group_modifiers(group, modifiers)
    }

    #[cfg(test)]
    pub fn reset_to_defaults(&self, launch_on_login: bool) -> Result<Config, SettingsError> {
        self.settings_transaction()
            .reset_to_defaults(launch_on_login)
    }

    #[cfg(test)]
    pub fn reset_undo_launch_on_login(&self) -> Option<bool> {
        self.settings_transaction().reset_undo_launch_on_login()
    }

    #[cfg(test)]
    pub fn undo_reset_to_defaults(
        &self,
        keep_login: Option<bool>,
    ) -> Result<Option<Config>, SettingsError> {
        self.settings_transaction()
            .undo_reset_to_defaults(keep_login)
    }

    /// The one path every settings write takes: mutate the config and the
    /// reset snapshot together under the engine lock, then normalize, persist,
    /// and (unless `reapply_hotkeys` is false) re-apply hotkeys. A failed save
    /// rolls both back, as does a `mutate` that refuses the change. Only a
    /// [`SettingsTransaction`] calls this.
    fn commit_config(
        &self,
        reapply_hotkeys: bool,
        mutate: impl FnOnce(&mut Config, &mut Option<Config>) -> Result<(), SettingsError>,
    ) -> Result<Config, SettingsError> {
        {
            let mut engine = lock(&self.engine);
            let mut undo = lock(&self.reset_undo);
            let previous = engine.config.clone();
            let previous_undo = undo.clone();
            if let Err(err) = mutate(&mut engine.config, &mut undo) {
                engine.config = previous;
                *undo = previous_undo;
                return Err(err);
            }
            engine.config.normalize();
            if let Err(err) = self.persist(&engine.config) {
                engine.config = previous;
                *undo = previous_undo;
                return Err(SettingsError::not_saved(err));
            }
            engine.reset_composition();
            self.revision.fetch_add(1, Ordering::Relaxed);
        }
        if reapply_hotkeys {
            self.apply_hotkeys();
        }
        Ok(self.config())
    }

    /// Decides whether a `PermissionDenied` dialog should be shown now, given
    /// the rate limit. Returns `true` at most once per cooldown window.
    pub fn should_show_permission_dialog(&self) -> bool {
        lock(&self.permission_dialog_limiter).allow()
    }

    /// As [`AppState::should_show_permission_dialog`], for the notice a failed
    /// tray-menu action raises.
    pub fn should_show_menu_notice(&self) -> bool {
        lock(&self.menu_notice_limiter).allow()
    }

    /// Releases OS hotkeys. Called on shutdown.
    pub fn shutdown_hotkeys(&self) {
        lock(&self.hotkeys).shutdown();
    }
}

impl SettingsTransaction<'_> {
    /// The config as this transaction sees it.
    pub fn config(&self) -> Config {
        self.state.config()
    }

    /// How many settings writes have been committed so far. Compare before
    /// and after to learn whether this transaction changed anything.
    pub fn revision(&self) -> u64 {
        self.state.revision.load(Ordering::Relaxed)
    }

    /// Mutates the config, persists it, then re-applies hotkeys. Returns the
    /// updated config so callers (commands) can hand truth back to the UI.
    ///
    /// A change that cannot be saved is rolled back before anything else sees
    /// it, so the running app never disagrees with what is on disk and the UI
    /// can simply re-read the config to show the truth.
    ///
    /// Any change ends the chance to undo a restore-defaults: undoing after it
    /// would silently throw that change away.
    pub fn update_config(&self, mutate: impl FnOnce(&mut Config)) -> Result<Config, SettingsError> {
        self.state.commit_config(true, |config, undo| {
            *undo = None;
            mutate(config);
            Ok(())
        })
    }

    /// Updates the modifier combination shared by `group`. Fails if `modifiers`
    /// is empty or collides with bound keys in the other group.
    pub fn set_group_modifiers(
        &self,
        group: ShortcutGroup,
        modifiers: Modifiers,
    ) -> Result<Config, SettingsError> {
        self.state.commit_config(true, |config, undo| {
            config
                .set_group_modifiers(group, modifiers)
                .map_err(SettingsError::invalid_shortcut)?;
            *undo = None;
            Ok(())
        })
    }

    /// Claims the pending orientation, returning whether the caller won it.
    /// Only the first caller gets `true`.
    ///
    /// Winning the claim persists `orientation_shown` immediately rather than
    /// waiting for the user to dismiss the panel. Nothing else writes the
    /// config at startup, so deferring would mean a user who quits without
    /// touching a setting is shown the orientation again on the next launch.
    ///
    /// It commits like any other write, so it cannot interleave with one, but
    /// recording that a welcome panel appeared is not a settings change: it
    /// keeps the restore-defaults undo and does not re-register the OS
    /// hotkeys or disturb the recorded hotkey failures. A failed save is
    /// logged and rolled back like any other; the claim itself still stands,
    /// so the orientation is not shown twice in one session.
    pub fn take_orientation(&self) -> bool {
        let won = self
            .state
            .orientation_pending
            .swap(false, Ordering::Relaxed);
        if won {
            if let Err(err) = self.state.commit_config(false, |config, _| {
                config.orientation_shown = true;
                Ok(())
            }) {
                log::error!("could not record the first-run orientation: {err}");
            }
        }
        won
    }

    /// Changes the OS login item first and only then records the preference,
    /// so the checkbox never claims a login item the OS refused to create. A
    /// failed save puts the login item back.
    pub fn set_launch_on_login(
        &self,
        enabled: bool,
        login_item: &mut LoginItem<'_>,
    ) -> Result<Config, SettingsError> {
        let previous = self.config().launch_on_login;
        login_item(enabled)?;
        self.update_config(|config| config.launch_on_login = enabled)
            .map_err(|err| revert_login_item(login_item, previous, err))
    }

    /// Restores every default, login item included. If the login item cannot
    /// be changed, everything else is still restored and launch-at-login keeps
    /// its current value, so the preference keeps matching the OS; the error
    /// says so.
    pub fn restore_defaults(
        &self,
        login_item: &mut LoginItem<'_>,
    ) -> Result<Config, SettingsError> {
        let previous_login = self.config().launch_on_login;
        let default_login = Config::default().launch_on_login;
        let login = login_item(default_login);
        let launch_on_login = if login.is_ok() {
            default_login
        } else {
            previous_login
        };
        let config = self.reset_to_defaults(launch_on_login).map_err(|err| {
            if login.is_ok() {
                revert_login_item(login_item, previous_login, err)
            } else {
                err
            }
        })?;
        login.map(|()| config)
    }

    /// Puts back the settings the last restore replaced, login item included,
    /// or returns `None` once any other change has been made since, from any
    /// window. The login item is handled as in [`Self::restore_defaults`].
    pub fn undo_restore_defaults(
        &self,
        login_item: &mut LoginItem<'_>,
    ) -> Result<Option<Config>, SettingsError> {
        let Some(target_login) = self.reset_undo_launch_on_login() else {
            return Ok(None);
        };
        let previous_login = self.config().launch_on_login;
        let login = login_item(target_login);
        let kept_login = login.is_err().then_some(previous_login);
        let restored = self.undo_reset_to_defaults(kept_login).map_err(|err| {
            if login.is_ok() {
                revert_login_item(login_item, previous_login, err)
            } else {
                err
            }
        })?;
        let Some(restored) = restored else {
            // Unreachable while the transaction is held, since nothing else
            // can take the snapshot; if it ever happens, the login item
            // follows the config that stands.
            if login.is_ok() {
                login_item(self.config().launch_on_login)?;
            }
            return Ok(None);
        };
        login.map(|()| Some(restored))
    }

    /// Puts every setting back to its default, keeping what it replaced so
    /// [`Self::undo_reset_to_defaults`] can bring it back. Resetting again
    /// before anything else changed keeps the first snapshot: the settings
    /// worth getting back are the ones from before the first reset, not the
    /// defaults.
    ///
    /// `launch_on_login` is passed in because the login item is the caller's
    /// to change: it stays as it was when the OS refused. Whether the
    /// orientation was shown is a fact about this installation rather than a
    /// setting, so a reset never rewinds it.
    fn reset_to_defaults(&self, launch_on_login: bool) -> Result<Config, SettingsError> {
        self.state.commit_config(true, |config, undo| {
            let previous = std::mem::take(config);
            config.launch_on_login = launch_on_login;
            config.orientation_shown = previous.orientation_shown;
            undo.get_or_insert(previous);
            Ok(())
        })
    }

    /// What launch at login would become if the last reset were undone, or
    /// `None` when there is nothing to undo. Lets the caller move the login
    /// item before the undo is committed, as every other change does.
    fn reset_undo_launch_on_login(&self) -> Option<bool> {
        lock(&self.state.reset_undo)
            .as_ref()
            .map(|config| config.launch_on_login)
    }

    /// Restores the config a restore-defaults replaced, if no other change
    /// has been made since — from this window or any other. Returns `None`
    /// when there is nothing left to undo. `keep_login` overrides the restored
    /// launch-at-login value when the OS refused to change the login item.
    fn undo_reset_to_defaults(
        &self,
        keep_login: Option<bool>,
    ) -> Result<Option<Config>, SettingsError> {
        if lock(&self.state.reset_undo).is_none() {
            return Ok(None);
        }
        let mut restored = false;
        let config = self.state.commit_config(true, |config, undo| {
            if let Some(mut previous) = undo.take() {
                previous.orientation_shown |= config.orientation_shown;
                if let Some(launch_on_login) = keep_login {
                    previous.launch_on_login = launch_on_login;
                }
                *config = previous;
                restored = true;
            }
            Ok(())
        })?;
        Ok(restored.then_some(config))
    }
}

/// Puts the login item back after the preference that asked for the change
/// could not be saved, and returns the error to report. The save failure
/// stands only if the revert worked; otherwise the OS and the preference now
/// disagree, and the user has to hear that instead.
fn revert_login_item(
    login_item: &mut LoginItem<'_>,
    enabled: bool,
    save_error: SettingsError,
) -> SettingsError {
    match login_item(enabled) {
        Ok(()) => save_error,
        Err(revert_error) => SettingsError::out_of_sync(format!(
            "{save_error}; putting the login item back also failed: {revert_error}"
        )),
    }
}

/// Classifies an error from the pipeline for the caller's reaction.
pub fn is_permission_denied(err: &PlatformError) -> bool {
    matches!(err, PlatformError::PermissionDenied(_))
}

/// The unanimated pipeline: plan, apply in one jump, commit.
/// What one run of the action pipeline actually did.
///
/// Callers that only care about errors can ignore this, but the welcome
/// window's walkthrough cannot: it ticks a step off when Tile really moves
/// something, and tells the user to open a window when there was nothing to
/// move. Both of those are `Ok` today, so they have to be distinguishable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionOutcome {
    /// A window was moved.
    Moved,
    /// Nothing movable was focused, so there was nothing to act on.
    NoWindow,
    /// There was a window, but the action would not change anything.
    NoOp,
}

/// One decided action, reported the moment its verdict is final.
///
/// Carries the display as well as the verdict because the only listener — the
/// welcome walkthrough — cannot ask for it afterwards: the pipeline holds the
/// backend lock while reporting, so a listener that called back in to find out
/// where the window went would deadlock against the very action it was told
/// about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionReport {
    pub target: ActionTarget,
    /// True when single-hold composition produced this step (a width-preserving
    /// side-rail move or a vertical-center `CenterHalf` step).
    pub composed: bool,
    pub outcome: ActionOutcome,
    /// The display the window is on, or heading for, counted left to right.
    /// `None` when there was no window to act on.
    pub screen: Option<usize>,
}

/// Which display `frame` belongs to, as an index into
/// [`Screen::geometrically_ordered`] — the left-to-right order the welcome
/// stage draws its miniatures in.
fn screen_index(screens: &[Screen], frame: Rect) -> Option<usize> {
    let screen = Screen::best_match(screens, &frame)?;
    Screen::geometrically_ordered(screens)
        .iter()
        .position(|ordered| ordered.id == screen.id)
}

pub use tile_core::ActionRequest;

fn recenter_area(recenter: bool, screens: &[Screen], target: Rect) -> Option<Rect> {
    recenter
        .then(|| Screen::best_match(screens, &target).map(|screen| screen.work_area))
        .flatten()
}

fn recenter_if_needed(
    backend: &dyn WindowBackend,
    session: Option<&mut (dyn AnimationSession + '_)>,
    id: WindowId,
    recenter_in: Option<Rect>,
    actual: Rect,
) -> Rect {
    let Some(recentered) = recenter_in.and_then(|area| actual.recentered_horizontally(area)) else {
        return actual;
    };
    let result = match session {
        Some(open) => open.finish(recentered),
        None => backend.set_window_frame(id, recentered),
    };
    match result {
        Ok(centered) => centered,
        Err(err) => {
            log::debug!("could not re-center window {id}: {err}");
            actual
        }
    }
}

fn apply_final(
    backend: &dyn WindowBackend,
    mut session: Option<&mut (dyn AnimationSession + '_)>,
    id: WindowId,
    recenter_in: Option<Rect>,
    target: Rect,
) -> tile_platform::Result<Rect> {
    let actual = match session.as_deref_mut() {
        Some(open) => open.finish(target)?,
        None => backend.set_window_frame(id, target)?,
    };
    Ok(recenter_if_needed(
        backend,
        session,
        id,
        recenter_in,
        actual,
    ))
}

fn outcome_for_error(err: &PlatformError) -> ActionTraceOutcome {
    match err {
        PlatformError::PermissionDenied(_) => ActionTraceOutcome::PermissionDenied,
        PlatformError::NoFocusedWindow => ActionTraceOutcome::NoWindow,
        PlatformError::Os { .. } => ActionTraceOutcome::Failed("os"),
        PlatformError::Unsupported(_) => ActionTraceOutcome::Failed("unsupported"),
        PlatformError::HotkeyRegistration { .. } | PlatformError::HotkeyStateUnknown(_) => {
            ActionTraceOutcome::Failed("hotkey")
        }
    }
}

#[derive(Clone, Copy)]
struct StagedObservation {
    report: ActionReport,
    noop_reason: Option<NoOpReason>,
}

#[derive(Default)]
struct TraceCollector {
    entries: Vec<ActionTraceEntry>,
}

impl TraceCollector {
    fn push(&mut self, target: ActionTarget, composed: bool, outcome: ActionTraceOutcome) {
        self.entries.push(ActionTraceEntry {
            timestamp: SystemTime::now(),
            target,
            composed,
            outcome,
        });
    }

    fn record_staged(
        &mut self,
        observations: &[StagedObservation],
        final_screen: Option<usize>,
        clamped: Option<ClampInfo>,
    ) {
        let last_moved = observations
            .iter()
            .rposition(|obs| obs.report.outcome == ActionOutcome::Moved);
        for (idx, obs) in observations.iter().enumerate() {
            let outcome = match obs.report.outcome {
                ActionOutcome::Moved => {
                    if Some(idx) == last_moved {
                        ActionTraceOutcome::Moved {
                            screen: final_screen.or(obs.report.screen),
                            clamped,
                        }
                    } else {
                        ActionTraceOutcome::Moved {
                            screen: obs.report.screen,
                            clamped: None,
                        }
                    }
                }
                ActionOutcome::NoOp => ActionTraceOutcome::NoOp(
                    obs.noop_reason.unwrap_or(NoOpReason::AlreadyInPosition),
                ),
                ActionOutcome::NoWindow => ActionTraceOutcome::NoWindow,
            };
            self.push(obs.report.target, obs.report.composed, outcome);
        }
    }

    fn record_failed(&mut self, observations: &[StagedObservation], err: &PlatformError) {
        let outcome = outcome_for_error(err);
        for obs in observations {
            // A missing display (`NoScreen`) was decided independently of the
            // staged move and must not be misattributed to the move's error.
            let entry_outcome = match (obs.report.outcome, obs.noop_reason) {
                (ActionOutcome::NoOp, Some(NoOpReason::NoScreen)) => {
                    ActionTraceOutcome::NoOp(NoOpReason::NoScreen)
                }
                _ => outcome,
            };
            self.push(obs.report.target, obs.report.composed, entry_outcome);
        }
    }
}

struct StagedMove {
    id: WindowId,
    target_action: ActionTarget,
    /// Real OS frame of `id` before this coalesced burst ran.
    physical_before: Rect,
    target: Rect,
    recenter_in: Option<Rect>,
    screens: Vec<Screen>,
    rollback: WindowRollback,
    observations: Vec<StagedObservation>,
}

enum BurstEnd {
    /// Queue drained cleanly with a final move ready to apply or animate.
    Move(Box<StagedMove>),
    /// Queue drained with no pending move remaining.
    Settled,
    /// Focus disappeared (`Ok(None)`). Any earlier staged move has already been
    /// flushed and `NoWindow` has already been observed.
    NoWindow,
}

fn emit_observations(
    mut observations: Vec<StagedObservation>,
    screens: &[Screen],
    target: Rect,
    actual: Rect,
    observe: &mut dyn FnMut(ActionReport),
    trace: &mut TraceCollector,
) {
    let final_screen = screen_index(screens, actual);
    if let Some(last_moved) = observations
        .iter_mut()
        .rev()
        .find(|obs| obs.report.outcome == ActionOutcome::Moved)
    {
        last_moved.report.screen = final_screen;
    }
    trace.record_staged(
        &observations,
        final_screen,
        ClampInfo::detect(target, actual),
    );
    for obs in observations {
        observe(obs.report);
    }
}

fn flush_staged_move(
    backend: &dyn WindowBackend,
    engine: &mut Engine,
    staged: StagedMove,
    observe: &mut dyn FnMut(ActionReport),
    trace: &mut TraceCollector,
) -> tile_platform::Result<()> {
    let already_there =
        staged.recenter_in.is_none() && staged.physical_before.approx_eq(&staged.target, 1.0);
    let actual = if already_there {
        staged.physical_before
    } else {
        match apply_final(backend, None, staged.id, staged.recenter_in, staged.target) {
            Ok(actual) => actual,
            Err(err) => {
                engine.restore_window(staged.rollback);
                trace.record_failed(&staged.observations, &err);
                return Err(err);
            }
        }
    };
    let logical = WindowSnapshot {
        id: staged.id,
        frame: staged.target,
    };
    engine.commit(staged.target_action, &logical, staged.target, actual);
    log::debug!("performed {} on window {}", staged.target_action, staged.id);
    emit_observations(
        staged.observations,
        &staged.screens,
        staged.target,
        actual,
        observe,
        trace,
    );
    Ok(())
}

/// Shared burst-draining loop for both instant and animated pipelines:
/// resolves queued same-window presses through the composer and engine in
/// order, staging a single move with rollback protection on every error path.
#[allow(clippy::too_many_arguments)]
fn drain_burst<F>(
    backend: &dyn WindowBackend,
    engine: &mut Engine,
    first: ActionRequest,
    mut in_flight: Option<(WindowId, Rect)>,
    next: &mut dyn FnMut() -> Option<ActionRequest>,
    observe: &mut dyn FnMut(ActionReport),
    trace: &mut TraceCollector,
    outcome: &mut ActionOutcome,
    mut flush_superseded: F,
) -> tile_platform::Result<BurstEnd>
where
    F: FnMut(
        &mut Engine,
        StagedMove,
        &mut dyn FnMut(ActionReport),
        &mut TraceCollector,
    ) -> tile_platform::Result<()>,
{
    let mut pending = Some(first);
    let mut staged: Option<StagedMove> = None;

    while let Some(request) = pending.take() {
        let raw_composed = request.composed || request.vertical_center.is_some();
        let focused = match backend.focused_window() {
            Ok(focused) => focused,
            Err(err) => {
                if let Some(s) = staged.take() {
                    engine.restore_window(s.rollback);
                    trace.record_failed(&s.observations, &err);
                }
                trace.push(request.target, raw_composed, outcome_for_error(&err));
                return Err(err);
            }
        };
        let Some(mut window) = focused else {
            if let Some(s) = staged.take() {
                flush_superseded(engine, s, observe, trace)?;
                in_flight = None;
            }
            let resolved = engine.resolve_preview(request);
            let composed = resolved.composed || resolved.vertical_center.is_some();
            log::debug!("ignoring {}: no movable focused window", resolved.target);
            if in_flight.is_none() && *outcome != ActionOutcome::Moved {
                *outcome = ActionOutcome::NoWindow;
            }
            trace.push(resolved.target, composed, ActionTraceOutcome::NoWindow);
            observe(ActionReport {
                target: resolved.target,
                composed,
                outcome: ActionOutcome::NoWindow,
                screen: None,
            });
            return Ok(BurstEnd::NoWindow);
        };
        let screens = match backend.screens() {
            Ok(screens) => screens,
            Err(err) => {
                if let Some(s) = staged.take() {
                    engine.restore_window(s.rollback);
                    trace.record_failed(&s.observations, &err);
                }
                trace.push(request.target, raw_composed, outcome_for_error(&err));
                return Err(err);
            }
        };

        if staged.as_ref().is_some_and(|s| s.id != window.id) {
            let s = staged.take().expect("checked above");
            flush_superseded(engine, s, observe, trace)?;
            in_flight = None;
        }

        if let Some(s) = &staged {
            window.frame = s.target;
        } else if let Some((flight_id, flight_target)) = in_flight {
            if flight_id == window.id {
                window.frame = flight_target;
            }
        }

        let resolved = engine.resolve_request(request, &window, &screens);
        let target_action = resolved.target;
        let composed = resolved.composed || resolved.vertical_center.is_some();

        match engine.plan_request(resolved, &window, &screens) {
            Plan::Move {
                id,
                target,
                recenter,
            } => {
                *outcome = ActionOutcome::Moved;
                let recenter_in = recenter_area(recenter, &screens, target);
                let obs = StagedObservation {
                    report: ActionReport {
                        target: target_action,
                        composed,
                        outcome: ActionOutcome::Moved,
                        screen: screen_index(&screens, target),
                    },
                    noop_reason: None,
                };
                match staged.take() {
                    Some(mut s) => {
                        engine.commit(target_action, &window, target, target);
                        s.observations.push(obs);
                        staged = Some(StagedMove {
                            target_action,
                            target,
                            recenter_in,
                            screens,
                            ..s
                        });
                    }
                    None => {
                        let rollback = engine.snapshot_window(id);
                        engine.commit(target_action, &window, target, target);
                        staged = Some(StagedMove {
                            id,
                            target_action,
                            physical_before: window.frame,
                            target,
                            recenter_in,
                            screens,
                            rollback,
                            observations: vec![obs],
                        });
                    }
                }
            }
            Plan::NoOp(reason) => {
                log::debug!("no-op for {target_action}: {reason:?}");
                let report = ActionReport {
                    target: target_action,
                    composed,
                    outcome: ActionOutcome::NoOp,
                    screen: screen_index(&screens, window.frame),
                };
                if let Some(s) = staged.as_mut() {
                    s.observations.push(StagedObservation {
                        report,
                        noop_reason: Some(reason),
                    });
                } else {
                    trace.push(target_action, composed, ActionTraceOutcome::NoOp(reason));
                    observe(report);
                }
            }
        }

        if !request.from_menu {
            pending = next();
        }
    }

    Ok(match staged {
        Some(staged) => BurstEnd::Move(Box::new(staged)),
        None => BurstEnd::Settled,
    })
}

/// The unanimated pipeline: resolves queued same-window presses through the
/// composer and engine in order, then executes only the final resulting move
/// while preserving restore history and cycle progression.
fn apply_coalesced_traced(
    backend: &dyn WindowBackend,
    engine: &mut Engine,
    request: impl Into<ActionRequest>,
    next: &mut dyn FnMut() -> Option<ActionRequest>,
    observe: &mut dyn FnMut(ActionReport),
    trace: &mut TraceCollector,
) -> tile_platform::Result<ActionOutcome> {
    let mut outcome = ActionOutcome::NoOp;
    if let BurstEnd::Move(staged) = drain_burst(
        backend,
        engine,
        request.into(),
        None,
        next,
        observe,
        trace,
        &mut outcome,
        |engine, s, observe, trace| flush_staged_move(backend, engine, s, observe, trace),
    )? {
        flush_staged_move(backend, engine, *staged, observe, trace)?;
    }
    Ok(outcome)
}

#[cfg(test)]
fn apply_coalesced(
    backend: &dyn WindowBackend,
    engine: &mut Engine,
    request: impl Into<ActionRequest>,
    next: &mut dyn FnMut() -> Option<ActionRequest>,
    observe: &mut dyn FnMut(ActionReport),
) -> tile_platform::Result<ActionOutcome> {
    let mut trace = TraceCollector::default();
    apply_coalesced_traced(backend, engine, request.into(), next, observe, &mut trace)
}

#[cfg(test)]
fn apply_once(
    backend: &dyn WindowBackend,
    engine: &mut Engine,
    request: impl Into<ActionRequest>,
    observe: &mut dyn FnMut(ActionReport),
) -> tile_platform::Result<ActionOutcome> {
    apply_coalesced(backend, engine, request, &mut || None, observe)
}

/// A window currently travelling towards a target.
struct Flight {
    id: WindowId,
    /// The action or composed corner that put it in motion.
    target: ActionTarget,
    /// Destination display's work area when this flight should re-center a
    /// clamped centered column on landing.
    recenter_in: Option<Rect>,
    /// Displays visible when this flight was planned, used to attribute its
    /// landed frame to a display index for diagnostics.
    screens: Vec<Screen>,
    /// Observations deferred until this flight lands or is retargeted so
    /// clamping is known before recording the trace entry.
    pending_traces: Vec<StagedObservation>,
    animator: Animator,
    /// Pacing derived from the destination display's refresh rate.
    params: AnimationParams,
    /// The backend's fast path for intermediate frames, opened up front and
    /// kept across retargets of the same window.
    session: Option<Box<dyn AnimationSession>>,
}

impl Flight {
    #[allow(clippy::too_many_arguments)]
    fn begin(
        backend: &dyn WindowBackend,
        id: WindowId,
        target_action: ActionTarget,
        start_fallback: Rect,
        recenter_in: Option<Rect>,
        screens: Vec<Screen>,
        target: Rect,
        params: AnimationParams,
    ) -> tile_platform::Result<Self> {
        let session = backend.begin_animation(id)?;

        let start = match session.as_ref() {
            Some(open) => open.current_frame()?,
            None => start_fallback,
        };

        Ok(Self {
            id,
            target: target_action,
            screens,
            pending_traces: Vec::new(),
            animator: Animator::new(start, target, params),
            params,
            recenter_in,
            session,
        })
    }

    fn commit_final(&self, engine: &mut Engine, actual: Rect) {
        let target = self.animator.target();
        let logical = WindowSnapshot {
            id: self.id,
            frame: target,
        };
        engine.commit(self.target, &logical, target, actual);
    }
}

fn params_for_target(
    animation: AnimationConfig,
    screens: &[Screen],
    target: Rect,
) -> AnimationParams {
    let refresh_hz = Screen::best_match(screens, &target).and_then(|screen| screen.refresh_rate_hz);
    animation.params(refresh_hz)
}

/// The animated pipeline.
#[allow(clippy::too_many_arguments)]
fn animated_pipeline_traced(
    backend: &dyn WindowBackend,
    engine: &mut Engine,
    request: impl Into<ActionRequest>,
    animation: AnimationConfig,
    pacer: &mut dyn Pacer,
    next: &mut dyn FnMut() -> Option<ActionRequest>,
    observe: &mut dyn FnMut(ActionReport),
    trace: &mut TraceCollector,
) -> tile_platform::Result<ActionOutcome> {
    let mut flight: Option<Flight> = None;
    let mut outcome = ActionOutcome::NoOp;
    let result = run_animated_pipeline(
        backend,
        engine,
        request.into(),
        animation,
        pacer,
        next,
        observe,
        trace,
        &mut flight,
        &mut outcome,
    );

    if result.is_err() {
        if let Some(stranded) = flight.take() {
            if let Err(err) = land(backend, engine, stranded, trace) {
                log::debug!("could not land the in-flight window after a failure: {err}");
            }
        }
    }

    result.map(|()| outcome)
}

#[cfg(test)]
fn animated_pipeline(
    backend: &dyn WindowBackend,
    engine: &mut Engine,
    request: impl Into<ActionRequest>,
    animation: AnimationConfig,
    pacer: &mut dyn Pacer,
    next: &mut dyn FnMut() -> Option<ActionRequest>,
    observe: &mut dyn FnMut(ActionReport),
) -> tile_platform::Result<ActionOutcome> {
    let mut trace = TraceCollector::default();
    animated_pipeline_traced(
        backend,
        engine,
        request.into(),
        animation,
        pacer,
        next,
        observe,
        &mut trace,
    )
}

/// Flushes a superseded staged move synchronously in animated mode: reuses an
/// open session if it belongs to the same window, otherwise lands any earlier
/// window first and applies directly without starting an unused animation.
fn flush_staged_in_animated(
    backend: &dyn WindowBackend,
    engine: &mut Engine,
    flight: &mut Option<Flight>,
    staged: StagedMove,
    observe: &mut dyn FnMut(ActionReport),
    trace: &mut TraceCollector,
) -> tile_platform::Result<()> {
    if let Some(previous) = flight.take() {
        if previous.id == staged.id {
            let mut landing = previous;
            landing.animator.retarget(staged.target);
            landing.target = staged.target_action;
            landing.recenter_in = staged.recenter_in;
            let actual = match apply_final(
                backend,
                landing.session.as_deref_mut(),
                landing.id,
                landing.recenter_in,
                staged.target,
            ) {
                Ok(actual) => actual,
                Err(err) => {
                    engine.restore_window(staged.rollback);
                    trace.record_failed(&landing.pending_traces, &err);
                    trace.record_failed(&staged.observations, &err);
                    return Err(err);
                }
            };
            landing.commit_final(engine, actual);
            trace.record_staged(&landing.pending_traces, None, None);
            emit_observations(
                staged.observations,
                &staged.screens,
                staged.target,
                actual,
                observe,
                trace,
            );
            log::debug!("landed {} on window {}", landing.target, landing.id);
            return Ok(());
        }
        if let Err(err) = land(backend, engine, previous, trace) {
            engine.restore_window(staged.rollback);
            return Err(err);
        }
    }
    flush_staged_move(backend, engine, staged, observe, trace)
}

fn activate_staged(
    backend: &dyn WindowBackend,
    engine: &mut Engine,
    flight: &mut Option<Flight>,
    staged: StagedMove,
    animation: AnimationConfig,
    observe: &mut dyn FnMut(ActionReport),
    trace: &mut TraceCollector,
) -> tile_platform::Result<()> {
    if let Some(previous) = flight.take() {
        if previous.id == staged.id {
            *flight = Some(previous);
        } else if let Err(err) = land(backend, engine, previous, trace) {
            engine.restore_window(staged.rollback);
            return Err(err);
        }
    }

    let params = params_for_target(animation, &staged.screens, staged.target);
    let reports: Vec<ActionReport> = staged.observations.iter().map(|obs| obs.report).collect();
    match flight.as_mut() {
        Some(in_flight) => {
            trace.record_staged(&in_flight.pending_traces, None, None);
            in_flight.animator.retarget(staged.target);
            in_flight.params = params;
            in_flight.target = staged.target_action;
            in_flight.recenter_in = staged.recenter_in;
            in_flight.screens = staged.screens;
            in_flight.pending_traces = staged.observations;
        }
        None => {
            if staged.recenter_in.is_none() && staged.physical_before.approx_eq(&staged.target, 1.0)
            {
                return flush_staged_move(backend, engine, staged, observe, trace);
            }
            let mut started = match Flight::begin(
                backend,
                staged.id,
                staged.target_action,
                staged.physical_before,
                staged.recenter_in,
                staged.screens,
                staged.target,
                params,
            ) {
                Ok(started) => started,
                Err(err) => {
                    engine.restore_window(staged.rollback);
                    trace.record_failed(&staged.observations, &err);
                    return Err(err);
                }
            };
            started.pending_traces = staged.observations;
            *flight = Some(started);
        }
    }

    for report in reports {
        observe(report);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_animated_pipeline(
    backend: &dyn WindowBackend,
    engine: &mut Engine,
    request: ActionRequest,
    animation: AnimationConfig,
    pacer: &mut dyn Pacer,
    next: &mut dyn FnMut() -> Option<ActionRequest>,
    observe: &mut dyn FnMut(ActionReport),
    trace: &mut TraceCollector,
    flight: &mut Option<Flight>,
    outcome: &mut ActionOutcome,
) -> tile_platform::Result<()> {
    let mut pending = Some(request);

    loop {
        if let Some(first) = pending.take() {
            let in_flight_info = flight.as_ref().map(|f| (f.id, f.animator.target()));
            match drain_burst(
                backend,
                engine,
                first,
                in_flight_info,
                next,
                observe,
                trace,
                outcome,
                |engine, s, observe, trace| {
                    flush_staged_in_animated(backend, engine, flight, s, observe, trace)
                },
            )? {
                BurstEnd::Move(staged) => {
                    activate_staged(backend, engine, flight, *staged, animation, observe, trace)?;
                }
                BurstEnd::Settled => {}
                BurstEnd::NoWindow => {
                    if let Some(previous) = flight.take() {
                        land(backend, engine, previous, trace)?;
                    }
                    return Ok(());
                }
            }
        }

        let Some(in_flight) = flight.as_mut() else {
            break;
        };

        match animate::pump(
            backend,
            in_flight.id,
            &mut in_flight.session,
            &mut in_flight.animator,
            in_flight.params,
            pacer,
            next,
        )? {
            Interruption::Settled(actual) => {
                if let Some(mut landed) = flight.take() {
                    let actual = recenter_if_needed(
                        backend,
                        landed.session.as_deref_mut(),
                        landed.id,
                        landed.recenter_in,
                        actual,
                    );
                    let target = landed.animator.target();
                    landed.commit_final(engine, actual);
                    trace.record_staged(
                        &landed.pending_traces,
                        screen_index(&landed.screens, actual),
                        ClampInfo::detect(target, actual),
                    );
                    log::debug!("performed {} on window {}", landed.target, landed.id);
                }
                break;
            }
            Interruption::Preempted(request) => {
                log::debug!("{} arrived mid-flight; retargeting", request.target);
                pending = Some(request);
            }
        }
    }

    Ok(())
}

/// Jumps a superseded animation straight to its target and commits it, so no
/// window is ever left halfway when attention moves elsewhere.
fn land(
    backend: &dyn WindowBackend,
    engine: &mut Engine,
    mut flight: Flight,
    trace: &mut TraceCollector,
) -> tile_platform::Result<()> {
    let target = flight.animator.target();
    let actual = match apply_final(
        backend,
        flight.session.as_deref_mut(),
        flight.id,
        flight.recenter_in,
        target,
    ) {
        Ok(actual) => actual,
        Err(err) => {
            trace.record_failed(&flight.pending_traces, &err);
            return Err(err);
        }
    };

    flight.commit_final(engine, actual);
    trace.record_staged(
        &flight.pending_traces,
        screen_index(&flight.screens, actual),
        ClampInfo::detect(target, actual),
    );
    log::debug!("landed {} on window {}", flight.target, flight.id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;
    use std::time::Duration;

    use tile_core::{AnimationConfig, Corner, Hotkey, KeyCode, Modifiers, Screen, ShortcutGroup};

    use super::*;

    /// A window backend that records every frame it is asked to apply.
    ///
    /// Substitutes for a real window server so the preemption pipeline — the
    /// part of this file with real decisions in it — can be exercised without
    /// one. It deliberately does not implement `begin_animation`, so it takes
    /// the `Ok(None)` fallback and every frame, intermediate or final, lands
    /// in `frames`. Frames are applied verbatim, which is the honest model for
    /// a well-behaved app; `min_size` reproduces one that clamps, so the
    /// "commit the truth, not the request" rule can be checked.
    struct FakeBackend {
        frames: RefCell<Vec<Rect>>,
        window_frames: RefCell<std::collections::HashMap<WindowId, Rect>>,
        min_size: Option<(f64, f64)>,
        /// When set, `begin_animation` hands out a session and reports this
        /// frame afterwards, standing in for the platform restoring a window
        /// out of a maximized or full-screen state.
        restored_frame: Option<Rect>,
        /// When true, `focused_window` reports nothing, as if focus moved to
        /// something Tile cannot manage.
        focus_lost: RefCell<bool>,
        /// Set once `begin_animation` has run, after which `focused_window`
        /// reports `restored_frame`.
        restored: RefCell<bool>,
        /// The id `focused_window` reports. Changing it mid-run stands in for
        /// focus moving to a different window.
        focused_id: RefCell<WindowId>,
        /// When set, `set_intermediate_frame` fails after this many frames, as
        /// Accessibility revocation would.
        fail_after: Option<usize>,
        /// Frames that went through the session rather than `set_window_frame`.
        via_session: Rc<RefCell<Vec<Rect>>>,
        /// Whether the last frame was landed through `AnimationSession::finish`.
        finished_via_session: Rc<RefCell<bool>>,
        /// Reported display refresh rate in Hz.
        refresh_rate_hz: Option<u32>,
        /// Custom screens when a test needs a multi-monitor layout.
        screens: Vec<Screen>,
        /// When set, `set_window_frame` fails once on this 1-based call index.
        fail_set_frame_on_call: RefCell<Option<usize>>,
        set_frame_calls: RefCell<usize>,
        /// When set, `focused_window` fails once on this 1-based call index.
        fail_focused_on_call: RefCell<Option<usize>>,
        focused_calls: RefCell<usize>,
    }

    fn clamp_rect(target: Rect, min_size: Option<(f64, f64)>) -> Rect {
        match min_size {
            Some((w, h)) => Rect::new(
                target.x,
                target.y,
                target.width.max(w),
                target.height.max(h),
            ),
            None => target,
        }
    }

    impl FakeBackend {
        fn new() -> Self {
            Self {
                frames: RefCell::new(Vec::new()),
                window_frames: RefCell::new(std::collections::HashMap::new()),
                min_size: None,
                restored_frame: None,
                focus_lost: RefCell::new(false),
                restored: RefCell::new(false),
                focused_id: RefCell::new(1),
                fail_after: None,
                via_session: Rc::new(RefCell::new(Vec::new())),
                finished_via_session: Rc::new(RefCell::new(false)),
                refresh_rate_hz: Some(90),
                screens: Vec::new(),
                fail_set_frame_on_call: RefCell::new(None),
                set_frame_calls: RefCell::new(0),
                fail_focused_on_call: RefCell::new(None),
                focused_calls: RefCell::new(0),
            }
        }

        /// A backend whose intermediate frames start failing part-way through,
        /// the way revoked Accessibility permission would.
        fn failing_after(frames: usize) -> Self {
            Self {
                restored_frame: Some(Rect::new(100.0, 100.0, 400.0, 300.0)),
                fail_after: Some(frames),
                ..Self::new()
            }
        }

        fn with_min_size(width: f64, height: f64) -> Self {
            Self {
                min_size: Some((width, height)),
                ..Self::new()
            }
        }

        /// A backend whose `begin_animation` restores the window, changing its
        /// frame the way leaving a maximized state does.
        fn with_restore_to(frame: Rect) -> Self {
            Self {
                restored_frame: Some(frame),
                ..Self::new()
            }
        }

        fn last_frame(&self) -> Rect {
            *self.frames.borrow().last().expect("no frame was applied")
        }
    }

    // The pipeline is driven from one thread at a time under the state locks,
    // so interior mutability is enough; `Send` is only needed to satisfy the
    // trait bound.
    // SAFETY: test-only. Every use below is single-threaded, so the `RefCell`s
    // are never shared across threads despite this promise.
    unsafe impl Send for FakeBackend {}

    impl WindowBackend for FakeBackend {
        fn focused_window(&self) -> tile_platform::Result<Option<WindowSnapshot>> {
            let mut calls = self.focused_calls.borrow_mut();
            *calls += 1;
            if *self.fail_focused_on_call.borrow() == Some(*calls) {
                return Err(tile_platform::PlatformError::PermissionDenied(
                    "focused_window denied".into(),
                ));
            }
            if *self.focus_lost.borrow() {
                return Ok(None);
            }
            // Once `begin_animation` has "restored" the window, that is where
            // it now is — which is the whole point of re-reading the frame.
            let id = *self.focused_id.borrow();
            let frame = match self.restored_frame {
                Some(restored) if *self.restored.borrow() => restored,
                _ => self
                    .window_frames
                    .borrow()
                    .get(&id)
                    .copied()
                    .unwrap_or(Rect::new(100.0, 100.0, 400.0, 300.0)),
            };
            Ok(Some(WindowSnapshot { id, frame }))
        }

        fn screens(&self) -> tile_platform::Result<Vec<Screen>> {
            if !self.screens.is_empty() {
                return Ok(self.screens.clone());
            }
            Ok(vec![Screen {
                id: "fake".into(),
                frame: Rect::new(0.0, 0.0, 1920.0, 1080.0),
                work_area: Rect::new(0.0, 0.0, 1920.0, 1080.0),
                scale_factor: 1.0,
                is_primary: true,
                refresh_rate_hz: self.refresh_rate_hz,
            }])
        }

        fn set_window_frame(&self, id: WindowId, target: Rect) -> tile_platform::Result<Rect> {
            let mut calls = self.set_frame_calls.borrow_mut();
            *calls += 1;
            if *self.fail_set_frame_on_call.borrow() == Some(*calls) {
                return Err(tile_platform::PlatformError::os(
                    "set_window_frame",
                    "the focused window changed before the move could be applied",
                ));
            }
            let actual = clamp_rect(target, self.min_size);
            self.frames.borrow_mut().push(actual);
            self.window_frames.borrow_mut().insert(id, actual);
            Ok(actual)
        }

        fn permission_status(&self, _prompt: bool) -> tile_platform::Result<PermissionStatus> {
            Ok(PermissionStatus::NotRequired)
        }

        fn begin_animation(
            &self,
            _id: WindowId,
        ) -> tile_platform::Result<Option<Box<dyn AnimationSession>>> {
            // Only the restore-aware backend offers a session; the others take
            // the `Ok(None)` fallback so every frame lands in `frames` and the
            // older tests keep observing the whole animation.
            if self.restored_frame.is_none() {
                return Ok(None);
            }
            *self.restored.borrow_mut() = true;
            Ok(Some(Box::new(FakeSession {
                frames: Rc::clone(&self.via_session),
                finished: Rc::clone(&self.finished_via_session),
                restored: self
                    .restored_frame
                    .unwrap_or(Rect::new(100.0, 100.0, 400.0, 300.0)),
                min_size: self.min_size,
                fail_after: self.fail_after,
            })))
        }
    }

    /// The fake backend's animation fast path, recording what it is asked to
    /// do so tests can tell an intermediate frame from the final one.
    struct FakeSession {
        frames: Rc<RefCell<Vec<Rect>>>,
        finished: Rc<RefCell<bool>>,
        /// Where opening the session left the window.
        restored: Rect,
        min_size: Option<(f64, f64)>,
        fail_after: Option<usize>,
    }

    impl AnimationSession for FakeSession {
        fn set_intermediate_frame(&mut self, target: Rect) -> tile_platform::Result<()> {
            if let Some(limit) = self.fail_after {
                if self.frames.borrow().len() >= limit {
                    return Err(tile_platform::PlatformError::PermissionDenied(
                        "accessibility permission revoked mid-animation".into(),
                    ));
                }
            }
            self.frames.borrow_mut().push(target);
            Ok(())
        }

        fn finish(&mut self, target: Rect) -> tile_platform::Result<Rect> {
            let actual = clamp_rect(target, self.min_size);
            self.frames.borrow_mut().push(actual);
            *self.finished.borrow_mut() = true;
            Ok(actual)
        }

        fn current_frame(&self) -> tile_platform::Result<Rect> {
            Ok(self
                .frames
                .borrow()
                .last()
                .copied()
                .unwrap_or(self.restored))
        }
    }

    fn engine_with_animation() -> Engine {
        let config = Config {
            animation: AnimationConfig {
                enabled: true,
                duration_ms: 140,
            },
            ..Default::default()
        };
        Engine::new(config)
    }

    fn animation_config() -> AnimationConfig {
        AnimationConfig {
            enabled: true,
            duration_ms: 340,
        }
    }

    fn rates_to_cover() -> Vec<u32> {
        let mut rates: Vec<u32> = animate::ALL_FPS_CAPS
            .iter()
            .map(|cap| cap.map_or(90, |cap| 90u32.min(cap)))
            .collect();
        rates.push(tile_core::config::MIN_ANIMATION_FPS);
        rates.push(120);
        rates.sort_unstable();
        rates.dedup();
        rates
    }

    /// A pacer that never sleeps and always reports the nominal interval.
    ///
    /// This is what makes these tests deterministic. The real [`SleepPacer`]
    /// reports the wall-clock time each frame actually took, so on a loaded
    /// machine a frame can overrun badly, the animator advances further per
    /// step, and the animation settles in a handful of frames instead of
    /// dozens. That is correct behaviour in production — a late frame should
    /// catch up rather than play in slow motion — but it makes frame counts
    /// unassertable, and an earlier version of these tests failed on a busy
    /// macOS CI runner for exactly that reason. It also keeps the suite fast:
    /// with real pacing each of these tests would sleep for a whole animation.
    struct FixedPacer;

    impl Pacer for FixedPacer {
        fn reset(&mut self) {}

        fn wait(&mut self, interval: Duration) -> Duration {
            interval
        }
    }

    /// A preemption source that yields each queued action on a later frame, so
    /// the animation is genuinely interrupted mid-flight rather than before it
    /// starts.
    fn after_frames(
        delay: usize,
        actions: Vec<WindowAction>,
    ) -> impl FnMut() -> Option<ActionRequest> {
        let mut queued: VecDeque<ActionRequest> = actions.into_iter().map(Into::into).collect();
        let mut frame = 0usize;
        move || {
            frame += 1;
            if frame % delay == 0 {
                queued.pop_front()
            } else {
                None
            }
        }
    }

    #[test]
    fn an_animated_move_ends_on_the_planned_frame() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
        )
        .unwrap();

        // Many frames, and the last of them is the exact first cycle width (⅔).
        assert!(backend.frames.borrow().len() > 3);
        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 1280.0, 1080.0));
        // The intermediate frames really were intermediate.
        assert!(backend
            .frames
            .borrow()
            .iter()
            .any(|f| *f != Rect::new(0.0, 0.0, 1280.0, 1080.0)));
    }

    #[test]
    fn a_third_press_mid_flight_keeps_advancing_the_cycle() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut after_frames(2, vec![WindowAction::LeftHalf, WindowAction::LeftHalf]),
            &mut |_| {},
        )
        .unwrap();

        let landed = backend.last_frame();
        assert_ne!(
            landed.width, 1280.0,
            "the cycle fell back to two thirds instead of advancing"
        );
        // Default cycle order is two thirds, a half, a third.
        assert_eq!(landed, Rect::new(0.0, 0.0, 640.0, 1080.0));
    }

    #[test]
    fn a_composed_corner_mid_flight_keeps_width_cycles_and_returns_to_full() {
        // Side (⅔) -> Up (TopLeft ⅔) -> Left (cycles TopLeft to ½) -> Down (returns
        // to full Left keeping ½), all arriving while still animating.
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();

        let mut queued = vec![
            ActionRequest::composed(WindowAction::LeftHalf),
            ActionRequest::from(Corner::TopLeft),
            ActionRequest::composed(Corner::TopLeft),
        ];
        let mut frame = 0usize;
        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || {
                frame += 1;
                matches!(frame, 2 | 4 | 6).then(|| queued.pop()).flatten()
            },
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 960.0, 1080.0));

        // Pressing Left next continues the full-height cycle to ⅓.
        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 640.0, 1080.0));
    }

    #[test]
    fn losing_focus_mid_flight_still_lands_the_window() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();

        let mut frame = 0usize;
        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || {
                frame += 1;
                if frame == 2 {
                    *backend.focus_lost.borrow_mut() = true;
                    Some(WindowAction::Maximize.into())
                } else {
                    None
                }
            },
            &mut |_| {},
        )
        .unwrap();

        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 1280.0, 1080.0));

        *backend.focus_lost.borrow_mut() = false;
        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::Restore,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(backend.last_frame(), Rect::new(100.0, 100.0, 400.0, 300.0));
    }

    #[test]
    fn the_animation_starts_from_the_frame_left_by_the_restore() {
        let restored = Rect::new(300.0, 300.0, 500.0, 400.0);
        let planned_against = Rect::new(100.0, 100.0, 400.0, 300.0);

        for fps in rates_to_cover() {
            let mut backend = FakeBackend::with_restore_to(restored);
            backend.refresh_rate_hz = Some(fps);
            let mut engine = engine_with_animation();
            let anim = animation_config();
            let params = anim.params(Some(fps));

            animated_pipeline(
                &backend,
                &mut engine,
                WindowAction::LeftHalf,
                anim,
                &mut FixedPacer,
                &mut || None,
                &mut |_| {},
            )
            .unwrap();

            let frames = backend.via_session.borrow();
            let first = *frames.first().expect("no frame was applied");

            let interval = animate::effective_interval(params);
            let target = Rect::new(0.0, 0.0, 1280.0, 1080.0);
            let from_restored = Animator::new(restored, target, params).step(interval);
            let from_planned = Animator::new(planned_against, target, params).step(interval);

            assert_eq!(
                first, from_restored,
                "at {fps}fps the animation did not start from the restored frame"
            );
            assert_ne!(
                from_restored, from_planned,
                "at {fps}fps the two origins are indistinguishable"
            );
            assert_eq!(*frames.last().unwrap(), target);
        }
    }

    #[test]
    fn the_final_frame_lands_through_the_session() {
        let backend = FakeBackend::with_restore_to(Rect::new(300.0, 300.0, 500.0, 400.0));
        let mut engine = engine_with_animation();

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
        )
        .unwrap();

        assert!(
            *backend.finished_via_session.borrow(),
            "the final frame did not go through the session"
        );
        assert!(backend.frames.borrow().is_empty());
    }

    #[test]
    fn an_action_on_another_window_lands_the_first_one() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();
        let first_original = backend.focused_window().unwrap().unwrap().frame;

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || {
                if *backend.focused_id.borrow() == 1 && !backend.frames.borrow().is_empty() {
                    *backend.focused_id.borrow_mut() = 2;
                    Some(WindowAction::RightHalf.into())
                } else {
                    None
                }
            },
            &mut |_| {},
        )
        .unwrap();

        assert_eq!(backend.last_frame(), Rect::new(640.0, 0.0, 1280.0, 1080.0));
        assert!(
            backend
                .frames
                .borrow()
                .iter()
                .any(|f| *f == Rect::new(0.0, 0.0, 1280.0, 1080.0)),
            "the first window was never landed on its target"
        );
        assert_eq!(engine.history.peek(1), Some(first_original));
    }

    #[test]
    fn a_failure_mid_flight_does_not_strand_the_window() {
        let backend = FakeBackend::failing_after(3);
        let mut engine = engine_with_animation();
        let original = backend.focused_window().unwrap().unwrap().frame;

        let err = animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
        )
        .expect_err("the failing backend should surface its error");
        assert!(
            is_permission_denied(&err),
            "the original error must propagate unchanged, got {err}"
        );

        assert!(
            *backend.finished_via_session.borrow(),
            "the stranded flight was never landed"
        );
        assert_eq!(
            *backend.via_session.borrow().last().unwrap(),
            Rect::new(0.0, 0.0, 1280.0, 1080.0)
        );
        assert_eq!(engine.history.peek(1), Some(original));
    }

    #[test]
    fn a_no_op_after_a_retarget_does_not_corrupt_restore() {
        let backend = FakeBackend::new();
        let config = Config {
            animation: animation_config(),
            subsequent_execution_mode: tile_core::SubsequentExecutionMode::DoNothing,
            ..Default::default()
        };
        let mut engine = Engine::new(config);
        let original = backend.focused_window().unwrap().unwrap().frame;

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut after_frames(2, vec![WindowAction::CenterHalf, WindowAction::CenterHalf]),
            &mut |_| {},
        )
        .unwrap();

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::Restore,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
        )
        .unwrap();

        assert_eq!(
            backend.last_frame(),
            original,
            "Restore returned to a mid-flight frame instead of the pre-Tile one"
        );
    }

    #[test]
    fn history_records_the_frame_before_the_animation_started() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();
        let original = backend.focused_window().unwrap().unwrap().frame;

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
        )
        .unwrap();
        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::Restore,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
        )
        .unwrap();

        assert_eq!(backend.last_frame(), original);
    }

    #[test]
    fn the_committed_frame_is_the_one_the_app_allowed() {
        let backend = FakeBackend::with_min_size(1400.0, 200.0);
        let mut engine = engine_with_animation();

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
        )
        .unwrap();

        assert_eq!(backend.last_frame().width, 1400.0);
    }

    #[test]
    fn clamped_center_column_recenters_across_all_cycle_sizes() {
        let backend = FakeBackend::with_min_size(800.0, 200.0);
        let mut engine = Engine::default();
        engine.config.cycle_sizes = tile_core::CycleSize::ALL.to_vec();
        engine.config.normalize();

        // 1920px wide screen: 3/4 (1440), 2/3 (1280), 1/2 (960), 1/3 (640 -> 800), 1/4 (480 -> 800), back to 3/4 (1440).
        let expected = [
            Rect::new(240.0, 0.0, 1440.0, 1080.0),
            Rect::new(320.0, 0.0, 1280.0, 1080.0),
            Rect::new(480.0, 0.0, 960.0, 1080.0),
            Rect::new(560.0, 0.0, 800.0, 1080.0),
            Rect::new(560.0, 0.0, 800.0, 1080.0),
            Rect::new(240.0, 0.0, 1440.0, 1080.0),
        ];

        for expected_frame in expected {
            apply_once(&backend, &mut engine, WindowAction::CenterHalf, &mut |_| {}).unwrap();
            assert_eq!(backend.last_frame(), expected_frame);
        }
    }

    #[test]
    fn animated_clamped_center_column_recenters_via_session_and_fallback() {
        // Fallback path (`begin_animation` -> Ok(None)) cycling 2/3 -> 1/2 -> 1/3 (clamped to 800).
        let backend = FakeBackend::with_min_size(800.0, 200.0);
        let mut engine = engine_with_animation();
        let original = backend.focused_window().unwrap().unwrap().frame;

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::CenterHalf,
            animation_config(),
            &mut FixedPacer,
            &mut after_frames(2, vec![WindowAction::CenterHalf, WindowAction::CenterHalf]),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(backend.last_frame(), Rect::new(560.0, 0.0, 800.0, 1080.0));

        // Restore still returns to the original pre-Tile frame.
        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::Restore,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(backend.last_frame().x, original.x);
        assert_eq!(backend.last_frame().y, original.y);

        // Session path (`begin_animation` -> Ok(Some(session))) with min_w=1400 clamping 2/3 (1280).
        let mut session_backend =
            FakeBackend::with_restore_to(Rect::new(100.0, 100.0, 1400.0, 600.0));
        session_backend.min_size = Some((1400.0, 200.0));
        let mut engine = engine_with_animation();

        animated_pipeline(
            &session_backend,
            &mut engine,
            WindowAction::CenterHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            session_backend.via_session.borrow().last().copied(),
            Some(Rect::new(260.0, 0.0, 1400.0, 1080.0))
        );
    }

    #[test]
    fn superseded_clamped_center_column_recenters_when_landed() {
        let backend = FakeBackend::with_min_size(1400.0, 200.0);
        let mut engine = engine_with_animation();

        // Focus moves away mid-flight on a clamped CenterHalf 2/3 (1280 -> 1400), forcing `land`.
        let mut frame = 0;
        let focus_lost = &backend.focus_lost;
        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::CenterHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || {
                frame += 1;
                if frame == 2 {
                    *focus_lost.borrow_mut() = true;
                    Some(ActionRequest::from(WindowAction::Maximize))
                } else {
                    None
                }
            },
            &mut |_| {},
        )
        .unwrap();

        assert_eq!(backend.last_frame(), Rect::new(260.0, 0.0, 1400.0, 1080.0));
    }

    #[test]
    fn failed_recenter_still_commits_move_and_preserves_restore() {
        let backend = FakeBackend::with_min_size(1400.0, 200.0);
        *backend.fail_set_frame_on_call.borrow_mut() = Some(2);
        let mut engine = Engine::default();
        let original = backend.focused_window().unwrap().unwrap().frame;

        // First move applies (320, 0, 1400, 1080); second (recenter) fails as if focus changed.
        let outcome =
            apply_once(&backend, &mut engine, WindowAction::CenterHalf, &mut |_| {}).unwrap();
        assert_eq!(outcome, ActionOutcome::Moved);
        assert_eq!(backend.last_frame(), Rect::new(320.0, 0.0, 1400.0, 1080.0));

        // History was still recorded, so Restore returns to the pre-Tile origin.
        apply_once(&backend, &mut engine, WindowAction::Restore, &mut |_| {}).unwrap();
        assert_eq!(backend.last_frame().x, original.x);
        assert_eq!(backend.last_frame().y, original.y);
    }

    #[test]
    fn display_throw_of_center_column_recenters_when_clamped() {
        let mut backend = FakeBackend::with_min_size(650.0, 200.0);
        backend.screens = vec![
            Screen {
                id: "wide".into(),
                frame: Rect::new(0.0, 0.0, 2560.0, 1440.0),
                work_area: Rect::new(0.0, 0.0, 2560.0, 1440.0),
                scale_factor: 1.0,
                is_primary: true,
                refresh_rate_hz: Some(60),
            },
            Screen {
                id: "laptop".into(),
                frame: Rect::new(2560.0, 0.0, 1470.0, 956.0),
                work_area: Rect::new(2560.0, 25.0, 1470.0, 931.0),
                scale_factor: 2.0,
                is_primary: false,
                refresh_rate_hz: Some(60),
            },
        ];
        let mut engine = Engine::default();

        // Cycle to Center Column 1/3 on the 2560px monitor (width 854 fits without clamping).
        for _ in 0..3 {
            apply_once(&backend, &mut engine, WindowAction::CenterHalf, &mut |_| {}).unwrap();
        }
        assert_eq!(backend.last_frame().width, 854.0);

        // Throw right to the 1470px laptop display: 1/3 (490) clamps to 650 and must center.
        apply_once(
            &backend,
            &mut engine,
            WindowAction::DisplayRight,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            backend.last_frame(),
            Rect::new(2560.0 + 410.0, 25.0, 650.0, 931.0)
        );
    }

    #[test]
    fn a_preempting_action_lands_on_its_own_target() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut after_frames(2, vec![WindowAction::Maximize]),
            &mut |_| {},
        )
        .unwrap();

        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 1920.0, 1080.0));
    }

    #[test]
    fn a_repeat_arriving_mid_flight_still_advances_the_size_cycle() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut after_frames(2, vec![WindowAction::LeftHalf]),
            &mut |_| {},
        )
        .unwrap();

        let cycled = backend.last_frame();
        assert_eq!(
            cycled.width, 960.0,
            "expected the cycle to step from two thirds to a half, got {cycled:?}"
        );
    }

    #[test]
    fn every_press_is_reported_even_when_absorbed_mid_flight() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();
        let mut seen: Vec<(ActionTarget, ActionOutcome)> = Vec::new();

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut after_frames(2, vec![WindowAction::Maximize, WindowAction::RightHalf]),
            &mut |report| seen.push((report.target, report.outcome)),
        )
        .unwrap();

        assert_eq!(
            seen,
            vec![
                (WindowAction::LeftHalf.into(), ActionOutcome::Moved),
                (WindowAction::Maximize.into(), ActionOutcome::Moved),
                (WindowAction::RightHalf.into(), ActionOutcome::Moved),
            ]
        );
    }

    #[test]
    fn a_move_is_reported_before_the_window_starts_travelling() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();
        let mut frames_at_report = None;

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| frames_at_report = Some(backend.frames.borrow().len()),
        )
        .unwrap();

        let total = backend.frames.borrow().len();
        assert!(total > 3, "expected a real animation, got {total} frames");
        assert_eq!(
            frames_at_report,
            Some(0),
            "the report must precede the motion, not trail it"
        );
    }

    #[test]
    fn several_presses_in_flight_resolve_to_the_last_one() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut after_frames(2, vec![WindowAction::Maximize, WindowAction::RightHalf]),
            &mut |_| {},
        )
        .unwrap();

        assert_eq!(backend.last_frame(), Rect::new(640.0, 0.0, 1280.0, 1080.0));
    }

    #[test]
    fn switching_the_animation_off_applies_the_move_in_one_frame() {
        let backend = FakeBackend::new();
        let config = Config {
            animation: AnimationConfig {
                enabled: false,
                ..AnimationConfig::default()
            },
            ..Default::default()
        };
        let mut engine = Engine::new(config);

        apply_once(&backend, &mut engine, WindowAction::LeftHalf, &mut |_| {}).unwrap();

        assert_eq!(backend.frames.borrow().len(), 1);
        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 1280.0, 1080.0));
    }

    /// Tray menu clicks now cycle on repeats while still carrying menu origin.
    #[test]
    fn menu_requests_cycle_on_repeat_clicks() {
        let menu = ActionRequest::from_menu(WindowAction::LeftHalf);

        let backend = FakeBackend::new();
        let mut engine = Engine::new(Config::default());
        apply_once(&backend, &mut engine, menu, &mut |_| {}).unwrap();
        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 1280.0, 1080.0));
        assert_eq!(
            apply_once(&backend, &mut engine, menu, &mut |_| {}).unwrap(),
            ActionOutcome::Moved
        );
        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 960.0, 1080.0));
    }

    /// The welcome walkthrough ticks a step off on `Moved` and asks the user
    /// to open a window on `NoWindow`, so a pipeline that reported both as
    /// plain success would have it congratulating people for nothing.
    #[test]
    fn the_outcome_tells_a_move_apart_from_having_nothing_to_move() {
        let backend = FakeBackend::new();
        let mut engine = Engine::new(Config::default());

        assert_eq!(
            apply_once(&backend, &mut engine, WindowAction::LeftHalf, &mut |_| {}).unwrap(),
            ActionOutcome::Moved
        );

        let empty = InertWindowBackend;
        assert_eq!(
            apply_once(&empty, &mut engine, WindowAction::LeftHalf, &mut |_| {}).unwrap(),
            ActionOutcome::NoWindow
        );
    }

    #[test]
    fn action_reports_carry_composed_flag_for_real_and_preview_holds() {
        let backend = FakeBackend::new();
        let mut engine = Engine::new(Config::default());
        let mut real = Vec::new();
        for action in [
            WindowAction::RightHalf,
            WindowAction::Maximize,
            WindowAction::Maximize,
            WindowAction::Maximize,
        ] {
            apply_once(
                &backend,
                &mut engine,
                ActionRequest::from_hotkey(action, Some(1)),
                &mut |r| real.push((r.target, r.composed, r.outcome)),
            )
            .unwrap();
        }
        assert_eq!(
            real,
            vec![
                (
                    ActionTarget::Action(WindowAction::RightHalf),
                    false,
                    ActionOutcome::Moved
                ),
                (
                    ActionTarget::Corner(tile_core::Corner::TopRight),
                    true,
                    ActionOutcome::Moved
                ),
                (
                    ActionTarget::Action(WindowAction::Maximize),
                    false,
                    ActionOutcome::Moved
                ),
                (
                    ActionTarget::Action(WindowAction::CenterHalf),
                    true,
                    ActionOutcome::Moved
                ),
            ]
        );

        let empty = InertWindowBackend;
        let mut preview = Vec::new();
        for action in [
            WindowAction::RightHalf,
            WindowAction::Maximize,
            WindowAction::Maximize,
            WindowAction::Maximize,
        ] {
            apply_once(
                &empty,
                &mut engine,
                ActionRequest::from_hotkey(action, Some(2)),
                &mut |r| preview.push((r.target, r.composed, r.outcome)),
            )
            .unwrap();
        }
        assert_eq!(
            preview,
            vec![
                (
                    ActionTarget::Action(WindowAction::RightHalf),
                    false,
                    ActionOutcome::NoWindow
                ),
                (
                    ActionTarget::Corner(tile_core::Corner::TopRight),
                    true,
                    ActionOutcome::NoWindow
                ),
                (
                    ActionTarget::Action(WindowAction::Maximize),
                    false,
                    ActionOutcome::NoWindow
                ),
                (
                    ActionTarget::Action(WindowAction::CenterHalf),
                    true,
                    ActionOutcome::NoWindow
                ),
            ]
        );
    }

    /// Minimal backends so `AppState` can be built in a test. Neither is
    /// exercised here: the orientation claim never touches a window or a
    /// hotkey, it only decides whether to persist a flag.
    struct InertWindowBackend;

    impl WindowBackend for InertWindowBackend {
        fn focused_window(&self) -> tile_platform::Result<Option<WindowSnapshot>> {
            Ok(None)
        }

        fn screens(&self) -> tile_platform::Result<Vec<Screen>> {
            Ok(Vec::new())
        }

        fn set_window_frame(&self, _id: WindowId, target: Rect) -> tile_platform::Result<Rect> {
            Ok(target)
        }

        fn permission_status(&self, _prompt: bool) -> tile_platform::Result<PermissionStatus> {
            Ok(PermissionStatus::NotRequired)
        }
    }

    /// Two displays arranged the way a laptop usually sits beside a larger
    /// main display: the primary is the *second* screen from the left.
    ///
    /// `screens` deliberately lists the primary first, which is how the OS
    /// tends to enumerate them, so a test using this backend fails if the
    /// index is taken from enumeration order rather than geometry.
    struct SideBySideBackend {
        focused: Option<Rect>,
    }

    impl SideBySideBackend {
        const LEFT: Rect = Rect {
            x: -1920.0,
            y: 243.0,
            width: 1440.0,
            height: 900.0,
        };
        const PRIMARY: Rect = Rect {
            x: 0.0,
            y: 0.0,
            width: 2560.0,
            height: 1440.0,
        };
    }

    impl WindowBackend for SideBySideBackend {
        fn focused_window(&self) -> tile_platform::Result<Option<WindowSnapshot>> {
            Ok(self.focused.map(|frame| WindowSnapshot { id: 1, frame }))
        }

        fn screens(&self) -> tile_platform::Result<Vec<Screen>> {
            Ok(vec![
                Screen {
                    id: "primary".into(),
                    frame: Self::PRIMARY,
                    work_area: Self::PRIMARY,
                    scale_factor: 1.0,
                    is_primary: true,
                    refresh_rate_hz: Some(60),
                },
                Screen {
                    id: "left".into(),
                    frame: Self::LEFT,
                    work_area: Self::LEFT,
                    scale_factor: 1.0,
                    is_primary: false,
                    refresh_rate_hz: Some(120),
                },
            ])
        }

        fn set_window_frame(&self, _id: WindowId, target: Rect) -> tile_platform::Result<Rect> {
            Ok(target)
        }

        fn permission_status(&self, _prompt: bool) -> tile_platform::Result<PermissionStatus> {
            Ok(PermissionStatus::NotRequired)
        }
    }

    fn state_looking_at(focused: Option<Rect>) -> AppState {
        AppState::new(
            Box::new(SideBySideBackend { focused }),
            Box::new(CountingHotkeyBackend::default()),
            Config::default(),
            BuildKind::Development,
            None,
            false,
        )
    }

    /// The welcome stage counts its miniatures left to right, and the main
    /// display is often not the leftmost one. A window on the primary of this
    /// desk belongs on the *second* miniature, not the first.
    #[test]
    fn the_current_screen_is_counted_left_to_right_not_by_enumeration() {
        let state = state_looking_at(Some(Rect::new(200.0, 200.0, 800.0, 600.0)));
        assert_eq!(state.current_screen_index().unwrap(), 1);
    }

    #[test]
    fn welcome_display_neighbors_match_directional_moves_and_bridge_keys() {
        let state = state_looking_at(None);
        let neighbors = state.display_neighbors().unwrap();
        assert_eq!(neighbors.len(), 2);
        assert_eq!(neighbors[0].len(), 1);
        assert_eq!(neighbors[0].get(&WindowAction::DisplayRight), Some(&1));
        assert_eq!(neighbors[1].len(), 1);
        assert_eq!(neighbors[1].get(&WindowAction::DisplayLeft), Some(&0));
        assert_eq!(
            serde_json::to_value(&neighbors).unwrap(),
            serde_json::json!([{"display-right": 1}, {"display-left": 0}])
        );
    }

    #[test]
    fn a_window_on_the_leftmost_display_is_the_first_screen() {
        let state = state_looking_at(Some(Rect::new(-1800.0, 300.0, 800.0, 600.0)));
        assert_eq!(state.current_screen_index().unwrap(), 0);
    }

    /// With nothing movable focused, the pane belongs where a window would
    /// most likely open rather than on whichever screen sits furthest left.
    #[test]
    fn without_a_focused_window_the_primary_display_is_used() {
        let state = state_looking_at(None);
        assert_eq!(state.current_screen_index().unwrap(), 1);
    }

    /// The stage mirrors the window it is describing, so a throw across
    /// displays has to report where the window is *going*. Reporting where it
    /// started would leave the miniature behind on the old screen.
    #[test]
    fn a_display_throw_reports_the_destination_screen() {
        let backend = SideBySideBackend {
            focused: Some(Rect::new(200.0, 200.0, 800.0, 600.0)),
        };
        let mut engine = Engine::new(Config::default());
        let mut seen: Vec<Option<usize>> = Vec::new();

        apply_once(
            &backend,
            &mut engine,
            WindowAction::DisplayLeft,
            &mut |report| seen.push(report.screen),
        )
        .unwrap();

        assert_eq!(
            seen,
            vec![Some(0)],
            "thrown off the primary, the window lands on the leftmost display"
        );
    }

    /// A press with nothing to act on still reaches the walkthrough, and must
    /// not claim a display it never touched.
    #[test]
    fn an_action_with_nothing_to_move_reports_no_display() {
        let backend = SideBySideBackend { focused: None };
        let mut engine = Engine::new(Config::default());
        let mut seen: Vec<Option<usize>> = Vec::new();

        apply_once(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            &mut |report| seen.push(report.screen),
        )
        .unwrap();

        assert_eq!(seen, vec![None]);
    }

    /// Counts `apply` calls through a shared handle, so a test can prove that
    /// recording a UI flag did not re-register the OS hotkeys.
    #[derive(Default)]
    struct CountingHotkeyBackend {
        applies: Arc<AtomicUsize>,
    }

    impl HotkeyBackend for CountingHotkeyBackend {
        fn apply(
            &mut self,
            _bindings: &[HotkeyBinding],
            _compose_modifiers: Option<Modifiers>,
        ) -> tile_platform::Result<HotkeyApplyReport> {
            self.applies.fetch_add(1, Ordering::Relaxed);
            Ok(HotkeyApplyReport::default())
        }

        fn shutdown(&mut self) {}
    }

    fn state_with_orientation(dir: &std::path::Path, pending: bool) -> AppState {
        state_counting_applies(dir, pending).0
    }

    fn state_counting_applies(
        dir: &std::path::Path,
        pending: bool,
    ) -> (AppState, Arc<AtomicUsize>) {
        let applies = Arc::new(AtomicUsize::new(0));
        let state = AppState::new(
            Box::new(InertWindowBackend),
            Box::new(CountingHotkeyBackend {
                applies: Arc::clone(&applies),
            }),
            Config::default(),
            BuildKind::Development,
            Some(dir.to_path_buf()),
            pending,
        );
        (state, applies)
    }

    /// An unreadable config that could not be moved aside is the user's only
    /// copy, so no setting change may be written over it.
    #[test]
    fn settings_are_not_saved_over_a_config_that_could_not_be_backed_up() {
        let dir =
            std::env::temp_dir().join(format!("tile-recovery-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = crate::config_store::config_file_path(&dir);
        std::fs::write(&path, b"precious but broken").unwrap();

        let state = state_with_orientation(&dir, false).with_config_recovery(Some(
            crate::config_store::ConfigRecovery {
                kind: crate::config_store::RecoveryKind::Corrupt,
                reset_fields: vec![],
                schema_version: None,
                backup_path: None,
            },
        ));
        state
            .update_config(|config| config.launch_on_login = !config.launch_on_login)
            .unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"precious but broken");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_recovery_notice_is_shown_until_dismissed() {
        let dir =
            std::env::temp_dir().join(format!("tile-recovery-{}-{}", std::process::id(), line!()));
        let backup = dir.join("config.corrupt-1.json");
        let state = state_with_orientation(&dir, false).with_config_recovery(Some(
            crate::config_store::ConfigRecovery {
                kind: crate::config_store::RecoveryKind::PartialReset,
                reset_fields: vec!["gap".into()],
                schema_version: None,
                backup_path: Some(backup.clone()),
            },
        ));
        assert_eq!(
            state.config_recovery().and_then(|r| r.backup_path),
            Some(backup)
        );
        state.dismiss_config_recovery();
        assert!(state.config_recovery().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn versioned_backups_in(dir: &std::path::Path, version: u32) -> Vec<PathBuf> {
        let prefix = format!("config.v{version}-backup-");
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&prefix))
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn newer_schema_config_is_backed_up_lazily_on_first_write_only() {
        let dir =
            std::env::temp_dir().join(format!("tile-recovery-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        let newer = tile_core::CONFIG_SCHEMA_VERSION + 1;
        let original = format!(r#"{{"schemaVersion":{newer},"launchOnLogin":false,"future":1}}"#);
        let path = crate::config_store::config_file_path(&dir);
        std::fs::write(&path, &original).unwrap();

        let loaded = crate::config_store::load_from_dir(&dir);
        assert!(versioned_backups_in(&dir, newer).is_empty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        let state = AppState::new(
            Box::new(InertWindowBackend),
            Box::new(CountingHotkeyBackend {
                applies: Arc::new(AtomicUsize::new(0)),
            }),
            loaded.config,
            BuildKind::Development,
            Some(dir.clone()),
            false,
        )
        .with_config_recovery(loaded.recovery);

        // First write backs up the newer file before saving the current schema.
        let updated = state
            .update_config(|config| config.gaps = tile_core::Gaps::uniform(14.0))
            .unwrap();
        let backups = versioned_backups_in(&dir, newer);
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), original);
        assert_eq!(
            state.config_recovery().and_then(|r| r.backup_path),
            Some(backups[0].clone())
        );
        assert_eq!(
            crate::config_store::load_from_dir(&dir).config.gaps,
            updated.gaps
        );

        // A second write must not create another versioned backup.
        state
            .update_config(|config| config.gaps = tile_core::Gaps::uniform(18.0))
            .unwrap();
        assert_eq!(versioned_backups_in(&dir, newer), backups);
        assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), original);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dismissing_newer_schema_notice_still_backs_up_on_first_write() {
        let dir =
            std::env::temp_dir().join(format!("tile-recovery-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        let newer = tile_core::CONFIG_SCHEMA_VERSION + 1;
        let original = format!(r#"{{"schemaVersion":{newer},"future":true}}"#);
        let path = crate::config_store::config_file_path(&dir);
        std::fs::write(&path, &original).unwrap();

        let loaded = crate::config_store::load_from_dir(&dir);
        let state = state_with_orientation(&dir, false).with_config_recovery(loaded.recovery);
        state.dismiss_config_recovery();
        assert!(state.config_recovery().is_none());

        state
            .update_config(|config| config.animation.enabled = !config.animation.enabled)
            .unwrap();
        let backups = versioned_backups_in(&dir, newer);
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), original);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_deferred_newer_schema_backup_refuses_save_and_preserves_file() {
        let dir =
            std::env::temp_dir().join(format!("tile-recovery-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        let newer = tile_core::CONFIG_SCHEMA_VERSION + 1;
        let original = format!(r#"{{"schemaVersion":{newer},"launchOnLogin":false,"future":42}}"#);
        let path = crate::config_store::config_file_path(&dir);
        std::fs::write(&path, &original).unwrap();

        let loaded = crate::config_store::load_from_dir(&dir);
        let state = AppState::new(
            Box::new(InertWindowBackend),
            Box::new(CountingHotkeyBackend {
                applies: Arc::new(AtomicUsize::new(0)),
            }),
            loaded.config,
            BuildKind::Development,
            Some(dir.clone()),
            false,
        )
        .with_config_recovery(loaded.recovery);
        let before = state.config();

        // Force the deferred backup to fail while keeping config.json in place.
        #[cfg(windows)]
        let blocker = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&path)
                .unwrap()
        };
        #[cfg(unix)]
        struct DirModeGuard(PathBuf);
        #[cfg(unix)]
        impl Drop for DirModeGuard {
            fn drop(&mut self) {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            }
        }
        #[cfg(unix)]
        let blocker = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
            DirModeGuard(dir.clone())
        };

        let err = state
            .update_config(|config| config.gaps = tile_core::Gaps::uniform(20.0))
            .unwrap_err();
        drop(blocker);

        assert_eq!(err.kind, crate::settings_error::SettingsErrorKind::NotSaved);
        assert_eq!(state.config(), before, "failed save must roll back");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            original,
            "newer-schema file must stay untouched when backup fails"
        );
        assert!(versioned_backups_in(&dir, newer).is_empty());
        assert!(state
            .config_recovery()
            .and_then(|r| r.backup_path)
            .is_none());

        // Once the failure clears, the next write still backs up before saving.
        state
            .update_config(|config| config.gaps = tile_core::Gaps::uniform(20.0))
            .unwrap();
        let backups = versioned_backups_in(&dir, newer);
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), original);
        assert_eq!(
            crate::config_store::load_from_dir(&dir).config.gaps,
            tile_core::Gaps::uniform(20.0)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn failed_save_after_newer_schema_backup_keeps_protection_for_retry() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir =
            std::env::temp_dir().join(format!("tile-recovery-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        let newer = tile_core::CONFIG_SCHEMA_VERSION + 1;
        let original = format!(r#"{{"schemaVersion":{newer},"launchOnLogin":false,"future":1}}"#);
        let path = crate::config_store::config_file_path(&dir);
        std::fs::write(&path, &original).unwrap();

        // Seed an older backup to verify a failed save does not prune it.
        let old_backups: Vec<PathBuf> = (1..=crate::config_store::MAX_BACKUPS as u64)
            .map(|ts| {
                let p = dir.join(crate::config_store::backup_file_name(ts));
                std::fs::write(&p, b"old").unwrap();
                p
            })
            .collect();

        let loaded = crate::config_store::load_from_dir(&dir);
        let state = state_with_orientation(&dir, false).with_config_recovery(loaded.recovery);
        let before = state.config();

        // Allow reads (so the backup succeeds) while denying FILE_SHARE_DELETE
        // (so atomic rename replacement in save_to_dir fails).
        const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;
        let non_replaceable = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ_WRITE)
            .open(&path)
            .unwrap();

        let err = state
            .update_config(|config| config.gaps = tile_core::Gaps::uniform(22.0))
            .unwrap_err();
        drop(non_replaceable);

        assert_eq!(err.kind, crate::settings_error::SettingsErrorKind::NotSaved);
        assert_eq!(state.config(), before);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        assert!(
            versioned_backups_in(&dir, newer).is_empty(),
            "redundant backup must be cleaned up when replacement fails"
        );
        for old in &old_backups {
            assert!(old.exists(), "failed save must not prune {}", old.display());
        }
        assert!(state
            .config_recovery()
            .and_then(|r| r.backup_path)
            .is_none());

        // An external edit to the still-untouched newer file before retrying
        // must be captured verbatim when the retry succeeds.
        let edited = format!(r#"{{"schemaVersion":{newer},"launchOnLogin":false,"future":2}}"#);
        std::fs::write(&path, &edited).unwrap();

        state
            .update_config(|config| config.gaps = tile_core::Gaps::uniform(22.0))
            .unwrap();
        let backups = versioned_backups_in(&dir, newer);
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), edited);
        assert_eq!(
            state.config_recovery().and_then(|r| r.backup_path),
            Some(backups[0].clone())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn externally_deleted_newer_schema_config_clears_notice_on_write() {
        let dir =
            std::env::temp_dir().join(format!("tile-recovery-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        let newer = tile_core::CONFIG_SCHEMA_VERSION + 1;
        let original = format!(r#"{{"schemaVersion":{newer},"future":1}}"#);
        let path = crate::config_store::config_file_path(&dir);
        std::fs::write(&path, &original).unwrap();

        let loaded = crate::config_store::load_from_dir(&dir);
        let state = state_with_orientation(&dir, false).with_config_recovery(loaded.recovery);
        std::fs::remove_file(&path).unwrap();

        state
            .update_config(|config| config.gaps = tile_core::Gaps::uniform(15.0))
            .unwrap();

        assert!(versioned_backups_in(&dir, newer).is_empty());
        assert!(
            state.config_recovery().is_none(),
            "notice must clear once a fresh config replaces the deleted newer file"
        );
        assert_eq!(
            crate::config_store::load_from_dir(&dir).config.gaps,
            tile_core::Gaps::uniform(15.0)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The orientation must record itself the moment it is claimed. Nothing
    /// else writes the config at startup, so a user who quits without touching
    /// a setting would otherwise be shown it again on the next launch.
    #[test]
    fn claiming_the_orientation_persists_it_immediately() {
        let dir = std::env::temp_dir().join(format!(
            "tile-orientation-{}-{}",
            std::process::id(),
            line!()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let state = state_with_orientation(&dir, true);
        assert!(state.take_orientation(), "the first claim wins");
        assert!(
            state.config().orientation_shown,
            "claiming must set the flag"
        );

        // The point of the test: it survives a restart, without any dismissal.
        let reloaded = crate::config_store::load_from_dir(&dir);
        assert!(
            reloaded.config.orientation_shown,
            "the flag must be on disk, not only in memory"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_orientation_can_only_be_claimed_once() {
        let dir = std::env::temp_dir().join(format!(
            "tile-orientation-{}-{}",
            std::process::id(),
            line!()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let state = state_with_orientation(&dir, true);
        assert!(state.take_orientation());
        assert!(!state.take_orientation(), "a second claim must lose");
        assert!(!state.orientation_pending());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An existing user is never owed an orientation, and claiming must not
    /// write a config on their behalf.
    #[test]
    fn a_returning_user_is_never_owed_an_orientation() {
        let dir = std::env::temp_dir().join(format!(
            "tile-orientation-{}-{}",
            std::process::id(),
            line!()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let state = state_with_orientation(&dir, false);
        assert!(!state.take_orientation());
        assert!(
            !crate::config_store::config_file_path(&dir).exists(),
            "nothing should have been written"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Recording that a welcome panel appeared is not a settings change, so it
    /// must not re-register the OS hotkeys or disturb the recorded failures.
    #[test]
    fn claiming_the_orientation_does_not_reapply_hotkeys() {
        let dir = std::env::temp_dir().join(format!(
            "tile-orientation-{}-{}",
            std::process::id(),
            line!()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let (state, applies) = state_counting_applies(&dir, true);
        assert_eq!(applies.load(Ordering::Relaxed), 0);

        assert!(state.take_orientation());

        assert_eq!(
            applies.load(Ordering::Relaxed),
            0,
            "claiming the orientation must not touch the hotkey backend"
        );
        // The flag still reached disk through the save-only path.
        assert!(
            crate::config_store::load_from_dir(&dir)
                .config
                .orientation_shown
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A change that cannot reach disk must not linger in memory: the UI
    /// re-reads the config after an error and must see what is actually in
    /// force, and the OS hotkeys must not be re-registered for it.
    #[test]
    fn an_unsaved_change_is_rolled_back() {
        let dir =
            std::env::temp_dir().join(format!("tile-unsaved-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();
        // A file where the config directory should be makes every save fail.
        let blocked = dir.join("not-a-directory");
        std::fs::write(&blocked, b"").unwrap();

        let (state, applies) = state_counting_applies(&blocked, false);
        let before = state.config();

        let err = state
            .update_config(|config| config.animation.enabled = !config.animation.enabled)
            .unwrap_err();

        assert_eq!(err.kind, crate::settings_error::SettingsErrorKind::NotSaved);
        assert_eq!(state.config(), before, "the change must be rolled back");
        assert_eq!(applies.load(Ordering::Relaxed), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_change_is_kept_and_applied() {
        let dir =
            std::env::temp_dir().join(format!("tile-saved-{}-{}", std::process::id(), line!()));
        std::fs::create_dir_all(&dir).unwrap();

        let (state, applies) = state_counting_applies(&dir, false);
        let config = state
            .update_config(|config| config.animation.enabled = false)
            .unwrap();

        assert!(!config.animation.enabled);
        assert!(
            !crate::config_store::load_from_dir(&dir)
                .config
                .animation
                .enabled
        );
        assert_eq!(applies.load(Ordering::Relaxed), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn group_modifiers_reject_empty_or_colliding_and_persist_valid_changes() {
        let dir = reset_test_dir(line!());
        let state = state_with_orientation(&dir, false);

        // Empty modifier is rejected.
        let err = state
            .set_group_modifiers(ShortcutGroup::Placement, Modifiers::NONE)
            .unwrap_err();
        assert_eq!(
            err.kind,
            crate::settings_error::SettingsErrorKind::InvalidShortcut
        );

        // Matching modifiers while both groups bind arrow keys is rejected.
        let base = state.config().placement_modifiers;
        let err = state
            .set_group_modifiers(ShortcutGroup::Displays, base)
            .unwrap_err();
        assert_eq!(
            err.kind,
            crate::settings_error::SettingsErrorKind::InvalidShortcut
        );

        // Distinct custom modifier succeeds and persists.
        let custom = Modifiers::CONTROL | Modifiers::SHIFT;
        let saved = state
            .set_group_modifiers(ShortcutGroup::Placement, custom)
            .unwrap();
        assert_eq!(saved.placement_modifiers, custom);
        assert_eq!(crate::config_store::load_from_dir(&dir).config, saved);

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn reset_test_dir(tag: u32) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("tile-reset-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The user's settings as they stood before a reset in these tests.
    fn customised() -> Config {
        let mut config = Config::default();
        config.set_key(WindowAction::LeftHalf, None);
        config.gaps.window = 12.0;
        config.launch_on_login = false;
        config.animation.enabled = false;
        config
    }

    fn default_login() -> bool {
        Config::default().launch_on_login
    }

    /// Undo after a reset brings the previous settings back — on disk and
    /// with their hotkeys re-applied — and neither step rewinds the
    /// orientation, which is a fact about the installation, not a setting.
    #[test]
    fn undoing_a_reset_restores_the_previous_settings() {
        let dir = reset_test_dir(line!());
        let (state, applies) = state_counting_applies(&dir, true);
        state
            .update_config(|config| *config = customised())
            .unwrap();
        assert!(state.take_orientation());

        let reset = state.reset_to_defaults(default_login()).unwrap();
        assert_eq!(reset.gaps.window, Config::default().gaps.window);
        assert!(
            reset.orientation_shown,
            "a reset must not owe the orientation again"
        );
        assert_eq!(state.reset_undo_launch_on_login(), Some(false));

        let applied_before = applies.load(Ordering::Relaxed);
        let restored = state
            .undo_reset_to_defaults(None)
            .unwrap()
            .expect("nothing changed since the reset");

        assert_eq!(restored.binding(WindowAction::LeftHalf), None);
        assert_eq!(restored.gaps.window, 12.0);
        assert!(!restored.launch_on_login);
        assert!(!restored.animation.enabled);
        assert!(
            restored.orientation_shown,
            "undo must not owe the orientation again"
        );
        assert_eq!(state.config(), restored);
        assert_eq!(
            applies.load(Ordering::Relaxed),
            applied_before + 1,
            "the restored shortcuts must be re-applied"
        );
        assert_eq!(crate::config_store::load_from_dir(&dir).config, restored);
        assert!(
            state.undo_reset_to_defaults(None).unwrap().is_none(),
            "an undo is used up once taken"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Any change after a reset — from the settings window or the welcome
    /// window — ends the undo, so it can never overwrite a newer choice.
    #[test]
    fn a_change_after_a_reset_ends_the_undo() {
        let dir = reset_test_dir(line!());
        let state = state_with_orientation(&dir, false);
        state
            .update_config(|config| *config = customised())
            .unwrap();

        state.reset_to_defaults(default_login()).unwrap();
        let newer = state
            .update_config(|config| config.launch_on_login = false)
            .unwrap();

        assert_eq!(state.reset_undo_launch_on_login(), None);
        assert!(state.undo_reset_to_defaults(None).unwrap().is_none());
        assert_eq!(state.config(), newer, "the newer change stands");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Resetting twice in a row keeps the settings from before the first
    /// reset, rather than offering to "undo" back to the defaults.
    #[test]
    fn a_repeated_reset_keeps_the_first_snapshot() {
        let dir = reset_test_dir(line!());
        let state = state_with_orientation(&dir, false);
        state
            .update_config(|config| *config = customised())
            .unwrap();

        state.reset_to_defaults(default_login()).unwrap();
        state.reset_to_defaults(default_login()).unwrap();
        let restored = state
            .undo_reset_to_defaults(None)
            .unwrap()
            .expect("undo is available");

        assert_eq!(restored.gaps.window, 12.0);
        assert!(!restored.launch_on_login);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When the OS refused to move the login item, the caller keeps the
    /// current value rather than the one being restored.
    #[test]
    fn an_undo_can_keep_the_current_login_item() {
        let dir = reset_test_dir(line!());
        let state = state_with_orientation(&dir, false);
        state
            .update_config(|config| *config = customised())
            .unwrap();
        state.reset_to_defaults(true).unwrap();

        let restored = state.undo_reset_to_defaults(Some(true)).unwrap().unwrap();

        assert!(restored.launch_on_login);
        assert_eq!(restored.gaps.window, 12.0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A change that fails to save is rolled back entirely, so it does not
    /// cost the user their undo either.
    #[test]
    fn a_failed_save_keeps_the_undo() {
        let dir = reset_test_dir(line!());
        let blocked = dir.join("not-a-directory");
        std::fs::write(&blocked, b"").unwrap();
        let state = state_with_orientation(&blocked, false);
        // Seed a snapshot directly: with saves failing, no reset can commit.
        *lock(&state.reset_undo) = Some(customised());

        assert!(state
            .update_config(|config| config.gaps.window = 3.0)
            .is_err());
        assert_eq!(state.reset_undo_launch_on_login(), Some(false));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A fake OS login item: records every value it is asked to set, and
    /// refuses the calls whose (zero-based) index is in `refuse`.
    fn fake_login_item<'a>(
        calls: &'a RefCell<Vec<bool>>,
        refuse: &'a [usize],
    ) -> impl FnMut(bool) -> Result<(), SettingsError> + 'a {
        move |enabled| {
            let index = calls.borrow().len();
            calls.borrow_mut().push(enabled);
            if refuse.contains(&index) {
                Err(SettingsError::login_item("refused"))
            } else {
                Ok(())
            }
        }
    }

    /// The login item moves before the preference is saved, and both land.
    #[test]
    fn launch_on_login_moves_the_login_item_then_saves() {
        let dir = reset_test_dir(line!());
        let state = state_with_orientation(&dir, false);
        let target = !state.config().launch_on_login;
        let calls = RefCell::new(Vec::new());

        let txn = state.settings_transaction();
        let before = txn.revision();
        let config = txn
            .set_launch_on_login(target, &mut fake_login_item(&calls, &[]))
            .unwrap();

        assert_eq!(*calls.borrow(), vec![target]);
        assert_eq!(config.launch_on_login, target);
        assert_eq!(txn.revision(), before + 1);
        drop(txn);
        assert_eq!(
            crate::config_store::load_from_dir(&dir)
                .config
                .launch_on_login,
            target
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A login item the OS refused is never recorded as the preference.
    #[test]
    fn a_refused_login_item_saves_nothing() {
        let dir = reset_test_dir(line!());
        let state = state_with_orientation(&dir, false);
        let before_config = state.config();
        let calls = RefCell::new(Vec::new());

        let txn = state.settings_transaction();
        let before = txn.revision();
        let err = txn
            .set_launch_on_login(
                !before_config.launch_on_login,
                &mut fake_login_item(&calls, &[0]),
            )
            .unwrap_err();

        assert_eq!(
            err.kind,
            crate::settings_error::SettingsErrorKind::LoginItem
        );
        assert_eq!(txn.revision(), before, "nothing was committed");
        assert_eq!(txn.config(), before_config);
        drop(txn);
        assert!(!crate::config_store::config_file_path(&dir).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A save that fails after the login item moved puts the login item back,
    /// and reports the save failure.
    #[test]
    fn a_failed_save_puts_the_login_item_back() {
        let dir = reset_test_dir(line!());
        let blocked = dir.join("not-a-directory");
        std::fs::write(&blocked, b"").unwrap();
        let state = state_with_orientation(&blocked, false);
        let previous = state.config().launch_on_login;
        let calls = RefCell::new(Vec::new());

        let txn = state.settings_transaction();
        let err = txn
            .set_launch_on_login(!previous, &mut fake_login_item(&calls, &[]))
            .unwrap_err();

        assert_eq!(err.kind, crate::settings_error::SettingsErrorKind::NotSaved);
        assert_eq!(*calls.borrow(), vec![!previous, previous]);
        assert_eq!(txn.config().launch_on_login, previous);
        drop(txn);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When the login item cannot be put back either, the user must hear that
    /// the OS and the preference now disagree.
    #[test]
    fn a_failed_revert_reports_the_login_item_out_of_sync() {
        let dir = reset_test_dir(line!());
        let blocked = dir.join("not-a-directory");
        std::fs::write(&blocked, b"").unwrap();
        let state = state_with_orientation(&blocked, false);
        let previous = state.config().launch_on_login;
        let calls = RefCell::new(Vec::new());

        let err = state
            .settings_transaction()
            .set_launch_on_login(!previous, &mut fake_login_item(&calls, &[1]))
            .unwrap_err();

        assert_eq!(
            err.kind,
            crate::settings_error::SettingsErrorKind::OutOfSync
        );
        assert_eq!(*calls.borrow(), vec![!previous, previous]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A restore whose login item the OS refused still restores everything
    /// else, keeps launch at login as it was, and counts as committed so the
    /// other windows are told.
    #[test]
    fn a_restore_with_a_refused_login_item_restores_the_rest() {
        let dir = reset_test_dir(line!());
        let state = state_with_orientation(&dir, false);
        state
            .update_config(|config| {
                *config = customised();
                config.launch_on_login = !default_login();
            })
            .unwrap();
        let calls = RefCell::new(Vec::new());

        let txn = state.settings_transaction();
        let before = txn.revision();
        let err = txn
            .restore_defaults(&mut fake_login_item(&calls, &[0]))
            .unwrap_err();

        assert_eq!(
            err.kind,
            crate::settings_error::SettingsErrorKind::LoginItem
        );
        assert_eq!(txn.revision(), before + 1, "the rest was committed");
        let config = txn.config();
        assert_eq!(config.gaps.window, Config::default().gaps.window);
        assert_eq!(config.launch_on_login, !default_login());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Undo moves the login item back to the value it is restoring, inside the
    /// same transaction as the restore it undoes.
    #[test]
    fn undoing_a_restore_moves_the_login_item_back() {
        let dir = reset_test_dir(line!());
        let state = state_with_orientation(&dir, false);
        state
            .update_config(|config| {
                *config = customised();
                config.launch_on_login = !default_login();
            })
            .unwrap();
        let calls = RefCell::new(Vec::new());

        let txn = state.settings_transaction();
        txn.restore_defaults(&mut fake_login_item(&calls, &[]))
            .unwrap();
        let restored = txn
            .undo_restore_defaults(&mut fake_login_item(&calls, &[]))
            .unwrap()
            .expect("nothing changed since the restore");

        assert_eq!(*calls.borrow(), vec![default_login(), !default_login()]);
        assert_eq!(restored.launch_on_login, !default_login());
        assert_eq!(restored.gaps.window, 12.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A second window's write waits for the first window's whole
    /// transaction, so it can neither slip in between a read and the save
    /// built on it nor be overwritten by it.
    #[test]
    fn a_write_from_another_window_waits_for_the_transaction() {
        let dir = reset_test_dir(line!());
        let state = Arc::new(state_with_orientation(&dir, false));
        let finished = Arc::new(AtomicBool::new(false));

        let txn = state.settings_transaction();
        let other = {
            let state = Arc::clone(&state);
            let finished = Arc::clone(&finished);
            std::thread::spawn(move || {
                state
                    .update_config(|config| config.gaps.window = 7.0)
                    .unwrap();
                finished.store(true, Ordering::SeqCst);
            })
        };
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            !finished.load(Ordering::SeqCst),
            "the other write must wait for the open transaction"
        );
        txn.update_config(|config| config.gaps.window = 3.0)
            .unwrap();
        assert_eq!(txn.config().gaps.window, 3.0);
        drop(txn);

        other.join().unwrap();
        assert!(finished.load(Ordering::SeqCst));
        assert_eq!(state.config().gaps.window, 7.0, "the later write wins");
        assert_eq!(
            crate::config_store::load_from_dir(&dir).config.gaps.window,
            7.0
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Recording the orientation commits like any other write, but is not a
    /// settings change, so it must not cost the user a pending undo.
    #[test]
    fn claiming_the_orientation_keeps_the_undo() {
        let dir = reset_test_dir(line!());
        let state = state_with_orientation(&dir, true);
        state
            .update_config(|config| *config = customised())
            .unwrap();
        state.reset_to_defaults(default_login()).unwrap();

        let txn = state.settings_transaction();
        let before = txn.revision();
        assert!(txn.take_orientation());
        assert_eq!(txn.revision(), before + 1);
        drop(txn);

        assert_eq!(state.reset_undo_launch_on_login(), Some(false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    struct SequencedHotkeyBackend {
        results: VecDeque<tile_platform::Result<HotkeyApplyReport>>,
    }

    impl HotkeyBackend for SequencedHotkeyBackend {
        fn apply(
            &mut self,
            _bindings: &[HotkeyBinding],
            _compose_modifiers: Option<Modifiers>,
        ) -> tile_platform::Result<HotkeyApplyReport> {
            self.results
                .pop_front()
                .expect("unexpected extra hotkey apply")
        }

        fn shutdown(&mut self) {}
    }

    #[test]
    fn failed_reapply_preserves_the_last_confirmed_hotkey_report() {
        let binding = HotkeyBinding {
            hotkey: Hotkey::new(Modifiers::META, KeyCode::Left),
            action: WindowAction::LeftHalf,
            repeat: false,
        };
        let report = HotkeyApplyReport {
            bindings: vec![tile_platform::HotkeyBindingStatus {
                binding,
                route: tile_platform::HotkeyRoute::Registered,
                reason: None,
            }],
            hook_installed: false,
            hook_unavailable: false,
            warning: None,
            revision: 1,
        };
        let state = AppState::new(
            Box::new(InertWindowBackend),
            Box::new(SequencedHotkeyBackend {
                results: VecDeque::from([
                    Ok(report.clone()),
                    Err(PlatformError::os("hotkey apply", "simulated failure")),
                    Err(PlatformError::HotkeyStateUnknown(
                        "simulated uncertain ownership".into(),
                    )),
                ]),
            }),
            Config::default(),
            BuildKind::Development,
            None,
            false,
        );

        let first = state.apply_hotkeys();
        assert_eq!(first.report, Some(report.clone()));
        assert_eq!(first.apply_error, None);

        let second = state.apply_hotkeys();
        assert_eq!(second.report, Some(report));
        assert!(second
            .apply_error
            .as_deref()
            .is_some_and(|error| error.contains("simulated failure")));

        let permission_error = PlatformError::PermissionDenied("elevated target".into());
        assert!(is_permission_denied(&permission_error));
        assert_eq!(state.hotkey_status(), second);

        let unknown = state.apply_hotkeys();
        assert_eq!(unknown.report, None);
        assert!(unknown
            .apply_error
            .as_deref()
            .is_some_and(|error| error.contains("uncertain ownership")));
    }

    fn report(revision: u64, hook_unavailable: bool) -> HotkeyApplyReport {
        HotkeyApplyReport {
            bindings: Vec::new(),
            hook_installed: true,
            hook_unavailable,
            warning: None,
            revision,
        }
    }

    fn sequenced_state(results: Vec<tile_platform::Result<HotkeyApplyReport>>) -> AppState {
        AppState::new(
            Box::new(InertWindowBackend),
            Box::new(SequencedHotkeyBackend {
                results: results.into(),
            }),
            Config::default(),
            BuildKind::Development,
            None,
            false,
        )
    }

    #[test]
    fn published_hotkey_status_replaces_an_older_report_and_notifies() {
        let state = sequenced_state(vec![Ok(report(1, false))]);
        let notified = std::sync::Arc::new(AtomicUsize::new(0));
        let counter = std::sync::Arc::clone(&notified);
        state.set_hotkey_status_notifier(Box::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }));

        state.apply_hotkeys();
        assert_eq!(notified.load(Ordering::SeqCst), 1);

        assert!(state.record_published_hotkeys(report(2, true)));
        assert_eq!(state.hotkey_status().report, Some(report(2, true)));

        assert!(state.record_published_hotkeys(report(3, false)));
        assert_eq!(state.hotkey_status().report, Some(report(3, false)));
    }

    #[test]
    fn a_stale_report_never_replaces_a_newer_one() {
        // Recovery published revision 3 before the reply to the apply that
        // produced revision 2 was recorded.
        let state = sequenced_state(vec![Ok(report(2, false))]);
        assert!(state.record_published_hotkeys(report(3, true)));

        let applied = state.apply_hotkeys();
        assert_eq!(applied.report, Some(report(3, true)));
        assert_eq!(applied.apply_error, None);

        assert!(!state.record_published_hotkeys(report(1, false)));
        assert_eq!(state.hotkey_status().report, Some(report(3, true)));
    }

    #[test]
    fn rapid_queued_up_up_and_left_up_coalesce_without_losing_composition_or_history() {
        let original = Rect::new(100.0, 100.0, 400.0, 300.0);

        // Unanimated rapid Up, Up (same hold): lands at Center ⅔ in a single OS move
        // while preserving the pre-Tile floating frame for Restore.
        let backend = FakeBackend::new();
        let mut engine = Engine::default();
        let mut queue =
            VecDeque::from([ActionRequest::from_hotkey(WindowAction::Maximize, Some(1))]);
        let mut seen = Vec::new();
        apply_coalesced(
            &backend,
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
            &mut || queue.pop_front(),
            &mut |r| seen.push((r.target, r.outcome)),
        )
        .unwrap();
        assert_eq!(backend.frames.borrow().len(), 1);
        assert_eq!(backend.last_frame(), Rect::new(320.0, 0.0, 1280.0, 1080.0));
        assert_eq!(engine.history.peek(1), Some(original));
        assert_eq!(
            seen,
            vec![
                (WindowAction::Maximize.into(), ActionOutcome::Moved),
                (WindowAction::CenterHalf.into(), ActionOutcome::Moved),
            ]
        );
        apply_once(&backend, &mut engine, WindowAction::Restore, &mut |_| {}).unwrap();
        assert_eq!(backend.last_frame(), original);

        // Unanimated rapid Left, Up (same hold): lands at TopLeft in a single OS move
        // without executing intermediate LeftHalf, preserving original frame.
        let backend = FakeBackend::new();
        let mut engine = Engine::default();
        let mut queue =
            VecDeque::from([ActionRequest::from_hotkey(WindowAction::Maximize, Some(2))]);
        apply_coalesced(
            &backend,
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::LeftHalf, Some(2)),
            &mut || queue.pop_front(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(backend.frames.borrow().len(), 1);
        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 1280.0, 540.0));
        assert_eq!(engine.history.peek(1), Some(original));

        // Unanimated rapid Left, Up, Up, Up (Knob 3): lands at Center ⅔ in 1 OS move.
        let backend = FakeBackend::new();
        let mut engine = Engine::default();
        let mut queue = VecDeque::from([
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(3)),
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(3)),
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(3)),
        ]);
        apply_coalesced(
            &backend,
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::LeftHalf, Some(3)),
            &mut || queue.pop_front(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(backend.frames.borrow().len(), 1);
        assert_eq!(backend.last_frame(), Rect::new(320.0, 0.0, 1280.0, 1080.0));
        assert_eq!(engine.history.peek(1), Some(original));
    }

    #[test]
    fn rapid_queued_burst_in_animated_mode_skips_obsolete_flight_and_keeps_original() {
        let original = Rect::new(100.0, 100.0, 400.0, 300.0);

        // Rapid Up, Up, Up already queued: animates straight to Center ½ without
        // ever animating toward Maximize (width 1920) or Center ⅔ (width 1280).
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();
        let mut queue = VecDeque::from([
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
        ]);
        animated_pipeline(
            &backend,
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
            animation_config(),
            &mut FixedPacer,
            &mut || queue.pop_front(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(backend.last_frame(), Rect::new(480.0, 0.0, 960.0, 1080.0));
        assert!(
            backend.frames.borrow().iter().all(|f| f.width <= 960.5),
            "animation must not detour toward Maximize (1920) or Center ⅔ (1280)"
        );
        assert_eq!(engine.history.peek(1), Some(original));

        // Rapid Left, Up already queued: animates straight to TopLeft without
        // detouring to full-height LeftHalf (height 1080).
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();
        let mut queue =
            VecDeque::from([ActionRequest::from_hotkey(WindowAction::Maximize, Some(2))]);
        animated_pipeline(
            &backend,
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::LeftHalf, Some(2)),
            animation_config(),
            &mut FixedPacer,
            &mut || queue.pop_front(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 1280.0, 540.0));
        assert!(
            backend.frames.borrow().iter().all(|f| f.height <= 540.5),
            "animation must not detour toward full-height LeftHalf"
        );
        assert_eq!(engine.history.peek(1), Some(original));
    }

    #[test]
    fn coalesced_burst_flushes_earlier_move_on_noop_and_rolls_back_on_error() {
        // Left -> Center -> Center (NoOp in DoNothing mode) must still apply Center once.
        let backend = FakeBackend::new();
        let mut engine = Engine::new(Config {
            subsequent_execution_mode: tile_core::SubsequentExecutionMode::DoNothing,
            ..Default::default()
        });
        let mut queue = VecDeque::from([
            ActionRequest::from(WindowAction::CenterHalf),
            ActionRequest::from(WindowAction::CenterHalf),
        ]);
        apply_coalesced(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            &mut || queue.pop_front(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(backend.frames.borrow().len(), 1);
        assert_eq!(backend.last_frame(), Rect::new(480.0, 0.0, 960.0, 1080.0));

        // OS error on final apply must roll back tentative history so Restore stays empty.
        let failing = FakeBackend::new();
        *failing.fail_set_frame_on_call.borrow_mut() = Some(1);
        let mut engine = Engine::default();
        let mut queue =
            VecDeque::from([ActionRequest::from_hotkey(WindowAction::Maximize, Some(1))]);
        assert!(apply_coalesced(
            &failing,
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
            &mut || queue.pop_front(),
            &mut |_| {},
        )
        .is_err());
        assert_eq!(engine.history.peek(1), None);
    }

    #[test]
    fn focus_switch_mid_hold_in_pipeline_resets_composition_to_fresh_maximize() {
        let backend = FakeBackend::new();
        let mut engine = Engine::default();

        // Tap 1 on Window 1 (hold 5): Maximizes Window 1.
        apply_once(
            &backend,
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(5)),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 1920.0, 1080.0));

        // Focus changes to Window 2 while the Base modifier stays held (same hold 5).
        *backend.focused_id.borrow_mut() = 2;
        backend.frames.borrow_mut().clear();

        // Tap 2 on Window 2 (hold 5) MUST execute plain Maximize, NOT Center ½.
        let mut targets = Vec::new();
        apply_once(
            &backend,
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(5)),
            &mut |r| targets.push(r.target),
        )
        .unwrap();
        assert_eq!(targets, vec![WindowAction::Maximize.into()]);
        assert_eq!(backend.last_frame(), Rect::new(0.0, 0.0, 1920.0, 1080.0));
    }

    #[test]
    fn mid_burst_query_error_after_restore_preserves_history_in_instant_and_animated_modes() {
        let original = Rect::new(100.0, 100.0, 400.0, 300.0);

        // Instant mode: window is tiled at Left ½ with saved Restore history.
        // A burst stages Restore (tentatively forgetting history) then fails
        // focused_window() on the next queued press -> history must roll back.
        let backend = FakeBackend::new();
        let mut engine = Engine::default();
        apply_once(&backend, &mut engine, WindowAction::LeftHalf, &mut |_| {}).unwrap();
        assert_eq!(engine.history.peek(1), Some(original));
        let frames_before = backend.frames.borrow().len();

        // Call 1 already ran during LeftHalf; call 2 serves Restore, call 3 fails.
        *backend.fail_focused_on_call.borrow_mut() = Some(3);
        let mut queue = VecDeque::from([ActionRequest::from(WindowAction::Maximize)]);
        assert!(apply_coalesced(
            &backend,
            &mut engine,
            WindowAction::Restore,
            &mut || queue.pop_front(),
            &mut |_| {},
        )
        .is_err());
        assert_eq!(backend.frames.borrow().len(), frames_before);
        assert_eq!(
            engine.history.peek(1),
            Some(original),
            "failed mid-burst query must not erase Restore history"
        );

        // Animated mode: Window 1 is animating toward Left ½ (original saved).
        // Mid-flight, a burst stages Restore then fails focused_window() on the
        // next queued press. Landing the stranded Left ½ flight must keep the
        // pre-Tile original frame rather than overwriting it with Left ½.
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();
        let mut frame = 0usize;
        let mut retarget_burst = VecDeque::from([
            ActionRequest::from(WindowAction::Restore),
            ActionRequest::from(WindowAction::Maximize),
        ]);
        // Call 1 starts LeftHalf; call 2 serves mid-flight Restore; call 3 fails Maximize.
        *backend.fail_focused_on_call.borrow_mut() = Some(3);
        assert!(animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || {
                if frame < 2 {
                    frame += 1;
                    if frame == 2 {
                        return retarget_burst.pop_front();
                    }
                    return None;
                }
                retarget_burst.pop_front()
            },
            &mut |_| {},
        )
        .is_err());
        assert_eq!(
            engine.history.peek(1),
            Some(original),
            "stranded flight landing after mid-burst error must preserve original frame"
        );
    }

    #[test]
    fn failed_land_on_window_switch_rolls_back_staged_second_window() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();

        // Window 1 starts animating toward Left ½; on frame 2 focus switches to
        // Window 2 with Maximize while landing Window 1 fails. Window 2 must not
        // keep a tentative history entry.
        let mut frame = 0usize;
        let focused_id = &backend.focused_id;
        let fail_set = &backend.fail_set_frame_on_call;
        let set_calls = &backend.set_frame_calls;
        let mut observed = Vec::new();
        assert!(animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || {
                frame += 1;
                if frame == 2 {
                    *focused_id.borrow_mut() = 2;
                    // Next set_window_frame call is `land(Window 1)`.
                    *fail_set.borrow_mut() = Some(*set_calls.borrow() + 1);
                    Some(ActionRequest::from(WindowAction::Maximize))
                } else {
                    None
                }
            },
            &mut |r| observed.push((r.target, r.outcome)),
        )
        .is_err());
        assert_eq!(
            engine.history.peek(2),
            None,
            "Window 2 history must be rolled back when landing Window 1 fails"
        );
        assert!(
            !observed
                .iter()
                .any(|(t, o)| *t == WindowAction::Maximize.into() && *o == ActionOutcome::Moved),
            "Window 2 must not be reported as moved when activation failed"
        );
    }

    #[test]
    fn window_switch_round_trip_in_animated_burst_uses_landed_frame() {
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();

        // Window 1 starts animating toward Left ⅔; mid-flight a queued burst
        // retargets Window 1 to Right ⅔, switches to Window 2 (Maximize —
        // landing Window 1 at Right ⅔ and clearing the flight), then switches
        // back to Window 1 (RightHalf). Window 1 must cycle to Right ½ rather
        // than reusing the stale Left ⅔ in-flight frame.
        let mut frame = 0usize;
        let focused_id = &backend.focused_id;
        let mut burst: VecDeque<(WindowId, ActionRequest)> = VecDeque::from([
            (1, ActionRequest::from(WindowAction::RightHalf)),
            (2, ActionRequest::from(WindowAction::Maximize)),
            (1, ActionRequest::from(WindowAction::RightHalf)),
        ]);

        animated_pipeline(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || {
                if frame < 2 {
                    frame += 1;
                    if frame < 2 {
                        return None;
                    }
                }
                let (id, req) = burst.pop_front()?;
                *focused_id.borrow_mut() = id;
                Some(req)
            },
            &mut |_| {},
        )
        .unwrap();

        assert_eq!(
            backend.window_frames.borrow().get(&2).copied(),
            Some(Rect::new(0.0, 0.0, 1920.0, 1080.0)),
            "Window 2 must have landed at Maximize"
        );
        assert_eq!(
            backend.window_frames.borrow().get(&1).copied(),
            Some(Rect::new(960.0, 0.0, 960.0, 1080.0)),
            "Window 1 must advance from landed Right ⅔ to Right ½"
        );
    }

    struct TraceTestBackend {
        focused: Mutex<tile_platform::Result<Option<WindowSnapshot>>>,
        screens: Vec<Screen>,
        clamp_min_width: f64,
        set_error: Mutex<Option<PlatformError>>,
        always_deny_set: AtomicBool,
    }

    impl TraceTestBackend {
        fn new(clamp_min_width: f64) -> Self {
            Self {
                focused: Mutex::new(Ok(Some(WindowSnapshot {
                    id: 1,
                    frame: Rect::new(100.0, 100.0, 600.0, 400.0),
                }))),
                screens: vec![Screen {
                    id: "main".into(),
                    frame: Rect::new(0.0, 0.0, 1920.0, 1080.0),
                    work_area: Rect::new(0.0, 0.0, 1920.0, 1080.0),
                    scale_factor: 1.0,
                    is_primary: true,
                    refresh_rate_hz: Some(60),
                }],
                clamp_min_width,
                set_error: Mutex::new(None),
                always_deny_set: AtomicBool::new(false),
            }
        }
    }

    impl WindowBackend for TraceTestBackend {
        fn focused_window(&self) -> tile_platform::Result<Option<WindowSnapshot>> {
            match &*self.focused.lock().unwrap() {
                Ok(w) => Ok(w.clone()),
                Err(PlatformError::PermissionDenied(m)) => {
                    Err(PlatformError::PermissionDenied(m.clone()))
                }
                Err(_) => Err(PlatformError::os("focused", "test")),
            }
        }

        fn screens(&self) -> tile_platform::Result<Vec<Screen>> {
            Ok(self.screens.clone())
        }

        fn set_window_frame(&self, id: WindowId, target: Rect) -> tile_platform::Result<Rect> {
            if self.always_deny_set.load(Ordering::Relaxed) {
                return Err(PlatformError::PermissionDenied("revoked mid-flight".into()));
            }
            if let Some(err) = self.set_error.lock().unwrap().take() {
                return Err(err);
            }
            let actual = Rect::new(
                target.x,
                target.y,
                target.width.max(self.clamp_min_width),
                target.height,
            );
            *self.focused.lock().unwrap() = Ok(Some(WindowSnapshot { id, frame: actual }));
            Ok(actual)
        }

        fn permission_status(&self, _prompt: bool) -> tile_platform::Result<PermissionStatus> {
            Ok(PermissionStatus::NotRequired)
        }
    }

    #[test]
    fn action_ring_buffer_records_outcomes_clamping_and_caps_at_sixteen() {
        let mut config = Config::default();
        config.animation.enabled = false;
        config.subsequent_execution_mode = tile_core::SubsequentExecutionMode::DoNothing;
        let backend = TraceTestBackend::new(1400.0);
        let state = AppState::new(
            Box::new(backend),
            Box::new(SequencedHotkeyBackend {
                results: VecDeque::new(),
            }),
            config,
            BuildKind::Development,
            None,
            false,
        );

        // 1. Restore with no history -> NoOp(NoHistory)
        state.perform_action(WindowAction::Restore).unwrap();
        // 2. LeftHalf (plans 960 wide, clamped to 1400) -> Moved with ClampInfo
        state.perform_action(WindowAction::LeftHalf).unwrap();
        // 3. Maximize (plans 1920 wide, unclamped) -> Moved without clamping
        state.perform_action(WindowAction::Maximize).unwrap();
        // 4. Maximize again -> NoOp(AlreadyInPosition)
        state.perform_action(WindowAction::Maximize).unwrap();

        let entries = state.recent_actions();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].target, WindowAction::Restore.into());
        assert_eq!(
            entries[0].outcome,
            ActionTraceOutcome::NoOp(NoOpReason::NoHistory)
        );
        assert_eq!(entries[1].target, WindowAction::LeftHalf.into());
        match entries[1].outcome {
            ActionTraceOutcome::Moved {
                screen: Some(0),
                clamped: Some(clamp),
            } => {
                assert_eq!(clamp.planned.width, 960.0);
                assert_eq!(clamp.actual.width, 1400.0);
            }
            other => panic!("expected clamped moved entry, got {other:?}"),
        }
        assert_eq!(
            entries[2].outcome,
            ActionTraceOutcome::Moved {
                screen: Some(0),
                clamped: None,
            }
        );
        assert_eq!(
            entries[3].outcome,
            ActionTraceOutcome::NoOp(NoOpReason::AlreadyInPosition)
        );

        // Fill past capacity (16) and confirm oldest entries are evicted.
        for _ in 0..20 {
            state.perform_action(WindowAction::Maximize).unwrap();
        }
        let capped = state.recent_actions();
        assert_eq!(capped.len(), ACTION_TRACE_CAPACITY);
        assert!(capped
            .iter()
            .all(|entry| entry.target == WindowAction::Maximize.into()));
    }

    #[test]
    fn action_ring_buffer_records_no_window_permission_denied_and_animated_clamp() {
        // NoWindow + PermissionDenied
        let backend = TraceTestBackend::new(0.0);
        *backend.focused.lock().unwrap() = Ok(None);
        let mut config = Config::default();
        config.animation.enabled = false;
        let state = AppState::new(
            Box::new(backend),
            Box::new(SequencedHotkeyBackend {
                results: VecDeque::new(),
            }),
            config.clone(),
            BuildKind::Development,
            None,
            false,
        );
        state.perform_action(WindowAction::LeftHalf).unwrap();

        let denied_backend = TraceTestBackend::new(0.0);
        *denied_backend.focused.lock().unwrap() =
            Err(PlatformError::PermissionDenied("ax denied".into()));
        let denied_state = AppState::new(
            Box::new(denied_backend),
            Box::new(SequencedHotkeyBackend {
                results: VecDeque::new(),
            }),
            config,
            BuildKind::Development,
            None,
            false,
        );
        assert!(denied_state
            .perform_action(WindowAction::RightHalf)
            .is_err());

        assert_eq!(state.recent_actions().len(), 1);
        assert_eq!(
            state.recent_actions()[0].outcome,
            ActionTraceOutcome::NoWindow
        );
        assert_eq!(denied_state.recent_actions().len(), 1);
        assert_eq!(
            denied_state.recent_actions()[0].target,
            WindowAction::RightHalf.into()
        );
        assert_eq!(
            denied_state.recent_actions()[0].outcome,
            ActionTraceOutcome::PermissionDenied
        );

        // Animated clamping recorded on settle via animated_pipeline_traced.
        // With default CycleSizes ([2/3, 1/2, 1/3]), LeftHalf plans 2/3 (1280)
        // and the backend clamps it to 1400.
        let clamping_backend = TraceTestBackend::new(1400.0);
        let mut engine = engine_with_animation();
        let req = ActionRequest::from(WindowAction::LeftHalf);
        let mut trace = TraceCollector::default();
        animated_pipeline_traced(
            &clamping_backend,
            &mut engine,
            req,
            animation_config(),
            &mut FixedPacer,
            &mut || None,
            &mut |_| {},
            &mut trace,
        )
        .unwrap();
        assert_eq!(trace.entries.len(), 1);
        assert!(matches!(
            trace.entries[0].outcome,
            ActionTraceOutcome::Moved {
                screen: Some(0),
                clamped: Some(ClampInfo { planned, actual }),
            } if planned.width == 1280.0 && actual.width == 1400.0
        ));
    }

    #[test]
    fn failed_coalesced_burst_and_mid_flight_errors_attribute_every_action_accurately() {
        // 1. Coalesced Left -> Right burst whose final apply fails with PermissionDenied
        // must record BOTH consumed actions as PermissionDenied.
        let backend = TraceTestBackend::new(0.0);
        *backend.set_error.lock().unwrap() =
            Some(PlatformError::PermissionDenied("elevated".into()));
        let mut engine = Engine::default();
        let mut queue = VecDeque::from([ActionRequest::from(WindowAction::RightHalf)]);
        let mut trace = TraceCollector::default();
        assert!(apply_coalesced_traced(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            &mut || queue.pop_front(),
            &mut |_| {},
            &mut trace,
        )
        .is_err());
        let summary: Vec<_> = trace
            .entries
            .iter()
            .map(|e| (e.target, e.outcome))
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    WindowAction::LeftHalf.into(),
                    ActionTraceOutcome::PermissionDenied
                ),
                (
                    WindowAction::RightHalf.into(),
                    ActionTraceOutcome::PermissionDenied
                ),
            ]
        );

        // 2. Existing Left flight + mid-flight Right whose focused_window fails,
        // while cleanup landing of Left succeeds: both Right's error and Left's
        // successful landing are recorded.
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();
        let mut frame = 0usize;
        // Call 1 starts LeftHalf; call 2 fails mid-flight RightHalf query.
        *backend.fail_focused_on_call.borrow_mut() = Some(2);
        let mut trace = TraceCollector::default();
        assert!(animated_pipeline_traced(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || {
                frame += 1;
                if frame == 2 {
                    Some(ActionRequest::from(WindowAction::RightHalf))
                } else {
                    None
                }
            },
            &mut |_| {},
            &mut trace,
        )
        .is_err());
        let summary: Vec<_> = trace
            .entries
            .iter()
            .map(|e| (e.target, e.outcome))
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    WindowAction::RightHalf.into(),
                    ActionTraceOutcome::PermissionDenied
                ),
                (
                    WindowAction::LeftHalf.into(),
                    ActionTraceOutcome::Moved {
                        screen: Some(0),
                        clamped: None,
                    }
                ),
            ]
        );

        // 3. Single display: Left starts animating, DisplayRight arrives mid-flight
        // (records NoOp(NoScreen)), then Left fails during pump + cleanup land
        // with PermissionDenied. DisplayRight must NOT be double-recorded, and
        // Left receives the PermissionDenied entry.
        let backend = TraceTestBackend::new(0.0);
        let mut engine = engine_with_animation();
        let mut frame = 0usize;
        let mut trace = TraceCollector::default();
        assert!(animated_pipeline_traced(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || {
                frame += 1;
                if frame == 2 {
                    Some(ActionRequest::from(WindowAction::DisplayRight))
                } else if frame == 3 {
                    backend.always_deny_set.store(true, Ordering::Relaxed);
                    None
                } else {
                    None
                }
            },
            &mut |_| {},
            &mut trace,
        )
        .is_err());
        let summary: Vec<_> = trace
            .entries
            .iter()
            .map(|e| (e.target, e.outcome))
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    WindowAction::DisplayRight.into(),
                    ActionTraceOutcome::NoOp(NoOpReason::NoScreen)
                ),
                (
                    WindowAction::LeftHalf.into(),
                    ActionTraceOutcome::PermissionDenied
                ),
            ]
        );

        // 4. Window 1 animating Left; focus switches to Window 2 with Maximize,
        // and landing Window 1 fails: failure is attributed to Left, not Maximize.
        let backend = FakeBackend::new();
        let mut engine = engine_with_animation();
        let mut frame = 0usize;
        let focused_id = &backend.focused_id;
        let fail_set = &backend.fail_set_frame_on_call;
        let set_calls = &backend.set_frame_calls;
        let mut trace = TraceCollector::default();
        assert!(animated_pipeline_traced(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            animation_config(),
            &mut FixedPacer,
            &mut || {
                frame += 1;
                if frame == 2 {
                    *focused_id.borrow_mut() = 2;
                    *fail_set.borrow_mut() = Some(*set_calls.borrow() + 1);
                    Some(ActionRequest::from(WindowAction::Maximize))
                } else {
                    None
                }
            },
            &mut |_| {},
            &mut trace,
        )
        .is_err());
        assert_eq!(trace.entries.len(), 1);
        assert_eq!(trace.entries[0].target, WindowAction::LeftHalf.into());
        assert_eq!(trace.entries[0].outcome, ActionTraceOutcome::Failed("os"));

        // 5. Single display: coalesced LeftHalf -> DisplayRight (staged as
        // NoOp(NoScreen)) where applying LeftHalf fails with PermissionDenied
        // must preserve DisplayRight as NoOp(NoScreen).
        let backend = TraceTestBackend::new(0.0);
        *backend.set_error.lock().unwrap() =
            Some(PlatformError::PermissionDenied("elevated".into()));
        let mut engine = Engine::default();
        let mut queue = VecDeque::from([ActionRequest::from(WindowAction::DisplayRight)]);
        let mut trace = TraceCollector::default();
        assert!(apply_coalesced_traced(
            &backend,
            &mut engine,
            WindowAction::LeftHalf,
            &mut || queue.pop_front(),
            &mut |_| {},
            &mut trace,
        )
        .is_err());
        let summary: Vec<_> = trace
            .entries
            .iter()
            .map(|e| (e.target, e.outcome))
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    WindowAction::LeftHalf.into(),
                    ActionTraceOutcome::PermissionDenied
                ),
                (
                    WindowAction::DisplayRight.into(),
                    ActionTraceOutcome::NoOp(NoOpReason::NoScreen)
                ),
            ]
        );
    }

    #[test]
    fn initial_config_recovery_survives_banner_dismissal() {
        let recovery = config_store::ConfigRecovery {
            kind: config_store::RecoveryKind::PartialReset,
            reset_fields: vec!["gap".into()],
            schema_version: None,
            backup_path: Some(PathBuf::from("/tmp/config.corrupt.json")),
        };
        let state = AppState::new(
            Box::new(InertWindowBackend),
            Box::new(SequencedHotkeyBackend {
                results: VecDeque::new(),
            }),
            Config::default(),
            BuildKind::Development,
            None,
            false,
        )
        .with_config_recovery(Some(recovery.clone()));

        state.dismiss_config_recovery();
        assert_eq!(state.config_recovery(), None);
        assert_eq!(state.initial_config_recovery(), Some(recovery));
    }
}
