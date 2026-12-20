// SPDX-License-Identifier: MPL-2.0
//! Semantic controller actions for the living room (ADR-0024 §5).
//!
//! The host turns raw controller input into [`PadAction`]s: it recognises
//! Guide and the Select+Start chord before guest routing, decides which pad
//! owns UI focus, applies stick hysteresis and repeat, and returns every
//! input to neutral on transitions. `top-ui` only reads the result.
//!
//! Unlike [`UiEvent::PadKey`](crate::UiEvent::PadKey), which stays the
//! desktop's keyboard adapter, a [`PadActionEvent`] names the device and its
//! pad type. It never becomes an egui key: screens read the actions of the
//! current pass with [`pad_actions`].
//!
//! Glyphs and names (ADR-0024 §5.4): a [`PadGlyphSet`] gives the short token
//! a hint draws for a [`PadControl`] on that pad type. Screen readers and
//! translated text never use the glyph: they name the control by position
//! ([`PadControl::position_name`]), as "South button".
//!
//! References:
//! * `docs/adr/0024-living-room.md` §5.1–§5.4.
//! * `crates/top-ui/src/bridge.rs` (`UiEvent`, `UiBridge::run`).

/// A controller, by the SDL joystick instance id the host saw it under.
/// The id is stable while the pad stays connected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PadDeviceId(pub u32);

/// Which family of button labels a pad wears, from SDL's gamepad type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PadGlyphSet {
    /// Letters A B X Y with A at the bottom.
    Xbox,
    /// Cross, circle, square and triangle.
    PlayStation,
    /// Letters in Switch positions: A on the right, B at the bottom.
    Switch,
    /// Unknown labels: controls are named by position.
    #[default]
    Generic,
}

/// A physical control, named by its position rather than its label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadControl {
    South,
    East,
    West,
    North,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    /// Back, View, Select, Share, Create or minus.
    Back,
    /// Start, Menu, Options or plus.
    Start,
    /// Guide, Home or the PS button.
    Guide,
    DPad,
    LeftStick,
    RightStick,
}

/// What a hint draws for a control. `TopEmu` draws these from generic shapes
/// and letters; no vendor artwork ships.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadGlyph {
    /// A short label printed on the control: "A", "LB", "ZR", "+".
    Letter(&'static str),
    Cross,
    Circle,
    Square,
    Triangle,
}

impl PadGlyph {
    /// Plain text for the glyph, for a surface that cannot draw shapes.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::Letter(text) => text,
            Self::Cross => "×",
            Self::Circle => "○",
            Self::Square => "□",
            Self::Triangle => "△",
        }
    }
}

impl PadControl {
    /// Every control, in a stable order.
    pub const ALL: [Self; 14] = [
        Self::South,
        Self::East,
        Self::West,
        Self::North,
        Self::LeftShoulder,
        Self::RightShoulder,
        Self::LeftTrigger,
        Self::RightTrigger,
        Self::Back,
        Self::Start,
        Self::Guide,
        Self::DPad,
        Self::LeftStick,
        Self::RightStick,
    ];

    /// The catalogue message that names this control by position
    /// (`locales/en-US/living_room.ftl`).
    #[must_use]
    pub const fn message_id(self) -> &'static str {
        match self {
            Self::South => "pad-control-south",
            Self::East => "pad-control-east",
            Self::West => "pad-control-west",
            Self::North => "pad-control-north",
            Self::LeftShoulder => "pad-control-left-shoulder",
            Self::RightShoulder => "pad-control-right-shoulder",
            Self::LeftTrigger => "pad-control-left-trigger",
            Self::RightTrigger => "pad-control-right-trigger",
            Self::Back => "pad-control-back",
            Self::Start => "pad-control-start",
            Self::Guide => "pad-control-guide",
            Self::DPad => "pad-control-dpad",
            Self::LeftStick => "pad-control-left-stick",
            Self::RightStick => "pad-control-right-stick",
        }
    }

    /// The control's name by position in the interface language: what a
    /// screen reader says and what translated text uses.
    #[must_use]
    pub fn position_name(self) -> String {
        top_i18n::t!(self.message_id())
    }
}

