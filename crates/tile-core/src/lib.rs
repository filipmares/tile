//! `tile-core` — the platform-independent heart of Tile.
//!
//! This crate deliberately contains **no** platform code and no I/O beyond
//! JSON (de)serialization, so all of the interesting logic can be unit tested
//! on any host. Platform backends live in `tile-platform` and are driven
//! through the [`Engine`] in this crate.

pub mod action;
pub mod animation;
pub mod compose;
pub mod config;
pub mod geometry;
pub mod history;
pub mod hotkey;

pub use action::{
    ActionRequest, ActionTarget, Corner, ParseActionError, ShortcutGroup, VerticalCenterStep,
    WindowAction,
};
pub use animation::{AnimationParams, Animator};
pub use compose::CornerComposer;
pub use config::{
    AnimationConfig, Config, ConfigError, CycleSize, Gaps, LenientConfig, SharedEdges,
    SubsequentExecutionMode, BASE_MODIFIERS, CONFIG_FILE_NAME, CONFIG_SCHEMA_VERSION,
    DEFAULT_ANIMATION_FPS, DISPLAY_MODIFIERS, MAX_GAP,
};
pub use geometry::{Direction, Rect, Screen};
pub use history::{WindowHistory, WindowId};
pub use hotkey::{Hotkey, KeyCode, Modifiers, ParseHotkeyError};

/// A snapshot of the window an action is about to be applied to.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowSnapshot {
    pub id: WindowId,
    /// Current window frame, in the same top-left-origin space as [`Screen`].
    pub frame: Rect,
}

