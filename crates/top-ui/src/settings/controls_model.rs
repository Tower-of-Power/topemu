// SPDX-License-Identifier: MPL-2.0
//! The Controls tab's host-agnostic model (UX-A10, issue #1225).
//!
//! # Overview
//!
//! One [`PlayerCard`] per console port: the physical controller behind the
//! port ([`AssignedPad`]), whether a control bound on it is pressed (test
//! mode), and the peripheral the card is configuring. The desktop Settings
//! window draws these cards; the living room's controller screen (D4) can
//! draw the same model with its own widgets and reuse the same rules.
//!
//! Nothing here reads a device or a clock. The host fills the cards from its
//! pad list and its binding tables, applies the edits the page returns and
//! answers captures, as for a single row.
//!
//! # Rules
//!
//! 1. **One controller per player.** A port uses the controller its pad rows
//!    name. Assigning a controller by pressing it gives the port that
//!    controller; a port that already used it gets the first port's old one
//!    ([`assign_slot`]). Swapping players exchanges the two ports'
//!    controllers ([`swap_slots`]). Keys never move.
//! 2. **Positional names.** A [`PadGlyphSet`] only changes the badge drawn
//!    beside a control. Text for screen readers stays positional
//!    ([`PadGlyphSet::accessible_name`]), as ADR-0024 §5.4 requires.
//! 3. **Guided setup** walks the port's active rows in page order
//!    ([`GuidedSetup`]). Skip and Back move without changing a row; Cancel
//!    keeps every row already set.
//! 4. **Conflicts.** A control drives one row. When a capture moves a
//!    control away from another row, the page offers [`ConflictChoice::Swap`]
//!    (that row takes the captured row's previous control) and
//!    [`ConflictChoice::KeepBoth`] (the control presses both rows).
//!
//! # References
//!
//! * `docs/adr/0024-living-room.md` §5.4 (glyphs and positional names).
//! * `crates/top-ui/src/pad.rs` (`PadDeviceId`, `PadGlyphSet`).
//! * `crates/top-runtime/src/input.rs` (`assign`, which displaces a control).
use super::controls::{BindingRow, BindingTarget};
use crate::pad::{PadControl, PadDeviceId, PadGlyphSet};

/// A physical controller as the host knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssignedPad {
    pub id: PadDeviceId,
    /// The host's controller number, from 0. Binding rows name it
    /// "Controller {slot + 1}".
    pub slot: u8,
    /// The name the device reports, or empty.
    pub name: String,
    pub connected: bool,
    pub glyphs: PadGlyphSet,
}

impl AssignedPad {
    /// "Controller 2", then the device's name when it has one.
    #[must_use]
    pub fn title(&self) -> String {
        let number = top_i18n::t!(
            "controls-pad-controller",
            number = usize::from(self.slot) + 1
        );
        if self.name.is_empty() {
            number
        } else {
            top_i18n::t!(
                "controls-pad-named",
                controller = number,
                name = self.name.as_str()
            )
        }
    }

    /// "Connected" or "Disconnected".
    #[must_use]
    pub fn status(&self) -> String {
        if self.connected {
            top_i18n::t!("controls-pad-connected")
        } else {
            top_i18n::t!("controls-pad-disconnected")
        }
    }
}

/// The label family a pad wears, as a short badge for its card.
#[must_use]
pub fn glyph_family(glyphs: PadGlyphSet) -> String {
    top_i18n::t!(match glyphs {
        PadGlyphSet::Xbox => "controls-pad-family-xbox",
        PadGlyphSet::PlayStation => "controls-pad-family-playstation",
        PadGlyphSet::Switch => "controls-pad-family-switch",
        PadGlyphSet::Generic => "controls-pad-family-generic",
    })
}

/// The badge a binding row draws for `control` on a pad wearing `glyphs`:
/// the printed label where the family has one ("A", "×", "ZR"), else
/// nothing. The row's text and its accessible description keep the
/// positional name.
#[must_use]
pub fn control_badge(glyphs: PadGlyphSet, control: PadControl) -> Option<String> {
    glyphs.glyph(control).map(|glyph| glyph.text().to_owned())
}