impl PadGlyphSet {
    /// A stable, brand-neutral key for logs and settings.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Xbox => "xbox-style",
            Self::PlayStation => "playstation-style",
            Self::Switch => "switch-style",
            Self::Generic => "generic",
        }
    }

    /// The glyph a hint draws for `control` on this pad type, or `None` when
    /// the control has no printed label here and the hint names it by
    /// position instead. A generic pad has no glyphs.
    #[must_use]
    pub const fn glyph(self, control: PadControl) -> Option<PadGlyph> {
        use PadControl as C;
        use PadGlyph::{Circle, Cross, Letter, Square, Triangle};
        Some(match (self, control) {
            (Self::Generic, _)
            | (_, C::DPad | C::LeftStick | C::RightStick | C::Guide)
            | (Self::Xbox | Self::PlayStation, C::Back | C::Start) => return None,
            (Self::Xbox, C::South) | (Self::Switch, C::East) => Letter("A"),
            (Self::Xbox, C::East) | (Self::Switch, C::South) => Letter("B"),
            (Self::Xbox, C::West) | (Self::Switch, C::North) => Letter("X"),
            (Self::Xbox, C::North) | (Self::Switch, C::West) => Letter("Y"),
            (Self::PlayStation, C::South) => Cross,
            (Self::PlayStation, C::East) => Circle,
            (Self::PlayStation, C::West) => Square,
            (Self::PlayStation, C::North) => Triangle,
            (Self::Xbox, C::LeftShoulder) => Letter("LB"),
            (Self::Xbox, C::RightShoulder) => Letter("RB"),
            (Self::Xbox, C::LeftTrigger) => Letter("LT"),
            (Self::Xbox, C::RightTrigger) => Letter("RT"),
            (Self::PlayStation, C::LeftShoulder) => Letter("L1"),
            (Self::PlayStation, C::RightShoulder) => Letter("R1"),
            (Self::PlayStation, C::LeftTrigger) => Letter("L2"),
            (Self::PlayStation, C::RightTrigger) => Letter("R2"),
            (Self::Switch, C::LeftShoulder) => Letter("L"),
            (Self::Switch, C::RightShoulder) => Letter("R"),
            (Self::Switch, C::LeftTrigger) => Letter("ZL"),
            (Self::Switch, C::RightTrigger) => Letter("ZR"),
            (Self::Switch, C::Back) => Letter("−"),
            (Self::Switch, C::Start) => Letter("+"),
        })
    }

    /// What a hint shows for `control`: the glyph's text where the pad type
    /// has one, else the control's name by position.
    #[must_use]
    pub fn label(self, control: PadControl) -> String {
        self.glyph(control)
            .map_or_else(|| control.position_name(), |glyph| glyph.text().to_owned())
    }

    /// The name for `AccessKit` and translated strings. Always positional,
    /// whatever the pad type (ADR-0024 §5.4).
    #[must_use]
    pub fn accessible_name(self, control: PadControl) -> String {
        let _ = self;
        control.position_name()
    }
}

/// A semantic UI action (ADR-0024 §5.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadAction {
    Up,
    Down,
    Left,
    Right,
    /// South: select.
    Confirm,
    /// East: back.
    Back,
    /// West: details.
    Details,
    /// North: search.
    Search,
    /// Left shoulder: previous tab or system shelf.
    PrevTab,
    /// Right shoulder: next tab or system shelf.
    NextTab,
    /// Left trigger: page up, or the previous letter on Search.
    PagePrev,
    /// Right trigger: page down, or the next letter on Search.
    PageNext,
    /// Start: the Home menu.
    Menu,
    /// Guide, or the Select+Start chord: the quick menu.
    QuickMenu,
    /// Guide held for a second: from the desktop library, enter the living
    /// room. Sent once per hold, after [`PadAction::QuickMenu`].
    QuickMenuHold,
    /// Right stick past its dead zone, sent every frame while deflected:
    /// `x` right and `y` down, each in `-1.0..=1.0` after the dead zone.
    Scroll(f32, f32),
}

impl PadAction {
    /// The control a hint names for this action. Directions name the D-pad;
    /// the quick menu names Guide, whose chord fallback a hint spells out.
    #[must_use]
    pub const fn control(self) -> PadControl {
        match self {
            Self::Up | Self::Down | Self::Left | Self::Right => PadControl::DPad,
            Self::Confirm => PadControl::South,
            Self::Back => PadControl::East,
            Self::Details => PadControl::West,
            Self::Search => PadControl::North,
            Self::PrevTab => PadControl::LeftShoulder,
            Self::NextTab => PadControl::RightShoulder,
            Self::PagePrev => PadControl::LeftTrigger,
            Self::PageNext => PadControl::RightTrigger,
            Self::Menu => PadControl::Start,
            Self::QuickMenu | Self::QuickMenuHold => PadControl::Guide,
            Self::Scroll(..) => PadControl::RightStick,
        }
    }