/// The outcome of asking the engine what to do about an action.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Move the window to this rectangle. `recenter` is true when the planned
    /// placement is a centered column that should be re-centered horizontally
    /// if the app clamps its width.
    Move {
        id: WindowId,
        target: Rect,
        recenter: bool,
    },
    /// Nothing to do — the window is already where it should be, or there is
    /// no history to restore.
    NoOp(NoOpReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoOpReason {
    AlreadyInPosition,
    NoHistory,
    NoScreen,
}

/// Pure decision layer: given the focused window, the available screens and
/// the user's configuration, decides where the window should go.
#[derive(Debug, Default)]
pub struct Engine {
    pub config: Config,
    pub history: WindowHistory,
    cycle: Option<CycleState>,
    composer: CornerComposer,
    /// Separate composer for empty-desk previews so previewing single-hold
    /// gestures never leaks state into a real window.
    preview_composer: CornerComposer,
    preview_center_step: usize,
}

/// Snapshot of one window's history and cycle state so a tentative commit in a
/// coalesced burst can be rolled back if the OS refuses to move the window.
#[derive(Debug, Clone)]
pub struct WindowRollback {
    id: WindowId,
    history_entry: history::SavedHistoryEntry,
    cycle: Option<CycleState>,
}

/// The last cycle step Tile applied. Cycling continues only while the window
/// is still where this says Tile left it.
#[derive(Debug, Clone, PartialEq)]
struct CycleState {
    window: WindowId,
    target: ActionTarget,
    /// The unclamped rectangle Tile asked for, so a clamped window still knows
    /// which cycle size it reached.
    planned: Rect,
    applied: Rect,
}

/// How far a window may sit from a computed rectangle and still count as being
/// in that position.
const POSITION_TOLERANCE: f64 = 1.0;

/// How far a window may drift from the rectangle Tile applied and still count
/// as untouched by the user.
const APPLIED_TOLERANCE: f64 = 2.0;

impl Engine {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            history: WindowHistory::new(),
            cycle: None,
            composer: CornerComposer::new(),
            preview_composer: CornerComposer::new(),
            preview_center_step: 0,
        }
    }

    /// Captures one window's history and cycle state before a tentative commit
    /// so [`Engine::restore_window`] can undo it if the OS move fails.
    pub fn snapshot_window(&self, id: WindowId) -> WindowRollback {
        WindowRollback {
            id,
            history_entry: self.history.snapshot(id),
            cycle: self.cycle.clone(),
        }
    }

    /// Restores a previously captured [`WindowRollback`] and clears any active
    /// hold composition.
    pub fn restore_window(&mut self, snapshot: WindowRollback) {
        self.history.restore(snapshot.id, snapshot.history_entry);
        self.cycle = snapshot.cycle;
        self.reset_composition();
    }

    /// Clears any in-progress single-hold composition (for example when focus
    /// is lost or shortcut settings change).
    pub fn reset_composition(&mut self) {
        self.composer.reset();
        self.preview_composer.reset();
        self.preview_center_step = 0;
    }

    /// Resolves single-hold composition for `request` against `window` and
    /// `screens`, advancing composition state.
    ///
    /// Requests carrying `hold: Some(_)` are fed through [`CornerComposer`]
    /// keyed on `window.id`, so a focus change mid-hold automatically starts a
    /// fresh sequence. Requests with `hold: None` (tray menu clicks,
    /// non-base-modifier hotkeys, or direct calls) clear composition and pass
    /// through unchanged.
    pub fn resolve_request(
        &mut self,
        request: ActionRequest,
        window: &WindowSnapshot,
        screens: &[Screen],
    ) -> ActionRequest {
        self.preview_composer.reset();
        self.preview_center_step = 0;
        if request.composed || request.vertical_center.is_some() {
            if request.hold.is_none() {
                self.composer.reset();
            }
            return request;
        }
        let Some(hold) = request.hold else {
            self.composer.reset();
            return request;
        };
        if self.config.compose_modifiers().is_none() {
            self.composer.reset();
            return ActionRequest {
                hold: None,
                ..request
            };
        }
        let Some(action) = request.target.as_action() else {
            self.composer.reset();
            return ActionRequest {
                hold: None,
                ..request
            };
        };
        let can_advance_center = action == WindowAction::Maximize
            && self.composer.is_at_vertical_center(hold, window.id)
            && Screen::best_match(screens, &window.frame)
                .is_some_and(|screen| self.next_vertical_center_rect(window, screen).is_some());
        self.composer
            .press_hold(action, Some(hold), window.id, can_advance_center)
    }

    /// Resolves single-hold composition when no movable window is focused, so
    /// empty-desk walkthrough previews follow the same corner and vertical
    /// center rules without leaking into real window composition.
    pub fn resolve_preview(&mut self, request: ActionRequest) -> ActionRequest {
        self.composer.reset();
        if request.composed || request.vertical_center.is_some() {
            if request.hold.is_none() {
                self.preview_composer.reset();
                self.preview_center_step = 0;
            }
            return request;
        }
        let Some(hold) = request.hold else {
            self.preview_composer.reset();
            self.preview_center_step = 0;
            return request;
        };
        if self.config.compose_modifiers().is_none() {
            self.preview_composer.reset();
            self.preview_center_step = 0;
            return ActionRequest {
                hold: None,
                ..request
            };
        }
        let Some(action) = request.target.as_action() else {
            self.preview_composer.reset();
            self.preview_center_step = 0;
            return ActionRequest {
                hold: None,
                ..request
            };
        };
        let can_advance_center = action == WindowAction::Maximize
            && self.preview_composer.is_at_vertical_center(hold, 0)
            && self.config.cycles_sizes()
            && self.preview_center_step + 1 < self.config.cycle_sizes().len();
        let resolved = self
            .preview_composer
            .press_hold(action, Some(hold), 0, can_advance_center);
        match resolved.vertical_center {
            Some(VerticalCenterStep::Start) => self.preview_center_step = 0,
            Some(VerticalCenterStep::Next) => self.preview_center_step += 1,
            None => self.preview_center_step = 0,
        }
        resolved
    }

    /// Computes the [`Plan`] for applying `action` to `window`.
    pub fn plan(
        &self,
        action: impl Into<ActionTarget>,
        window: &WindowSnapshot,
        screens: &[Screen],
    ) -> Plan {
        self.plan_target(action.into(), window, screens)
    }

    /// Plans a request as it arrived from a hotkey or the tray menu.
    pub fn plan_request(
        &self,
        request: ActionRequest,
        window: &WindowSnapshot,
        screens: &[Screen],
    ) -> Plan {
        if let Some(step) = request.vertical_center {
            return self.plan_vertical_center(step, window, screens);
        }
        if request.composed {
            if let Some(plan) = self.plan_composed(request.target, window, screens) {
                return plan;
            }
        }
        self.plan_target(request.target, window, screens)
    }

    /// Plans a vertical-center step (`CenterHalf` entered via `Base: ↑, ↑`).
    fn plan_vertical_center(
        &self,
        step: VerticalCenterStep,
        window: &WindowSnapshot,
        screens: &[Screen],
    ) -> Plan {
        let Some(screen) = Screen::best_match(screens, &window.frame) else {
            return Plan::NoOp(NoOpReason::NoScreen);
        };
        let rect = match step {
            VerticalCenterStep::Start => self.vertical_center_start_rect(screen),
            VerticalCenterStep::Next => self.next_vertical_center_rect(window, screen),
        };
        let Some(target) = rect else {
            return Plan::NoOp(NoOpReason::AlreadyInPosition);
        };
        if target.approx_eq(&window.frame, POSITION_TOLERANCE) {
            Plan::NoOp(NoOpReason::AlreadyInPosition)
        } else {
            Plan::Move {
                id: window.id,
                target,
                recenter: true,
            }
        }
    }

    fn vertical_center_rects(&self, screen: &Screen) -> Vec<Rect> {
        if self.config.cycles_sizes() {
            self.config
                .cycle_sizes()
                .iter()
                .filter_map(|size| {
                    WindowAction::CenterHalf.cycle_rect(
                        screen.work_area,
                        &self.config.gaps,
                        screen.is_primary,
                        size.fraction(),
                    )
                })
                .collect()
        } else {
            WindowAction::CenterHalf
                .target_rect(screen.work_area, &self.config.gaps, screen.is_primary)
                .into_iter()
                .collect()
        }
    }

    fn vertical_center_start_rect(&self, screen: &Screen) -> Option<Rect> {
        self.vertical_center_rects(screen).into_iter().next()
    }

    /// Next strictly-later distinct `CenterHalf` cycle rectangle on the
    /// vertical center axis without wrapping around `cycle_sizes`. Returns
    /// `None` once no later distinct size remains, signalling the composer to
    /// loop back to `Maximize`.
    fn next_vertical_center_rect(&self, window: &WindowSnapshot, screen: &Screen) -> Option<Rect> {
        if !self.config.cycles_sizes() {
            return None;
        }
        let rects = self.vertical_center_rects(screen);
        if rects.is_empty() {
            return None;
        }
        let current = self
            .active_cycle(ActionTarget::Action(WindowAction::CenterHalf), window)
            .and_then(|state| {
                rects
                    .iter()
                    .position(|r| r.approx_eq(&state.planned, APPLIED_TOLERANCE))
            })
            .or_else(|| {
                rects
                    .iter()
                    .position(|r| r.approx_eq(&window.frame, APPLIED_TOLERANCE))
            });
        let start = match current {
            Some(i) => i + 1,
            None => 0,
        };
        rects
            .get(start..)?
            .iter()
            .copied()
            .find(|r| !r.approx_eq(&window.frame, APPLIED_TOLERANCE))
    }

    /// A vertical step composed on a side (`Top ↔ Full ↔ Bottom`), keeping the
    /// width the window already has on that side.
    fn plan_composed(
        &self,
        target: ActionTarget,
        window: &WindowSnapshot,
        screens: &[Screen],
    ) -> Option<Plan> {
        let side = target.composition_side()?;
        let Some(screen) = Screen::best_match(screens, &window.frame) else {
            return Some(Plan::NoOp(NoOpReason::NoScreen));
        };
        let fallback = if self.config.cycles_sizes() {
            self.config
                .cycle_sizes()
                .first()
                .map_or(0.5, |size| size.fraction())
        } else {
            0.5
        };
        let source_frame = self.planned_frame(window);
        let fraction = self
            .side_width(side, source_frame, screen)
            .unwrap_or(fallback);
        let rect = target.cycle_rect(
            screen.work_area,
            &self.config.gaps,
            screen.is_primary,
            fraction,
        )?;
        Some(if rect.approx_eq(&window.frame, POSITION_TOLERANCE) {
            Plan::NoOp(NoOpReason::AlreadyInPosition)
        } else {
            Plan::Move {
                id: window.id,
                target: rect,
                recenter: false,
            }
        })
    }

    /// The width fraction `frame` occupies on `side`, recognised as the
    /// full-height side or either of its corners at a half or any configured
    /// cycle size.
    fn side_width(&self, side: WindowAction, frame: Rect, screen: &Screen) -> Option<f64> {
        let (top, bottom) = match side {
            WindowAction::LeftHalf => (Corner::TopLeft, Corner::BottomLeft),
            WindowAction::RightHalf => (Corner::TopRight, Corner::BottomRight),
            _ => return None,
        };
        let candidates = [
            ActionTarget::Action(side),
            ActionTarget::Corner(top),
            ActionTarget::Corner(bottom),
        ];
        std::iter::once(0.5)
            .chain(self.config.cycle_sizes().iter().map(|size| size.fraction()))
            .find(|&fraction| {
                candidates.into_iter().any(|candidate| {
                    candidate
                        .cycle_rect(
                            screen.work_area,
                            &self.config.gaps,
                            screen.is_primary,
                            fraction,
                        )
                        .is_some_and(|r| r.approx_eq(&frame, APPLIED_TOLERANCE))
                })
            })
    }

    fn plan_target(
        &self,
        target: ActionTarget,
        window: &WindowSnapshot,
        screens: &[Screen],
    ) -> Plan {
        if target.moves_display() {
            return self.plan_display_move(target, window, screens);
        }

        if target.uses_history() {
            return match self.history.peek(window.id) {
                Some(rect) => Plan::Move {
                    id: window.id,
                    target: rect,
                    recenter: false,
                },
                None => Plan::NoOp(NoOpReason::NoHistory),
            };
        }

        let Some(screen) = Screen::best_match(screens, &window.frame) else {
            return Plan::NoOp(NoOpReason::NoScreen);
        };

        let cycles = target.cycles() && self.config.cycles_sizes();
        let first_rect = if cycles {
            self.config.cycle_sizes().first().and_then(|size| {
                target.cycle_rect(
                    screen.work_area,
                    &self.config.gaps,
                    screen.is_primary,
                    size.fraction(),
                )
            })
        } else {
            None
        };
        let Some(rect) = first_rect
            .or_else(|| target.target_rect(screen.work_area, &self.config.gaps, screen.is_primary))
        else {
            return Plan::NoOp(NoOpReason::NoHistory);
        };

        let recenter = target == ActionTarget::Action(WindowAction::CenterHalf);
        if !cycles {
            return if rect.approx_eq(&window.frame, POSITION_TOLERANCE) {
                Plan::NoOp(NoOpReason::AlreadyInPosition)
            } else {
                Plan::Move {
                    id: window.id,
                    target: rect,
                    recenter,
                }
            };
        }

        let continues = self.active_cycle(target, window).is_some()
            || rect.approx_eq(&window.frame, POSITION_TOLERANCE);

        if !continues {
            return Plan::Move {
                id: window.id,
                target: rect,
                recenter,
            };
        }

        match self.next_cycle_rect(target, window, screen) {
            Some(next) => Plan::Move {
                id: window.id,
                target: next,
                recenter,
            },
            None => Plan::NoOp(NoOpReason::AlreadyInPosition),
        }
    }

    /// Throws `window` to the display in the requested direction without
    /// wrapping, keeping its current tile slot when recognised or mapping
    /// proportionally otherwise.
    fn plan_display_move(
        &self,
        target: ActionTarget,
        window: &WindowSnapshot,
        screens: &[Screen],
    ) -> Plan {
        let Some(from) = Screen::best_match(screens, &window.frame) else {
            return Plan::NoOp(NoOpReason::NoScreen);
        };
        let Some(direction) = target.display_direction() else {
            return Plan::NoOp(NoOpReason::NoScreen);
        };
        let Some(dest) = Screen::in_direction(screens, from, direction) else {
            return Plan::NoOp(NoOpReason::NoScreen);
        };
        if dest.id == from.id {
            return Plan::NoOp(NoOpReason::AlreadyInPosition);
        }
        let source_frame = self.planned_frame(window);
        let (rect, recenter) = remap_slot(&self.config, source_frame, from, dest);
        if rect.approx_eq(&window.frame, POSITION_TOLERANCE) {
            Plan::NoOp(NoOpReason::AlreadyInPosition)
        } else {
            Plan::Move {
                id: window.id,
                target: rect,
                recenter,
            }
        }
    }

    /// Recovers the unclamped planned frame for `window` when the last cycle
    /// step is still intact, so clamped windows keep their intended slot.
    fn planned_frame(&self, window: &WindowSnapshot) -> Rect {
        self.cycle
            .as_ref()
            .filter(|state| {
                state.window == window.id
                    && state.applied.approx_eq(&window.frame, APPLIED_TOLERANCE)
            })
            .map_or(window.frame, |state| state.planned)
    }

    fn active_cycle(&self, target: ActionTarget, window: &WindowSnapshot) -> Option<&CycleState> {
        self.cycle.as_ref().filter(|state| {
            state.window == window.id
                && state.target == target
                && state.applied.approx_eq(&window.frame, APPLIED_TOLERANCE)
        })
    }

    fn next_cycle_rect(
        &self,
        target: ActionTarget,
        window: &WindowSnapshot,
        screen: &Screen,
    ) -> Option<Rect> {
        let rects: Vec<Rect> = self
            .config
            .cycle_sizes()
            .iter()
            .filter_map(|size| {
                target.cycle_rect(
                    screen.work_area,
                    &self.config.gaps,
                    screen.is_primary,
                    size.fraction(),
                )
            })
            .collect();
        if rects.is_empty() {
            return None;
        }

        let len = rects.len();
        let current = self
            .active_cycle(target, window)
            .and_then(|state| {
                rects
                    .iter()
                    .position(|r| r.approx_eq(&state.planned, APPLIED_TOLERANCE))
            })
            .or_else(|| {
                rects
                    .iter()
                    .position(|r| r.approx_eq(&window.frame, APPLIED_TOLERANCE))
            });
        let (start, count) = match current {
            Some(i) => (i + 1, len.saturating_sub(1)),
            None => (0, len),
        };
        (0..count)
            .map(|offset| rects[(start + offset) % len])
            .find(|r| !r.approx_eq(&window.frame, APPLIED_TOLERANCE))
    }

    /// Records a successful move so that `Restore` can undo it and repeat
    /// presses know which cycle step was reached even when the app clamped the
    /// window's size.
    pub fn commit(
        &mut self,
        target: impl Into<ActionTarget>,
        window: &WindowSnapshot,
        planned: Rect,
        applied: Rect,
    ) {
        let target = target.into();
        if target.uses_history() {
            self.history.forget(window.id);
            self.cycle = None;
        } else if target.moves_display() {
            self.history.record(window.id, window.frame, applied);
            self.cycle = None;
        } else {
            self.history.record(window.id, window.frame, applied);
            self.cycle = if target.cycles() {
                Some(CycleState {
                    window: window.id,
                    target,
                    planned,
                    applied,
                })
            } else {
                None
            };
        }
    }
}