/// One console port as a player sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerCard {
    /// Index into [`ControlsPage::ports`](super::ControlsPage::ports).
    pub port: usize,
    /// The controller number the port's pad rows answer to, if any row
    /// names a controller.
    pub slot: Option<u8>,
    /// What the host knows of that controller. `None` when it has never
    /// been seen in this session.
    pub pad: Option<AssignedPad>,
    /// Test mode: a control bound on this port was the last one pressed.
    pub active: bool,
}

impl PlayerCard {
    /// "Player 1".
    #[must_use]
    pub fn title(&self) -> String {
        player_title(self.port)
    }

    /// The controller line: its name and whether it is plugged in, or that
    /// the port has none.
    #[must_use]
    pub fn controller(&self) -> String {
        match (&self.pad, self.slot) {
            (Some(pad), _) => top_i18n::t!(
                "controls-pad-line",
                controller = pad.title(),
                status = pad.status()
            ),
            (None, Some(slot)) => top_i18n::t!(
                "controls-pad-line",
                controller =
                    top_i18n::t!("controls-pad-controller", number = usize::from(slot) + 1),
                status = top_i18n::t!("controls-pad-disconnected")
            ),
            (None, None) => top_i18n::t!("controls-pad-none"),
        }
    }

    /// The glyph family the card's badges use: the assigned pad's, or
    /// positional names when there is none.
    #[must_use]
    pub fn glyphs(&self) -> PadGlyphSet {
        self.pad
            .as_ref()
            .map_or(PadGlyphSet::Generic, |pad| pad.glyphs)
    }

    /// Whether the assigned controller is plugged in now.
    #[must_use]
    pub fn connected(&self) -> bool {
        self.pad.as_ref().is_some_and(|pad| pad.connected)
    }
}

/// "Player 1" for the port at index 0.
#[must_use]
pub fn player_title(port: usize) -> String {
    top_i18n::t!("controls-player-title", number = port + 1)
}

/// A peripheral the player card can configure besides the port's own
/// device: an adapter, a light gun, a keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeripheralChoice {
    /// The picker's group heading.
    pub section: &'static str,
    pub name: &'static str,
    /// The ports it plugs into, by index.
    pub ports: &'static [usize],
}

/// The "How to use" card: what to press for each of the peripheral's
/// actions, with the keys and buttons actually configured.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HowToUse {
    pub title: String,
    /// Fixed facts first: mouse buttons, capture shortcuts.
    pub notes: Vec<String>,
    pub steps: Vec<HowToStep>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HowToStep {
    pub action: String,
    /// "S or Controller 1 East", or "Not bound".
    pub press: String,
}

impl HowToUse {
    /// The card for `device`, from its binding rows. Rows the device has no
    /// use for are left out.
    #[must_use]
    pub fn from_rows(device: &str, rows: &[BindingRow], notes: Vec<String>) -> Self {
        let steps = rows
            .iter()
            .filter(|row| !row.inactive)
            .map(|row| HowToStep {
                action: row.action.clone(),
                press: match (&row.keyboard, &row.controller) {
                    (Some(key), Some(pad)) => top_i18n::t!(
                        "controls-howto-or",
                        first = key.as_str(),
                        second = pad.as_str()
                    ),
                    (Some(one), None) | (None, Some(one)) => one.clone(),
                    (None, None) => top_i18n::t!("controls-howto-unbound"),
                },
            })
            .collect();
        Self {
            title: top_i18n::t!("controls-howto-title", device = device),
            notes,
            steps,
        }
    }
}

/// A capture moved a control away from another row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Conflict {
    /// What happened, as a sentence: "S now presses A on port 1. It no
    /// longer presses B on port 1."
    pub message: String,
    /// The captured row had a control of the same kind to hand over.
    pub can_swap: bool,
}