    /// A direction that moves focus.
    #[must_use]
    pub const fn is_direction(self) -> bool {
        matches!(self, Self::Up | Self::Down | Self::Left | Self::Right)
    }
}

/// One semantic action from one pad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadActionEvent {
    pub device: PadDeviceId,
    /// The glyphs hints should use now: the UI-owning pad's (ADR-0024
    /// §5.1.3), which may differ from `device`'s.
    pub glyphs: PadGlyphSet,
    pub action: PadAction,
    /// A held direction repeating (ADR-0024 §5.2).
    pub repeat: bool,
    pub pressed: bool,
}

fn actions_key() -> egui::Id {
    egui::Id::unique("top-ui pad actions of this pass")
}

fn glyphs_key() -> egui::Id {
    egui::Id::unique("top-ui owning pad glyphs")
}

/// Record the pass's pad actions for [`pad_actions`] and keep the latest
/// glyph set for [`pad_glyphs`].
pub(crate) fn remember(data: &mut egui::util::IdTypeMap, actions: Vec<PadActionEvent>) {
    if let Some(last) = actions.last() {
        data.insert_temp(glyphs_key(), last.glyphs);
    }
    data.insert_temp(actions_key(), actions);
}

/// The pad actions delivered to this pass, in order.
#[must_use]
pub fn pad_actions(ctx: &egui::Context) -> Vec<PadActionEvent> {
    ctx.data(|data| data.get_temp::<Vec<PadActionEvent>>(actions_key()))
        .unwrap_or_default()
}

/// The glyph set of the pad that last sent an action, which the host keeps
/// equal to the UI-owning pad's. [`PadGlyphSet::Generic`] before any.
#[must_use]
pub fn pad_glyphs(ctx: &egui::Context) -> PadGlyphSet {
    ctx.data(|data| data.get_temp::<PadGlyphSet>(glyphs_key()))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_glyphs_follow_each_family() {
        use PadControl::{East, North, South, West};
        let letters =
            |set: PadGlyphSet| [South, East, West, North].map(|c| set.glyph(c).map(PadGlyph::text));
        assert_eq!(
            letters(PadGlyphSet::Xbox),
            [Some("A"), Some("B"), Some("X"), Some("Y")]
        );
        assert_eq!(
            letters(PadGlyphSet::Switch),
            [Some("B"), Some("A"), Some("Y"), Some("X")]
        );
        assert_eq!(
            [South, East, West, North].map(|c| PadGlyphSet::PlayStation.glyph(c)),
            [
                Some(PadGlyph::Cross),
                Some(PadGlyph::Circle),
                Some(PadGlyph::Square),
                Some(PadGlyph::Triangle)
            ]
        );
        assert_eq!(letters(PadGlyphSet::Generic), [None; 4]);
    }

    #[test]
    fn unknown_pads_and_screen_readers_name_controls_by_position() {
        for control in PadControl::ALL {
            let name = control.position_name();
            assert_ne!(name, control.message_id(), "{control:?} has no message");
            assert_eq!(PadGlyphSet::Generic.label(control), name);
            for set in [
                PadGlyphSet::Xbox,
                PadGlyphSet::PlayStation,
                PadGlyphSet::Switch,
                PadGlyphSet::Generic,
            ] {
                assert_eq!(set.accessible_name(control), name);
            }
        }
        assert_eq!(PadControl::South.position_name(), "South button");
        assert_eq!(PadGlyphSet::Xbox.label(PadControl::South), "A");
        assert_eq!(PadGlyphSet::Xbox.label(PadControl::Guide), "Guide button");
    }

    #[test]
    fn actions_map_to_the_adr_button_table() {
        assert_eq!(PadAction::Confirm.control(), PadControl::South);
        assert_eq!(PadAction::Back.control(), PadControl::East);
        assert_eq!(PadAction::Details.control(), PadControl::West);
        assert_eq!(PadAction::Search.control(), PadControl::North);
        assert_eq!(PadAction::PrevTab.control(), PadControl::LeftShoulder);
        assert_eq!(PadAction::NextTab.control(), PadControl::RightShoulder);
        assert_eq!(PadAction::PagePrev.control(), PadControl::LeftTrigger);
        assert_eq!(PadAction::PageNext.control(), PadControl::RightTrigger);
        assert_eq!(PadAction::Menu.control(), PadControl::Start);
        assert_eq!(PadAction::QuickMenu.control(), PadControl::Guide);
        assert_eq!(PadAction::Scroll(0., 1.).control(), PadControl::RightStick);
        assert!(PadAction::Left.is_direction());
        assert!(!PadAction::Confirm.is_direction());
    }
}