/// All placement targets whose cycled slots should be recognised when throwing
/// a window across displays.
const SLOT_TARGETS: [ActionTarget; 7] = [
    ActionTarget::Action(WindowAction::LeftHalf),
    ActionTarget::Action(WindowAction::RightHalf),
    ActionTarget::Action(WindowAction::CenterHalf),
    ActionTarget::Corner(Corner::TopLeft),
    ActionTarget::Corner(Corner::TopRight),
    ActionTarget::Corner(Corner::BottomLeft),
    ActionTarget::Corner(Corner::BottomRight),
];

/// Rebuilds `frame` on `dest`, preferring a recognised tile slot so a left
/// third or corner stays in that slot when the two work areas differ. Also
/// reports whether the matched slot is a centered column that should be
/// re-centered if the app clamps its width.
fn remap_slot(config: &Config, frame: Rect, from: &Screen, dest: &Screen) -> (Rect, bool) {
    for target in SLOT_TARGETS {
        for size in CycleSize::ALL {
            let Some(src) = target.cycle_rect(
                from.work_area,
                &config.gaps,
                from.is_primary,
                size.fraction(),
            ) else {
                continue;
            };
            if !src.approx_eq(&frame, POSITION_TOLERANCE) {
                continue;
            }
            if let Some(dst) = target.cycle_rect(
                dest.work_area,
                &config.gaps,
                dest.is_primary,
                size.fraction(),
            ) {
                return (
                    dst,
                    target == ActionTarget::Action(WindowAction::CenterHalf),
                );
            }
        }
    }
    if let Some(src) =
        WindowAction::Maximize.target_rect(from.work_area, &config.gaps, from.is_primary)
    {
        if src.approx_eq(&frame, POSITION_TOLERANCE) {
            if let Some(dst) =
                WindowAction::Maximize.target_rect(dest.work_area, &config.gaps, dest.is_primary)
            {
                return (dst, false);
            }
        }
    }
    (
        map_proportionally(frame, from.work_area, dest.work_area),
        false,
    )
}