/// How the player settles a [`Conflict`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    /// The other row takes the captured row's previous control.
    Swap,
    /// The control presses both rows.
    KeepBoth,
}

/// The controllers each port uses after `port` takes `slot` because the
/// player pressed a button on it. A port that used `slot` gets `port`'s old
/// controller, so two players never share one; with none to give, it keeps
/// `slot` and the host reports the overlap.
#[must_use]
pub fn assign_slot(slots: &[Option<u8>], port: usize, slot: u8) -> Vec<Option<u8>> {
    let mut next = slots.to_vec();
    let Some(previous) = next.get(port).copied() else {
        return next;
    };
    for (index, other) in next.iter_mut().enumerate() {
        if index != port && *other == Some(slot) && previous.is_some() {
            *other = previous;
        }
    }
    next[port] = Some(slot);
    next
}

/// The controllers each port uses after players `a` and `b` swap.
#[must_use]
pub fn swap_slots(slots: &[Option<u8>], a: usize, b: usize) -> Vec<Option<u8>> {
    let mut next = slots.to_vec();
    if a < next.len() && b < next.len() {
        next.swap(a, b);
    }
    next
}

/// Where a guided setup goes next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuidedStep {
    /// Wait for the control of this row.
    Capture(BindingTarget),
    /// Every row was visited.
    Done { set: usize, skipped: usize },
}

/// "Set up all buttons": one capture per active row of a port, in page
/// order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuidedSetup {
    port: usize,
    rows: Vec<usize>,
    at: usize,
    /// Per visited step: whether it was set (`true`) or skipped.
    outcomes: Vec<Option<bool>>,
}

