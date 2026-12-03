//! Single-hold composition: corner composition and the vertical center axis.
//!
//! While the configured base modifier stays held on the same focused window:
//!
//! - **Side rail (`Top ↔ Full ↔ Bottom`)**: pressing `LeftHalf` or `RightHalf`
//!   starts on the middle stop (`Full`) for that side.
//!   - From `Full`, `Maximize` / `Restore` moves to the top or bottom corner
//!     keeping the side's current width.
//!   - From `Bottom`, `Maximize` returns to `Full` keeping the corner's width,
//!     and `Restore` restores and ends composition.
//!   - From `Top`, `Restore` returns to `Full` keeping the corner's width, and
//!     `Maximize` maximizes and transitions into the vertical center axis (so a
//!     further `Maximize` press lands in `CenterHalf`).
//!   - While in a corner, pressing that side's key cycles the corner's width;
//!     pressing the opposite side key resets to a fresh full-height placement on
//!     the opposite side.
//! - **Vertical center axis (`Maximize → Center ½ → ⅔ → ⅓ → Maximize`)**:
//!   - A fresh hold of `Maximize` always executes plain `Maximize`.
//!   - Pressing `Maximize` again in the same hold steps into `CenterHalf` at
//!     the first configured cycle size (or ½ when cycling is disabled), then
//!     steps through remaining distinct cycle sizes before looping back through
//!     `Maximize`.
//!   - Pressing `Restore` executes plain `Restore` and ends composition.
//!   - Pressing `LeftHalf` or `RightHalf` snaps to that side and enters the
//!     side rail.
//!
//! Releasing the base modifier, changing focused windows mid-hold, or pressing
//! any other action ends composition so the next press acts plainly.
//!
//! Composition follows whichever base modifier and keys the user configured for
//! `LeftHalf`, `RightHalf`, `Maximize`, and `Restore`.