/// Re-expresses `frame` as fractions of `from` and applies them to `to`.
fn map_proportionally(frame: Rect, from: Rect, to: Rect) -> Rect {
    if from.width <= 0.0 || from.height <= 0.0 {
        return to;
    }
    let x = to.x + (frame.x - from.x) / from.width * to.width;
    let y = to.y + (frame.y - from.y) / from.height * to.height;
    let width = (frame.width / from.width * to.width).max(0.0);
    let height = (frame.height / from.height * to.height).max(0.0);
    Rect::new(x, y, width, height).clamped_within(to).rounded()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Screen {
        Screen {
            id: "primary".into(),
            frame: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            work_area: Rect::new(0.0, 0.0, 1920.0, 1040.0),
            scale_factor: 1.0,
            is_primary: true,
            refresh_rate_hz: Some(60),
        }
    }

    fn second_screen() -> Screen {
        Screen {
            id: "right".into(),
            frame: Rect::new(1920.0, 0.0, 1200.0, 900.0),
            work_area: Rect::new(1920.0, 0.0, 1200.0, 860.0),
            scale_factor: 1.0,
            is_primary: false,
            refresh_rate_hz: Some(120),
        }
    }

    fn window() -> WindowSnapshot {
        WindowSnapshot {
            id: 1,
            frame: Rect::new(300.0, 200.0, 800.0, 600.0),
        }
    }

    fn apply(
        engine: &mut Engine,
        req: impl Into<ActionRequest>,
        win: &mut WindowSnapshot,
        screens: &[Screen],
    ) -> Rect {
        let req = engine.resolve_request(req.into(), win, screens);
        match engine.plan_request(req, win, screens) {
            Plan::Move { target, .. } => {
                engine.commit(req.target, win, target, target);
                win.frame = target;
                target
            }
            other => panic!("expected Move, got {other:?}"),
        }
    }

    fn press_hotkey(
        engine: &mut Engine,
        action: WindowAction,
        hold: u64,
        win: &mut WindowSnapshot,
        screens: &[Screen],
    ) -> (ActionTarget, Plan) {
        let req =
            engine.resolve_request(ActionRequest::from_hotkey(action, Some(hold)), win, screens);
        let plan = engine.plan_request(req, win, screens);
        if let Plan::Move { target, .. } = plan {
            engine.commit(req.target, win, target, target);
            win.frame = target;
        }
        (req.target, plan)
    }

    #[test]
    fn side_and_center_column_cycle_through_configured_sizes() {
        let mut engine = Engine::default();
        let screens = [screen()];
        let mut win = window();

        let two_thirds = apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens);
        assert_eq!(two_thirds, Rect::new(0.0, 0.0, 1280.0, 1040.0));
        let half = apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens);
        assert_eq!(half, Rect::new(0.0, 0.0, 960.0, 1040.0));
        let third = apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens);
        assert_eq!(third, Rect::new(0.0, 0.0, 640.0, 1040.0));
        let back_to_two_thirds = apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens);
        assert_eq!(back_to_two_thirds, two_thirds);

        let center_two_thirds = apply(&mut engine, WindowAction::CenterHalf, &mut win, &screens);
        assert_eq!(center_two_thirds, Rect::new(320.0, 0.0, 1280.0, 1040.0));
        let center_half = apply(&mut engine, WindowAction::CenterHalf, &mut win, &screens);
        assert_eq!(center_half, Rect::new(480.0, 0.0, 960.0, 1040.0));
    }

    #[test]
    fn tray_menu_requests_cycle_on_repeat_clicks() {
        let mut engine = Engine::default();
        let screens = [screen()];
        let mut win = window();

        let first = apply(
            &mut engine,
            ActionRequest::from_menu(WindowAction::LeftHalf),
            &mut win,
            &screens,
        );
        assert_eq!(first, Rect::new(0.0, 0.0, 1280.0, 1040.0));

        let second = apply(
            &mut engine,
            ActionRequest::from_menu(WindowAction::LeftHalf),
            &mut win,
            &screens,
        );
        assert_eq!(second, Rect::new(0.0, 0.0, 960.0, 1040.0));
    }

    #[test]
    fn corner_composition_preserves_width_and_cycles_corner() {
        let mut engine = Engine::default();
        let screens = [screen()];
        let mut win = window();

        // Left (⅔) -> Left (½) -> Up (TopLeft at ½) -> Left (cycles TopLeft to ⅓) -> Down (Left at ⅓).
        apply(
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::LeftHalf, Some(1)),
            &mut win,
            &screens,
        );
        let left_half = apply(
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::LeftHalf, Some(1)),
            &mut win,
            &screens,
        );
        assert_eq!(left_half, Rect::new(0.0, 0.0, 960.0, 1040.0));

        let top_left_half = apply(
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
            &mut win,
            &screens,
        );
        assert_eq!(top_left_half, Rect::new(0.0, 0.0, 960.0, 520.0));

        let top_left_third = apply(
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::LeftHalf, Some(1)),
            &mut win,
            &screens,
        );
        assert_eq!(top_left_third, Rect::new(0.0, 0.0, 640.0, 520.0));

        let left_third = apply(
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Restore, Some(1)),
            &mut win,
            &screens,
        );
        assert_eq!(left_third, Rect::new(0.0, 0.0, 640.0, 1040.0));
    }

    #[test]
    fn vertical_center_axis_loops_through_maximize_across_cycle_modes() {
        let screens = [screen()];
        let full = Rect::new(0.0, 0.0, 1920.0, 1040.0);

        // Default [⅔, ½, ⅓]: Max -> ⅔ -> ½ -> ⅓ -> Max -> ⅔.
        let mut engine = Engine::default();
        let mut win = window();
        let seq: Vec<Rect> = (0..6)
            .map(|_| {
                apply(
                    &mut engine,
                    ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
                    &mut win,
                    &screens,
                )
            })
            .collect();
        assert_eq!(
            seq,
            vec![
                full,
                Rect::new(320.0, 0.0, 1280.0, 1040.0),
                Rect::new(480.0, 0.0, 960.0, 1040.0),
                Rect::new(640.0, 0.0, 640.0, 1040.0),
                full,
                Rect::new(320.0, 0.0, 1280.0, 1040.0),
            ]
        );

        // Releasing Base modifier starts fresh at Maximize even from Center ⅔.
        let fresh = apply(
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(2)),
            &mut win,
            &screens,
        );
        assert_eq!(fresh, full);

        // Fresh hold while already Maximized is NoOp on press 1, then Center ⅔ on press 2.
        let (t1, p1) = press_hotkey(&mut engine, WindowAction::Maximize, 3, &mut win, &screens);
        assert_eq!(t1, WindowAction::Maximize.into());
        assert_eq!(p1, Plan::NoOp(NoOpReason::AlreadyInPosition));
        let (t2, p2) = press_hotkey(&mut engine, WindowAction::Maximize, 3, &mut win, &screens);
        assert_eq!(t2, WindowAction::CenterHalf.into());
        assert_eq!(
            p2,
            Plan::Move {
                id: win.id,
                target: Rect::new(320.0, 0.0, 1280.0, 1040.0),
                recenter: true,
            }
        );

        // All 5 sizes [¾, ⅔, ½, ⅓, ¼]: Max -> ¾ -> ⅔ -> ½ -> ⅓ -> ¼ -> Max -> ¾.
        let mut engine = Engine::default();
        engine.config.cycle_sizes = CycleSize::ALL.to_vec();
        engine.config.normalize();
        let mut win = window();
        let widths: Vec<f64> = (0..8)
            .map(|_| {
                apply(
                    &mut engine,
                    ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
                    &mut win,
                    &screens,
                )
                .width
            })
            .collect();
        assert_eq!(
            widths,
            vec![1920.0, 1440.0, 1280.0, 960.0, 640.0, 480.0, 1920.0, 1440.0]
        );

        // DoNothing mode toggles cleanly: Max -> Center ½ -> Max -> Center ½.
        let mut engine = Engine::default();
        engine.config.subsequent_execution_mode = SubsequentExecutionMode::DoNothing;
        let mut win = window();
        let widths: Vec<f64> = (0..4)
            .map(|_| {
                apply(
                    &mut engine,
                    ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
                    &mut win,
                    &screens,
                )
                .width
            })
            .collect();
        assert_eq!(widths, vec![1920.0, 960.0, 1920.0, 960.0]);

        // Empty cycle_sizes also toggles Max <-> Center ½ cleanly.
        let mut engine = Engine::default();
        engine.config.cycle_sizes.clear();
        let mut win = window();
        let widths: Vec<f64> = (0..4)
            .map(|_| {
                apply(
                    &mut engine,
                    ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
                    &mut win,
                    &screens,
                )
                .width
            })
            .collect();
        assert_eq!(widths, vec![1920.0, 960.0, 1920.0, 960.0]);
    }

    #[test]
    fn vertical_center_axis_skips_clamped_duplicates_and_wraps_to_maximize() {
        let screens = [screen()];
        let apply_clamped =
            |engine: &mut Engine, win: &mut WindowSnapshot, max_w: f64| -> (ActionTarget, Rect) {
                let req = engine.resolve_request(
                    ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
                    win,
                    &screens,
                );
                let (target, recenter) = match engine.plan_request(req, win, &screens) {
                    Plan::Move {
                        target, recenter, ..
                    } => (target, recenter),
                    other => panic!("expected Move, got {other:?}"),
                };
                let clamped = Rect::new(target.x, target.y, target.width.min(max_w), target.height);
                let actual = if recenter {
                    clamped
                        .recentered_horizontally(screens[0].work_area)
                        .unwrap_or(clamped)
                } else {
                    clamped
                };
                engine.commit(req.target, win, target, actual);
                win.frame = actual;
                (req.target, actual)
            };

        // [⅔, ½] with max_w=960 (equals ½): ⅔ clamps to 960 centered, so the
        // next press skips ½ (identical 960 frame) and wraps directly to Maximize.
        let mut engine = Engine::default();
        engine.config.cycle_sizes = vec![CycleSize::TwoThirds, CycleSize::OneHalf];
        engine.config.normalize();
        let mut win = window();
        let steps: Vec<(ActionTarget, f64)> = (0..4)
            .map(|_| {
                let (target, actual) = apply_clamped(&mut engine, &mut win, 960.0);
                (target, actual.width)
            })
            .collect();
        assert_eq!(
            steps,
            vec![
                (WindowAction::Maximize.into(), 960.0),
                (WindowAction::CenterHalf.into(), 960.0), // ⅔ clamped to 960 centered
                (WindowAction::Maximize.into(), 960.0),   // ½ skipped -> wrapped to Max
                (WindowAction::CenterHalf.into(), 960.0),
            ]
        );

        // All 5 sizes [¾, ⅔, ½, ⅓, ¼] with max_w=640 (equals ⅓): ⅓ is skipped
        // mid-cycle because ½ already clamped to 640, then ¼ runs before wrapping.
        let mut engine = Engine::default();
        engine.config.cycle_sizes = CycleSize::ALL.to_vec();
        engine.config.normalize();
        let mut win = window();
        let steps: Vec<(ActionTarget, f64)> = (0..7)
            .map(|_| {
                let (target, actual) = apply_clamped(&mut engine, &mut win, 640.0);
                (target, actual.width)
            })
            .collect();
        assert_eq!(
            steps,
            vec![
                (WindowAction::Maximize.into(), 640.0),
                (WindowAction::CenterHalf.into(), 640.0), // ¾ clamped to 640
                (WindowAction::CenterHalf.into(), 640.0), // ⅔ clamped to 640
                (WindowAction::CenterHalf.into(), 640.0), // ½ clamped to 640
                (WindowAction::CenterHalf.into(), 480.0), // ⅓ skipped -> ¼ (480)
                (WindowAction::Maximize.into(), 640.0),   // wrapped to Max
                (WindowAction::CenterHalf.into(), 640.0),
            ]
        );
    }

    #[test]
    fn third_up_from_side_lands_in_center_and_bottom_left_walks_up_through_it() {
        let screens = [screen()];
        let full = Rect::new(0.0, 0.0, 1920.0, 1040.0);
        let mut engine = Engine::default();
        let mut win = window();

        // Left (⅔) -> Up (TopLeft) -> Up (Maximize) -> Up (Center ⅔) -> Up (Center ½) -> Up (Center ⅓) -> Up (Maximize).
        assert_eq!(
            apply(
                &mut engine,
                ActionRequest::from_hotkey(WindowAction::LeftHalf, Some(1)),
                &mut win,
                &screens
            ),
            Rect::new(0.0, 0.0, 1280.0, 1040.0)
        );
        let ups: Vec<Rect> = (0..6)
            .map(|_| {
                apply(
                    &mut engine,
                    ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
                    &mut win,
                    &screens,
                )
            })
            .collect();
        assert_eq!(
            ups,
            vec![
                Rect::new(0.0, 0.0, 1280.0, 520.0),    // TopLeft
                full,                                  // Maximize
                Rect::new(320.0, 0.0, 1280.0, 1040.0), // Center ⅔
                Rect::new(480.0, 0.0, 960.0, 1040.0),  // Center ½
                Rect::new(640.0, 0.0, 640.0, 1040.0),  // Center ⅓
                full,                                  // Maximize again
            ]
        );

        // From BottomLeft: Up -> Full Left -> Up -> TopLeft -> Up -> Max -> Up -> Center ⅔.
        apply(
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::LeftHalf, Some(2)),
            &mut win,
            &screens,
        );
        assert_eq!(
            apply(
                &mut engine,
                ActionRequest::from_hotkey(WindowAction::Restore, Some(2)),
                &mut win,
                &screens
            ),
            Rect::new(0.0, 520.0, 1280.0, 520.0)
        );
        let walk: Vec<Rect> = (0..4)
            .map(|_| {
                apply(
                    &mut engine,
                    ActionRequest::from_hotkey(WindowAction::Maximize, Some(2)),
                    &mut win,
                    &screens,
                )
            })
            .collect();
        assert_eq!(
            walk,
            vec![
                Rect::new(0.0, 0.0, 1280.0, 1040.0),
                Rect::new(0.0, 0.0, 1280.0, 520.0),
                full,
                Rect::new(320.0, 0.0, 1280.0, 1040.0),
            ]
        );
    }

    #[test]
    fn vertical_center_restore_and_side_escape_and_focus_switch_and_direct_center() {
        let screens = [screen()];
        let original = window().frame;
        let mut engine = Engine::default();
        let mut win_a = window();

        // Up -> Up (Center ⅔) -> Down restores original pre-Tile frame and ends composition.
        apply(
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
            &mut win_a,
            &screens,
        );
        apply(
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)),
            &mut win_a,
            &screens,
        );
        assert_eq!(
            apply(
                &mut engine,
                ActionRequest::from_hotkey(WindowAction::Restore, Some(1)),
                &mut win_a,
                &screens
            ),
            original
        );

        // Up -> Left snaps to LeftHalf and allows Up -> TopLeft in the same hold.
        apply(
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(2)),
            &mut win_a,
            &screens,
        );
        assert_eq!(
            apply(
                &mut engine,
                ActionRequest::from_hotkey(WindowAction::LeftHalf, Some(2)),
                &mut win_a,
                &screens
            ),
            Rect::new(0.0, 0.0, 1280.0, 1040.0)
        );
        assert_eq!(
            apply(
                &mut engine,
                ActionRequest::from_hotkey(WindowAction::Maximize, Some(2)),
                &mut win_a,
                &screens
            ),
            Rect::new(0.0, 0.0, 1280.0, 520.0)
        );

        // Focus switch mid-hold: Window B gets plain Maximize instead of Center ⅔.
        let mut win_b = WindowSnapshot {
            id: 2,
            frame: Rect::new(200.0, 150.0, 700.0, 500.0),
        };
        apply(
            &mut engine,
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(3)),
            &mut win_a,
            &screens,
        );
        let (target_b, plan_b) =
            press_hotkey(&mut engine, WindowAction::Maximize, 3, &mut win_b, &screens);
        assert_eq!(target_b, WindowAction::Maximize.into());
        assert_eq!(
            plan_b,
            Plan::Move {
                id: 2,
                target: Rect::new(0.0, 0.0, 1920.0, 1040.0),
                recenter: false,
            }
        );

        // Direct non-composed CenterHalf (tray menu or explicit custom key) cycles ⅔ -> ½ -> ⅓ -> ⅔ without Maximize.
        let mut win_c = WindowSnapshot {
            id: 3,
            frame: original,
        };
        let widths: Vec<f64> = (0..4)
            .map(|_| {
                apply(
                    &mut engine,
                    ActionRequest::from_menu(WindowAction::CenterHalf),
                    &mut win_c,
                    &screens,
                )
                .width
            })
            .collect();
        assert_eq!(widths, vec![1280.0, 960.0, 640.0, 1280.0]);
    }

    #[test]
    fn display_throw_preserves_cycled_side_and_corner_slots() {
        let mut engine = Engine::default();
        let screens = [screen(), second_screen()];
        let mut win = window();

        // Place in TopLeft at ⅓ on screen 0.
        apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens);
        apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens);
        apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens);
        apply(
            &mut engine,
            ActionRequest::composed(Corner::TopLeft),
            &mut win,
            &screens,
        );
        assert_eq!(win.frame, Rect::new(0.0, 0.0, 640.0, 520.0));

        // Throw right: lands in TopLeft at ⅓ on the 1200x860 display.
        let thrown = apply(&mut engine, WindowAction::DisplayRight, &mut win, &screens);
        assert_eq!(thrown, Rect::new(1920.0, 0.0, 400.0, 430.0));
    }

    #[test]
    fn restore_returns_to_pre_tile_frame_after_cycling() {
        let mut engine = Engine::default();
        let screens = [screen()];
        let original = window().frame;
        let mut win = window();

        apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens);
        apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens);
        apply(
            &mut engine,
            ActionRequest::composed(Corner::TopLeft),
            &mut win,
            &screens,
        );

        let restored = apply(&mut engine, WindowAction::Restore, &mut win, &screens);
        assert_eq!(restored, original);
        assert_eq!(
            engine.plan(WindowAction::Restore, &win, &screens),
            Plan::NoOp(NoOpReason::NoHistory)
        );
    }

    #[test]
    fn do_nothing_mode_disables_repeat_cycling() {
        let mut engine = Engine::default();
        engine.config.subsequent_execution_mode = SubsequentExecutionMode::DoNothing;
        let screens = [screen()];
        let mut win = window();

        let snapped = apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens);
        assert_eq!(snapped, Rect::new(0.0, 0.0, 960.0, 1040.0));
        assert_eq!(
            engine.plan(WindowAction::LeftHalf, &win, &screens),
            Plan::NoOp(NoOpReason::AlreadyInPosition)
        );
    }

    #[test]
    fn first_press_fallback_reentry_and_clamped_corner_preserve_cycle_order() {
        let screens = [screen()];

        // Empty cycle_sizes in CycleSizes mode falls back to ½ and does not cycle.
        let mut engine = Engine::default();
        engine.config.cycle_sizes.clear();
        let mut win = window();
        assert_eq!(
            apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens),
            Rect::new(0.0, 0.0, 960.0, 1040.0)
        );
        assert_eq!(
            engine.plan(WindowAction::LeftHalf, &win, &screens),
            Plan::NoOp(NoOpReason::AlreadyInPosition)
        );

        // Without active cycle state: a window already at Left ⅔ advances to ½,
        // while a window at Left ½ restarts at ⅔.
        let fresh = Engine::default();
        let at_two_thirds = WindowSnapshot {
            id: 10,
            frame: Rect::new(0.0, 0.0, 1280.0, 1040.0),
        };
        assert_eq!(
            fresh.plan(WindowAction::LeftHalf, &at_two_thirds, &screens),
            Plan::Move {
                id: 10,
                target: Rect::new(0.0, 0.0, 960.0, 1040.0),
                recenter: false,
            }
        );
        let at_half = WindowSnapshot {
            id: 11,
            frame: Rect::new(0.0, 0.0, 960.0, 1040.0),
        };
        assert_eq!(
            fresh.plan(WindowAction::LeftHalf, &at_half, &screens),
            Plan::Move {
                id: 11,
                target: Rect::new(0.0, 0.0, 1280.0, 1040.0),
                recenter: false,
            }
        );

        // Clamped max-width window (max_w=1100 < ⅔=1280): Left -> Up keeps planned
        // ⅔ width (clamped to 1100) rather than shrinking to ½ (960), and the next
        // Left press advances cleanly to TopLeft ½ (960).
        let mut engine = Engine::default();
        let mut win = window();
        let max_w = 1100.0;
        let step = |engine: &mut Engine, win: &mut WindowSnapshot, action: WindowAction| -> Rect {
            let req =
                engine.resolve_request(ActionRequest::from_hotkey(action, Some(1)), win, &screens);
            let target = match engine.plan_request(req, win, &screens) {
                Plan::Move { target, .. } => target,
                other => panic!("expected Move, got {other:?}"),
            };
            let actual = Rect::new(target.x, target.y, target.width.min(max_w), target.height);
            engine.commit(req.target, win, target, actual);
            win.frame = actual;
            actual
        };
        assert_eq!(
            step(&mut engine, &mut win, WindowAction::LeftHalf),
            Rect::new(0.0, 0.0, 1100.0, 1040.0)
        );
        assert_eq!(
            step(&mut engine, &mut win, WindowAction::Maximize),
            Rect::new(0.0, 0.0, 1100.0, 520.0)
        );
        assert_eq!(
            step(&mut engine, &mut win, WindowAction::LeftHalf),
            Rect::new(0.0, 0.0, 960.0, 520.0)
        );
    }

    #[test]
    fn clamped_center_column_advances_through_all_cycle_sizes() {
        let apply_clamped = |engine: &mut Engine,
                             win: &mut WindowSnapshot,
                             screens: &[Screen],
                             min_w: f64,
                             max_w: f64|
         -> (Rect, Rect) {
            let (target, recenter) = match engine.plan(WindowAction::CenterHalf, win, screens) {
                Plan::Move {
                    target, recenter, ..
                } => (target, recenter),
                other => panic!("expected Move, got {other:?}"),
            };
            assert!(recenter);
            let clamped = Rect::new(
                target.x,
                target.y,
                target.width.clamp(min_w, max_w),
                target.height,
            );
            let actual = clamped
                .recentered_horizontally(screens[0].work_area)
                .unwrap_or(clamped);
            engine.commit(WindowAction::CenterHalf, win, target, actual);
            win.frame = actual;
            (target, actual)
        };

        let screens = [screen()];

        // All 5 sizes [¾, ⅔, ½, ⅓, ¼] enabled; min_w=700 clamps 1/3 (640) and
        // 1/4 (480), and the cycle still advances cleanly back to 3/4 (1440).
        let mut engine = Engine::default();
        engine.config.cycle_sizes = CycleSize::ALL.to_vec();
        engine.config.normalize();
        let mut win = window();
        let widths: Vec<(f64, f64)> = (0..6)
            .map(|_| {
                let (planned, actual) =
                    apply_clamped(&mut engine, &mut win, &screens, 700.0, 5000.0);
                let left = actual.x - screens[0].work_area.x;
                let right = screens[0].work_area.max_x() - actual.max_x();
                assert!((left - right).abs() <= 1.0, "off-center: {actual:?}");
                (planned.width, actual.width)
            })
            .collect();
        assert_eq!(
            widths,
            vec![
                (1440.0, 1440.0),
                (1280.0, 1280.0),
                (960.0, 960.0),
                (640.0, 700.0),
                (480.0, 700.0),
                (1440.0, 1440.0),
            ]
        );

        // min_w > 2/3 must not get stuck at 2/3; must still advance through 1/2 and 1/3.
        let mut engine = Engine::default();
        let mut win = window();
        let (p1, a1) = apply_clamped(&mut engine, &mut win, &screens, 1350.0, 5000.0);
        assert_eq!((p1.width, a1.width), (1280.0, 1350.0));
        let (p2, a2) = apply_clamped(&mut engine, &mut win, &screens, 1350.0, 5000.0);
        assert_eq!((p2.width, a2.width), (960.0, 1350.0));

        // max_w == 1/2 clamps 2/3 to 1/2, so next press skips duplicate 1/2 and reaches 1/3.
        let mut engine = Engine::default();
        let mut win = window();
        let (p1, a1) = apply_clamped(&mut engine, &mut win, &screens, 0.0, 960.0);
        assert_eq!((p1.width, a1.width), (1280.0, 960.0));
        let (p2, a2) = apply_clamped(&mut engine, &mut win, &screens, 0.0, 960.0);
        assert_eq!((p2.width, a2.width), (640.0, 640.0));
        let (p3, a3) = apply_clamped(&mut engine, &mut win, &screens, 0.0, 960.0);
        assert_eq!((p3.width, a3.width), (1280.0, 960.0));
    }

    #[test]
    fn display_throw_flags_recenter_only_for_center_column_slots() {
        let mut engine = Engine::default();
        let screens = [screen(), second_screen()];
        let mut win = window();

        // Center Column 1/3 on screen 0 -> DisplayRight onto narrower screen 1 flags recenter.
        apply(&mut engine, WindowAction::CenterHalf, &mut win, &screens);
        apply(&mut engine, WindowAction::CenterHalf, &mut win, &screens);
        apply(&mut engine, WindowAction::CenterHalf, &mut win, &screens);
        assert_eq!(
            engine.plan(WindowAction::DisplayRight, &win, &screens),
            Plan::Move {
                id: win.id,
                target: Rect::new(2320.0, 0.0, 400.0, 860.0),
                recenter: true,
            }
        );

        // LeftHalf (⅔) on screen 0 -> DisplayRight preserves ⅔ and does not flag recenter.
        apply(&mut engine, WindowAction::LeftHalf, &mut win, &screens);
        assert_eq!(
            engine.plan(WindowAction::DisplayRight, &win, &screens),
            Plan::Move {
                id: win.id,
                target: Rect::new(1920.0, 0.0, 800.0, 860.0),
                recenter: false,
            }
        );
    }

    #[test]
    fn resolve_preview_composes_corners_and_vertical_center_without_leaking() {
        let mut engine = Engine::default();
        let screens = [screen()];
        let win = window();

        // One continuous hold on an empty desk walks side -> top corner -> maximize
        // -> center cycle (2/3, 1/2, 1/3) -> maximize.
        let r1 =
            engine.resolve_preview(ActionRequest::from_hotkey(WindowAction::RightHalf, Some(1)));
        assert_eq!(r1.target, ActionTarget::Action(WindowAction::RightHalf));
        assert!(!r1.composed);

        let r2 =
            engine.resolve_preview(ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)));
        assert_eq!(r2.target, ActionTarget::Corner(Corner::TopRight));
        assert!(r2.composed);

        let r3 =
            engine.resolve_preview(ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)));
        assert_eq!(r3.target, ActionTarget::Action(WindowAction::Maximize));
        assert!(!r3.composed);

        let r4 =
            engine.resolve_preview(ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)));
        assert_eq!(r4.target, ActionTarget::Action(WindowAction::CenterHalf));
        assert_eq!(r4.vertical_center, Some(VerticalCenterStep::Start));

        let r5 =
            engine.resolve_preview(ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)));
        assert_eq!(r5.target, ActionTarget::Action(WindowAction::CenterHalf));
        assert_eq!(r5.vertical_center, Some(VerticalCenterStep::Next));

        let r6 =
            engine.resolve_preview(ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)));
        assert_eq!(r6.target, ActionTarget::Action(WindowAction::CenterHalf));
        assert_eq!(r6.vertical_center, Some(VerticalCenterStep::Next));

        let r7 =
            engine.resolve_preview(ActionRequest::from_hotkey(WindowAction::Maximize, Some(1)));
        assert_eq!(r7.target, ActionTarget::Action(WindowAction::Maximize));
        assert_eq!(r7.vertical_center, None);

        // Moving to a real window in the same hold does not inherit preview state.
        let _ =
            engine.resolve_preview(ActionRequest::from_hotkey(WindowAction::RightHalf, Some(2)));
        let real = engine.resolve_request(
            ActionRequest::from_hotkey(WindowAction::Maximize, Some(2)),
            &win,
            &screens,
        );
        assert_eq!(real.target, ActionTarget::Action(WindowAction::Maximize));
        assert!(!real.composed);
    }
}