impl GuidedSetup {
    /// The setup for `port`, over its rows the device uses. `None` when it
    /// has none.
    #[must_use]
    pub fn new(port: usize, rows: &[BindingRow]) -> Option<Self> {
        let rows: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.inactive)
            .map(|(index, _)| index)
            .collect();
        (!rows.is_empty()).then(|| Self {
            port,
            outcomes: vec![None; rows.len()],
            rows,
            at: 0,
        })
    }

    #[must_use]
    pub const fn port(&self) -> usize {
        self.port
    }

    /// The row waiting for its control.
    #[must_use]
    pub fn target(&self) -> Option<BindingTarget> {
        self.rows.get(self.at).map(|&row| BindingTarget {
            port: self.port,
            row,
        })
    }

    /// The current step, from 1, and the number of steps.
    #[must_use]
    pub fn progress(&self) -> (usize, usize) {
        ((self.at + 1).min(self.rows.len()), self.rows.len())
    }

    fn step(&self) -> GuidedStep {
        self.target().map_or_else(
            || GuidedStep::Done {
                set: self.outcomes.iter().filter(|o| **o == Some(true)).count(),
                skipped: self.outcomes.iter().filter(|o| **o != Some(true)).count(),
            },
            GuidedStep::Capture,
        )
    }

    /// The current row got its control.
    pub fn captured(&mut self) -> GuidedStep {
        self.record(true)
    }

    /// Leave the current row as it is.
    pub fn skip(&mut self) -> GuidedStep {
        self.record(false)
    }

    /// Return to the previous row; the first row stays where it is.
    pub fn back(&mut self) -> GuidedStep {
        self.at = self.at.saturating_sub(1);
        self.step()
    }

    fn record(&mut self, set: bool) -> GuidedStep {
        if let Some(outcome) = self.outcomes.get_mut(self.at) {
            // A row set earlier and skipped on a second pass stays set.
            *outcome = Some(set || *outcome == Some(true));
            self.at += 1;
        }
        self.step()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(inactive: &[bool]) -> Vec<BindingRow> {
        inactive
            .iter()
            .enumerate()
            .map(|(index, &inactive)| BindingRow {
                action: format!("Row {index}"),
                inactive,
                ..BindingRow::default()
            })
            .collect()
    }

    #[test]
    fn guided_setup_visits_active_rows_and_counts_skips() {
        let mut setup = GuidedSetup::new(1, &rows(&[false, true, false, false])).unwrap();
        let at = |row| GuidedStep::Capture(BindingTarget { port: 1, row });
        assert_eq!(setup.target(), Some(BindingTarget { port: 1, row: 0 }));
        assert_eq!(setup.progress(), (1, 3));
        assert_eq!(setup.captured(), at(2), "the inactive row is not asked");
        assert_eq!(setup.back(), at(0));
        assert_eq!(setup.back(), at(0), "Back stops at the first row");
        assert_eq!(setup.skip(), at(2), "skipping a set row keeps it set");
        assert_eq!(setup.skip(), at(3));
        assert_eq!(setup.progress(), (3, 3));
        assert_eq!(setup.captured(), GuidedStep::Done { set: 2, skipped: 1 });
        assert_eq!(setup.target(), None);
    }

    #[test]
    fn guided_setup_needs_an_active_row() {
        assert!(GuidedSetup::new(0, &rows(&[true, true])).is_none());
        assert!(GuidedSetup::new(0, &[]).is_none());
    }

    #[test]
    fn assigning_a_used_controller_hands_the_old_one_over() {
        let slots = [Some(0), Some(1)];
        assert_eq!(assign_slot(&slots, 0, 1), [Some(1), Some(0)]);
        assert_eq!(assign_slot(&slots, 1, 1), slots, "already there");
        assert_eq!(assign_slot(&slots, 0, 3), [Some(3), Some(1)]);
        assert_eq!(
            assign_slot(&[None, Some(1)], 0, 1),
            [Some(1), Some(1)],
            "nothing to give back: the host reports the overlap"
        );
        assert_eq!(assign_slot(&slots, 5, 0), slots, "no such port");
    }

    #[test]
    fn swapping_players_exchanges_their_controllers() {
        assert_eq!(swap_slots(&[Some(0), Some(1)], 0, 1), [Some(1), Some(0)]);
        assert_eq!(swap_slots(&[Some(0), None], 1, 0), [None, Some(0)]);
        assert_eq!(swap_slots(&[Some(0)], 0, 1), [Some(0)]);
    }

    #[test]
    fn badges_follow_the_pad_and_names_stay_positional() {
        assert_eq!(
            control_badge(PadGlyphSet::PlayStation, PadControl::South).as_deref(),
            Some("×")
        );
        assert_eq!(control_badge(PadGlyphSet::Generic, PadControl::South), None);
        let card = PlayerCard {
            port: 1,
            slot: Some(1),
            pad: Some(AssignedPad {
                id: PadDeviceId(7),
                slot: 1,
                name: "Arcade Stick".into(),
                connected: false,
                glyphs: PadGlyphSet::Xbox,
            }),
            active: false,
        };
        assert_eq!(card.title(), "Player 2");
        assert_eq!(
            card.controller(),
            "Controller 2 · Arcade Stick · Disconnected"
        );
        assert_eq!(card.glyphs(), PadGlyphSet::Xbox);
        assert!(!card.connected());
        assert_eq!(PlayerCard::default().controller(), "No controller assigned");
    }

    #[test]
    fn how_to_use_lists_the_configured_controls() {
        let mut rows = rows(&[false, true, false]);
        rows[0].keyboard = Some("S".into());
        rows[0].controller = Some("Controller 1 East".into());
        let card = HowToUse::from_rows("Menacer", &rows, vec!["Aim with the mouse.".into()]);
        assert_eq!(card.title, "How to use Menacer");
        assert_eq!(card.notes, ["Aim with the mouse."]);
        assert_eq!(
            card.steps,
            [
                HowToStep {
                    action: "Row 0".into(),
                    press: "S or Controller 1 East".into(),
                },
                HowToStep {
                    action: "Row 2".into(),
                    press: "Not bound".into(),
                },
            ]
        );
    }
}