use crate::{ActionRequest, ActionTarget, Corner, VerticalCenterStep, WindowAction, WindowId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

impl Side {
    fn target(self, vertical: Vertical) -> ActionTarget {
        match (self, vertical) {
            (Side::Left, Vertical::Top) => ActionTarget::Corner(Corner::TopLeft),
            (Side::Left, Vertical::Full) => ActionTarget::Action(WindowAction::LeftHalf),
            (Side::Left, Vertical::Bottom) => ActionTarget::Corner(Corner::BottomLeft),
            (Side::Right, Vertical::Top) => ActionTarget::Corner(Corner::TopRight),
            (Side::Right, Vertical::Full) => ActionTarget::Action(WindowAction::RightHalf),
            (Side::Right, Vertical::Bottom) => ActionTarget::Corner(Corner::BottomRight),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Vertical {
    Top,
    Full,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ComposeState {
    Side { side: Side, vertical: Vertical },
    VerticalCenter { at_center: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Active {
    hold: u64,
    window: WindowId,
    state: ComposeState,
}

/// Turns hotkey presses into [`ActionRequest`]s, composing corners and the
/// vertical center axis.
///
/// Callers feed every press together with a *hold* identifier (any value that
/// changes whenever a modifier key is released) and the focused [`WindowId`].
/// Two presses compose only when they share both the same hold and the same
/// focused window.
#[derive(Debug, Default)]
pub struct CornerComposer {
    /// The side rail or vertical-center state active for the current hold and
    /// focused window.
    active: Option<Active>,
}

impl CornerComposer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears any in-progress hold state.
    pub fn reset(&mut self) {
        self.active = None;
    }

    /// Whether `window` in `hold` is currently on a centered column along the
    /// vertical center axis, so the next `Maximize` press needs to know
    /// whether another centered width remains before looping back to
    /// `Maximize`.
    pub fn is_at_vertical_center(&self, hold: u64, window: WindowId) -> bool {
        matches!(
            self.active,
            Some(Active {
                hold: active_hold,
                window: active_window,
                state: ComposeState::VerticalCenter { at_center: true },
            }) if active_hold == hold && active_window == window
        )
    }

    /// Resolves `action` against an optional modifier-hold generation `hold`
    /// (already validated against the configured base modifier) for `window`.
    pub fn press_hold(
        &mut self,
        action: WindowAction,
        hold: Option<u64>,
        window: WindowId,
        can_advance_center: bool,
    ) -> ActionRequest {
        let Some(hold) = hold else {
            self.active = None;
            return action.into();
        };

        let current = self
            .active
            .filter(|state| state.hold == hold && state.window == window)
            .map(|state| state.state);

        match action {
            WindowAction::LeftHalf | WindowAction::RightHalf => {
                let side = if action == WindowAction::LeftHalf {
                    Side::Left
                } else {
                    Side::Right
                };
                match current {
                    Some(ComposeState::Side {
                        side: cur_side,
                        vertical,
                    }) if cur_side == side && vertical != Vertical::Full => {
                        side.target(vertical).into()
                    }
                    _ => {
                        self.active = Some(Active {
                            hold,
                            window,
                            state: ComposeState::Side {
                                side,
                                vertical: Vertical::Full,
                            },
                        });
                        action.into()
                    }
                }
            }
            WindowAction::Maximize => match current {
                Some(ComposeState::Side {
                    side,
                    vertical: Vertical::Full,
                }) => {
                    self.active = Some(Active {
                        hold,
                        window,
                        state: ComposeState::Side {
                            side,
                            vertical: Vertical::Top,
                        },
                    });
                    ActionRequest::composed(side.target(Vertical::Top))
                }
                Some(ComposeState::Side {
                    side,
                    vertical: Vertical::Bottom,
                }) => {
                    self.active = Some(Active {
                        hold,
                        window,
                        state: ComposeState::Side {
                            side,
                            vertical: Vertical::Full,
                        },
                    });
                    ActionRequest::composed(side.target(Vertical::Full))
                }
                Some(ComposeState::Side {
                    vertical: Vertical::Top,
                    ..
                })
                | None => {
                    self.active = Some(Active {
                        hold,
                        window,
                        state: ComposeState::VerticalCenter { at_center: false },
                    });
                    WindowAction::Maximize.into()
                }
                Some(ComposeState::VerticalCenter { at_center: false }) => {
                    self.active = Some(Active {
                        hold,
                        window,
                        state: ComposeState::VerticalCenter { at_center: true },
                    });
                    ActionRequest::vertical_center(VerticalCenterStep::Start)
                }
                Some(ComposeState::VerticalCenter { at_center: true }) => {
                    if can_advance_center {
                        ActionRequest::vertical_center(VerticalCenterStep::Next)
                    } else {
                        self.active = Some(Active {
                            hold,
                            window,
                            state: ComposeState::VerticalCenter { at_center: false },
                        });
                        WindowAction::Maximize.into()
                    }
                }
            },
            WindowAction::Restore => match current {
                Some(ComposeState::Side {
                    side,
                    vertical: Vertical::Full,
                }) => {
                    self.active = Some(Active {
                        hold,
                        window,
                        state: ComposeState::Side {
                            side,
                            vertical: Vertical::Bottom,
                        },
                    });
                    ActionRequest::composed(side.target(Vertical::Bottom))
                }
                Some(ComposeState::Side {
                    side,
                    vertical: Vertical::Top,
                }) => {
                    self.active = Some(Active {
                        hold,
                        window,
                        state: ComposeState::Side {
                            side,
                            vertical: Vertical::Full,
                        },
                    });
                    ActionRequest::composed(side.target(Vertical::Full))
                }
                _ => {
                    self.active = None;
                    WindowAction::Restore.into()
                }
            },
            _ => {
                self.active = None;
                action.into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN_A: WindowId = 1;
    const WIN_B: WindowId = 2;

    #[test]
    fn side_then_vertical_walks_the_three_stop_rail() {
        let mut c = CornerComposer::new();
        assert_eq!(
            c.press_hold(WindowAction::LeftHalf, Some(1), WIN_A, false),
            WindowAction::LeftHalf.into()
        );
        // Full -> Top -> Full -> Bottom -> Full.
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, false),
            ActionRequest::composed(Corner::TopLeft)
        );
        assert_eq!(
            c.press_hold(WindowAction::Restore, Some(1), WIN_A, false),
            ActionRequest::composed(WindowAction::LeftHalf)
        );
        assert_eq!(
            c.press_hold(WindowAction::Restore, Some(1), WIN_A, false),
            ActionRequest::composed(Corner::BottomLeft)
        );
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, false),
            ActionRequest::composed(WindowAction::LeftHalf)
        );
    }

    #[test]
    fn same_side_key_in_a_corner_cycles_that_corner() {
        let mut c = CornerComposer::new();
        c.press_hold(WindowAction::LeftHalf, Some(1), WIN_A, false);
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, false),
            ActionRequest::composed(Corner::TopLeft)
        );
        // Repeating Left while in TopLeft emits plain TopLeft so Engine cycles its width.
        assert_eq!(
            c.press_hold(WindowAction::LeftHalf, Some(1), WIN_A, false),
            Corner::TopLeft.into()
        );
        assert_eq!(
            c.press_hold(WindowAction::LeftHalf, Some(1), WIN_A, false),
            Corner::TopLeft.into()
        );
        // Restore still steps back to Full Left.
        assert_eq!(
            c.press_hold(WindowAction::Restore, Some(1), WIN_A, false),
            ActionRequest::composed(WindowAction::LeftHalf)
        );
        // Now Left is a plain LeftHalf again.
        assert_eq!(
            c.press_hold(WindowAction::LeftHalf, Some(1), WIN_A, false),
            WindowAction::LeftHalf.into()
        );
    }

    #[test]
    fn opposite_side_key_in_a_corner_resets_to_opposite_full_side() {
        let mut c = CornerComposer::new();
        c.press_hold(WindowAction::LeftHalf, Some(1), WIN_A, false);
        c.press_hold(WindowAction::Maximize, Some(1), WIN_A, false);
        assert_eq!(
            c.press_hold(WindowAction::RightHalf, Some(1), WIN_A, false),
            WindowAction::RightHalf.into()
        );
        assert_eq!(
            c.press_hold(WindowAction::Restore, Some(1), WIN_A, false),
            ActionRequest::composed(Corner::BottomRight)
        );
        assert_eq!(
            c.press_hold(WindowAction::RightHalf, Some(1), WIN_A, false),
            Corner::BottomRight.into()
        );
        assert_eq!(
            c.press_hold(WindowAction::LeftHalf, Some(1), WIN_A, false),
            WindowAction::LeftHalf.into()
        );
    }

    #[test]
    fn pushing_past_top_corner_enters_vertical_center_while_bottom_ends_composition() {
        let mut c = CornerComposer::new();
        c.press_hold(WindowAction::LeftHalf, Some(1), WIN_A, false);
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, false),
            ActionRequest::composed(Corner::TopLeft)
        );
        // 2nd Up from Left: Maximize and transition into the vertical center axis.
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, false),
            WindowAction::Maximize.into()
        );
        assert!(!c.is_at_vertical_center(1, WIN_A));
        // 3rd Up from Left: lands CenterHalf (first cycle size).
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, true),
            ActionRequest::vertical_center(VerticalCenterStep::Start)
        );
        assert!(c.is_at_vertical_center(1, WIN_A));
        assert!(!c.is_at_vertical_center(1, WIN_B));
        assert!(!c.is_at_vertical_center(2, WIN_A));
        // 4th Up: advances to next center size while available.
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, true),
            ActionRequest::vertical_center(VerticalCenterStep::Next)
        );
        // Once no more center sizes remain, loops back to Maximize.
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, false),
            WindowAction::Maximize.into()
        );
        assert!(!c.is_at_vertical_center(1, WIN_A));
        // Next Up starts CenterHalf again.
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, true),
            ActionRequest::vertical_center(VerticalCenterStep::Start)
        );
        // Restore from vertical center executes plain Restore and ends composition.
        assert_eq!(
            c.press_hold(WindowAction::Restore, Some(1), WIN_A, false),
            WindowAction::Restore.into()
        );
        // Next Up is a fresh Maximize.
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, true),
            WindowAction::Maximize.into()
        );

        // Symmetric bottom path: pushing past BottomRight restores and ends composition.
        c.press_hold(WindowAction::RightHalf, Some(2), WIN_A, false);
        assert_eq!(
            c.press_hold(WindowAction::Restore, Some(2), WIN_A, false),
            ActionRequest::composed(Corner::BottomRight)
        );
        assert_eq!(
            c.press_hold(WindowAction::Restore, Some(2), WIN_A, false),
            WindowAction::Restore.into()
        );
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(2), WIN_A, true),
            WindowAction::Maximize.into()
        );
    }

    #[test]
    fn vertical_center_switches_cleanly_to_side_rail_on_left_or_right() {
        let mut c = CornerComposer::new();
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, true),
            WindowAction::Maximize.into()
        );
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, true),
            ActionRequest::vertical_center(VerticalCenterStep::Start)
        );
        // Pressing Left enters the side rail cleanly, and Up composes TopLeft.
        assert_eq!(
            c.press_hold(WindowAction::LeftHalf, Some(1), WIN_A, false),
            WindowAction::LeftHalf.into()
        );
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, false),
            ActionRequest::composed(Corner::TopLeft)
        );
    }

    #[test]
    fn focus_change_mid_hold_cancels_composition() {
        let mut c = CornerComposer::new();
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, true),
            WindowAction::Maximize.into()
        );
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_B, true),
            WindowAction::Maximize.into(),
            "tap 2 on a different window must start fresh at Maximize"
        );
        assert_eq!(
            c.press_hold(WindowAction::LeftHalf, Some(2), WIN_A, false),
            WindowAction::LeftHalf.into()
        );
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(2), WIN_B, false),
            WindowAction::Maximize.into(),
            "Up on a different window must maximize rather than compose TopLeft"
        );
    }

    #[test]
    fn releasing_the_modifier_ends_composition() {
        let mut c = CornerComposer::new();
        c.press_hold(WindowAction::LeftHalf, Some(1), WIN_A, false);
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(2), WIN_A, false),
            WindowAction::Maximize.into()
        );
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(3), WIN_A, true),
            WindowAction::Maximize.into()
        );
        c.press_hold(WindowAction::LeftHalf, Some(4), WIN_A, false);
        c.press_hold(WindowAction::Maximize, Some(4), WIN_A, false);
        assert_eq!(
            c.press_hold(WindowAction::LeftHalf, Some(5), WIN_A, false),
            WindowAction::LeftHalf.into()
        );
    }

    #[test]
    fn other_actions_and_none_hold_end_composition() {
        let mut c = CornerComposer::new();
        c.press_hold(WindowAction::LeftHalf, Some(1), WIN_A, false);
        c.press_hold(WindowAction::CenterHalf, Some(1), WIN_A, false);
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(1), WIN_A, true),
            WindowAction::Maximize.into()
        );

        // Display throw or hold=None resets composition.
        c.press_hold(WindowAction::LeftHalf, Some(2), WIN_A, false);
        assert_eq!(
            c.press_hold(WindowAction::DisplayRight, Some(2), WIN_A, false),
            WindowAction::DisplayRight.into()
        );
        assert_eq!(
            c.press_hold(WindowAction::Maximize, Some(2), WIN_A, true),
            WindowAction::Maximize.into()
        );

        c.press_hold(WindowAction::LeftHalf, Some(3), WIN_A, false);
        assert_eq!(
            c.press_hold(WindowAction::Maximize, None, WIN_A, false),
            WindowAction::Maximize.into()
        );
        assert_eq!(
            c.press_hold(WindowAction::Maximize, None, WIN_A, true),
            WindowAction::Maximize.into()
        );
    }
}
