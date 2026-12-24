// SPDX-License-Identifier: MPL-2.0
//! Host bindings for each device type on each physical port.
use super::{Button, Control, Layout, SC_KEYS, SC_RESET};
use std::collections::{BTreeMap, BTreeSet};

/// The action names of a twelve-key keypad, in [`super::JAG_KEYPAD_LEGENDS`] order.
const KEYPAD_NAMES: [&str; 12] = [
    "Keypad 1", "Keypad 2", "Keypad 3", "Keypad 4", "Keypad 5", "Keypad 6", "Keypad 7", "Keypad 8",
    "Keypad 9", "Keypad *", "Keypad 0", "Keypad #",
];

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Profile {
    Md3,
    Md6,
    TeamPlayer,
    EaTap,
    TenKey,
    Ps2Keyboard,
    SegaMouse,
    MegaMouse,
    Menacer,
    Justifier,
    SaturnKeyboard,
    XbandKeyboard,
    SmsPad,
    GgPad,
    SgPad,
    Paddle,
    SportsPad,
    Phaser,
    ScKeyboard,
    NeoGeoMahjong,
    NeoGeoIrrMaze,
    NeoGeoKizuna4p,
    NeoGeoDial,
    SnesPad,
    SnesMultitap,
    NesPad,
    NesFourScore,
    NesHori4p,
    PcePad,
    PceMultitap,
    PcfxPad,
    PcfxMouse,
    /// The twelve keys of a Jaguar pad. Its directions and buttons are the
    /// Jaguar binding layout.
    JagKeypad,
    /// The twelve keys of a `ColecoVision` controller. Its stick and buttons
    /// are the `ColecoVision` binding layout.
    ColecoKeypad,
    Activator,
    /// The membrane keyboard of the Odyssey² family.
    Odyssey2Keyboard,
}

impl Profile {
    pub const ALL: [Self; 35] = [
        Self::Md3,
        Self::Md6,
        Self::TeamPlayer,
        Self::EaTap,
        Self::TenKey,
        Self::Ps2Keyboard,
        Self::SegaMouse,
        Self::MegaMouse,
        Self::Menacer,
        Self::Justifier,
        Self::SaturnKeyboard,
        Self::XbandKeyboard,
        Self::SmsPad,
        Self::GgPad,
        Self::SgPad,
        Self::Paddle,
        Self::SportsPad,
        Self::Phaser,
        Self::ScKeyboard,
        Self::NeoGeoMahjong,
        Self::NeoGeoIrrMaze,
        Self::NeoGeoKizuna4p,
        Self::NeoGeoDial,
        Self::SnesPad,
        Self::SnesMultitap,
        Self::NesPad,
        Self::NesFourScore,
        Self::NesHori4p,
        Self::PcePad,
        Self::PceMultitap,
        Self::PcfxPad,
        Self::PcfxMouse,
        Self::JagKeypad,
        Self::ColecoKeypad,
        Self::Activator,
        Self::Odyssey2Keyboard,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Md3 => "Mega Drive 3-button pad",
            Self::Ps2Keyboard => "PS/2 keyboard (D0/D1 or D2/D3 adapter)",
            Self::TenKey => "Mega Anser Ten Key Pad",
            Self::EaTap => "EA 4 Way Play (uses both ports)",
            Self::TeamPlayer => "Team Player (4 pads)",
            Self::Md6 => "Mega Drive 6-button pad",
            Self::SegaMouse => "Sega Mouse",
            Self::MegaMouse => "Mega Mouse",
            Self::Menacer => "Menacer",
            Self::Justifier => "Justifier",
            Self::SaturnKeyboard => "Saturn keyboard (via adapter)",
            Self::XbandKeyboard => "XBAND keyboard",
            Self::SmsPad => "Master System pad",
            Self::GgPad => "Game Gear pad",
            Self::SgPad => "SG-1000 / SC-3000 pad",
            Self::Paddle => "Paddle controller",
            Self::SportsPad => "Sports Pad",
            Self::Phaser => "Light Phaser",
            Self::ScKeyboard => "SC-3000 keyboard",
            Self::NeoGeoMahjong => "Neo Geo mahjong panel",
            Self::NeoGeoIrrMaze => "Irritating Maze trackball",
            Self::NeoGeoKizuna4p => "Kizuna 4P adapter (NEO-FTC1B)",
            Self::NeoGeoDial => "Pop 'n Bounce dial",
            Self::SnesPad => "SNES Controller",
            Self::SnesMultitap => "Super Multitap (Players 2–5)",
            Self::NesPad => "NES / Famicom Controller",
            Self::NesFourScore => "Four Score (Players 1–4)",
            Self::NesHori4p => "Hori 4 Players Adapter (Players 3–6)",
            Self::PcePad => "PC Engine Controller",
            Self::PceMultitap => "TurboTap (Players 2–5)",
            Self::PcfxPad => "PC-FX pad",
            Self::PcfxMouse => "PC-FX mouse",
            Self::JagKeypad => "Jaguar keypad",
            Self::ColecoKeypad => "ColecoVision keypad",
            Self::Activator => "Activator",
            Self::Odyssey2Keyboard => "Odyssey² / Videopac keyboard",
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Md3 => "md3",
            Self::Md6 => "md6",
            Self::TeamPlayer => "team-player",
            Self::EaTap => "ea-tap",
            Self::TenKey => "ten-key",
            Self::Ps2Keyboard => "ps2",
            Self::SegaMouse => "sega-mouse",
            Self::MegaMouse => "mega-mouse",
            Self::Menacer => "menacer",
            Self::Justifier => "justifier",
            Self::SaturnKeyboard => "saturn-keyboard",
            Self::XbandKeyboard => "xband-keyboard",
            Self::SmsPad => "sms-pad",
            Self::GgPad => "gg-pad",
            Self::SgPad => "sg-pad",
            Self::Paddle => "paddle",
            Self::SportsPad => "sports-pad",
            Self::Phaser => "light-phaser",
            Self::ScKeyboard => "sc-keyboard",
            Self::NeoGeoMahjong => "neogeo-mahjong",
            Self::NeoGeoIrrMaze => "neogeo-irrmaze",
            Self::NeoGeoKizuna4p => "neogeo-kizuna4p",
            Self::NeoGeoDial => "neogeo-dial",
            Self::SnesPad => "snes-pad",
            Self::SnesMultitap => "snes-multitap",
            Self::NesPad => "nes-pad",
            Self::NesFourScore => "nes-four-score",
            Self::NesHori4p => "nes-hori-4p",
            Self::PcePad => "pce-pad",
            Self::PceMultitap => "pce-multitap",
            Self::PcfxPad => "pcfx-pad",
            Self::PcfxMouse => "pcfx-mouse",
            Self::JagKeypad => "jag-keypad",
            Self::ColecoKeypad => "coleco-keypad",
            Self::Activator => "activator",
            Self::Odyssey2Keyboard => "odyssey2-keyboard",
        }
    }

    #[must_use]
    pub const fn attached(layout: Layout, device: Option<u32>, discrete: bool) -> Option<Self> {
        match (layout, device) {
            (Layout::MegaDrive, Some(1 | 257)) => Some(Self::Md3),
            (Layout::MegaDrive, Some(top_session::MD_TEAM_PLAYER)) => Some(Self::TeamPlayer),
            (Layout::MegaDrive, Some(top_session::MD_EA_TAP)) => Some(Self::EaTap),
            (Layout::MegaDrive, Some(top_session::MD_TEN_KEY)) => Some(Self::TenKey),
            (Layout::MegaDrive, Some(top_session::MD_ACTIVATOR)) => Some(Self::Activator),
            (Layout::MegaDrive, Some(top_session::MD_PS2_LOW | top_session::MD_PS2_HIGH)) => {
                Some(Self::Ps2Keyboard)
            }
            (Layout::MegaDrive, Some(513)) => Some(Self::Md6),
            (Layout::MegaDrive, Some(top_session::MD_SEGA_MOUSE)) => Some(Self::SegaMouse),
            (Layout::MegaDrive, Some(top_session::MD_MEGA_MOUSE)) => Some(Self::MegaMouse),
            (Layout::MegaDrive, Some(top_session::MD_SATURN_KEYBOARD)) => {
                Some(Self::SaturnKeyboard)
            }
            (Layout::MegaDrive, Some(top_session::MD_XBAND_KEYBOARD))
            | (Layout::Snes, Some(top_session::SNES_XBAND_KEYBOARD)) => Some(Self::XbandKeyboard),
            (Layout::MegaDrive, Some(260)) => Some(Self::Menacer),
            (Layout::MegaDrive, Some(516 | 772)) => Some(Self::Justifier),
            (Layout::MasterSystem, Some(1)) if discrete => Some(Self::SgPad),
            (Layout::MasterSystem, Some(1)) => Some(Self::SmsPad),
            (Layout::MasterSystem, Some(top_session::SMS_PHASER)) => Some(Self::Phaser),
            (Layout::MasterSystem, Some(top_session::SMS_PADDLE)) => Some(Self::Paddle),
            (Layout::MasterSystem, Some(top_session::SMS_SPORTS_PAD)) => Some(Self::SportsPad),
            (Layout::GameGear, _) => Some(Self::GgPad),
            (Layout::NeoGeo, Some(top_session::NEOGEO_MAHJONG)) => Some(Self::NeoGeoMahjong),
            (Layout::NeoGeo, Some(top_session::NEOGEO_IRRMAZE_TRACKBALL)) => {
                Some(Self::NeoGeoIrrMaze)
            }
            (Layout::NeoGeo, Some(top_session::NEOGEO_KIZUNA_4P)) => Some(Self::NeoGeoKizuna4p),
            (Layout::NeoGeo, Some(top_session::NEOGEO_POPBOUNCE_DIAL)) => Some(Self::NeoGeoDial),
            (Layout::Snes, Some(top_session::SNES_JOYPAD)) => Some(Self::SnesPad),
            (Layout::Snes, Some(top_session::SNES_MULTITAP)) => Some(Self::SnesMultitap),
            (Layout::Nes, Some(top_session::NES_JOYPAD)) => Some(Self::NesPad),
            (Layout::Nes, Some(top_session::NES_FOUR_SCORE)) => Some(Self::NesFourScore),
            (Layout::Nes, Some(top_session::NES_HORI_4P)) => Some(Self::NesHori4p),
            // Player 1 maps the same pad rows whatever is in the socket.
            (Layout::PcEngine, Some(_)) => Some(Self::PcePad),
            (Layout::PcFx, Some(top_session::PCFX_PAD)) => Some(Self::PcfxPad),
            (Layout::PcFx, Some(top_session::PCFX_MOUSE)) => Some(Self::PcfxMouse),
            // Standard pad, Team Tap and the two rotaries all have a keypad.
            (Layout::Jaguar, Some(1..=4)) => Some(Self::JagKeypad),
            // The steering wheel is the only unit without keys.
            (
                Layout::ColecoVision,
                Some(
                    top_session::coleco::COLECO_HAND
                    | top_session::coleco::COLECO_SUPER_ACTION
                    | top_session::coleco::COLECO_ROLLER,
                ),
            ) => Some(Self::ColecoKeypad),
            _ => None,
        }
    }

    #[must_use]
    pub const fn is_md_keyboard(self) -> bool {
        matches!(
            self,
            Self::SaturnKeyboard | Self::Ps2Keyboard | Self::XbandKeyboard
        )
    }

    fn multitap_actions(
        base: Self,
        exclude_action: Option<u16>,
    ) -> Vec<(u16, &'static str, Option<u16>)> {
        (0..4)
            .flat_map(|socket| {
                base.actions()
                    .into_iter()
                    .filter(move |&(action, _, _)| exclude_action != Some(action))
                    .map(move |(action, name, usage)| (16 * socket + action, name, usage))
            })
            .collect()
    }

    /// Stable guest action IDs. Keyboard actions also carry their default USB usage.
    #[must_use]
    #[allow(clippy::too_many_lines)] // One action table per profile.
    pub fn actions(self) -> Vec<(u16, &'static str, Option<u16>)> {
        use Button::{Down, Left, Right, Start, Up};
        let pad = |button: Button, name| (button as u16, name, None);
        let mut rows = vec![
            pad(Up, "Up"),
            pad(Down, "Down"),
            pad(Left, "Left"),
            pad(Right, "Right"),
        ];
        match self {
            Self::JagKeypad | Self::ColecoKeypad => (super::JAG_KEYPAD_FIRST..)
                .zip(KEYPAD_NAMES)
                .enumerate()
                .map(|(key, (action, name))| (action, name, super::jag_keypad_key(0, key)))
                .collect(),
            Self::Odyssey2Keyboard => super::odyssey2::actions(),
            Self::TenKey => top_host_api::keyboard::TEN_KEYS
                .iter()
                .map(|&(bit, name, usage, _)| (bit, name, Some(usage)))
                .collect(),
            Self::Activator => top_host_api::keyboard::ACTIVATOR
                .iter()
                .map(|&(bit, name, usage, _)| (bit, name, Some(usage)))
                .collect(),
            Self::TeamPlayer | Self::EaTap | Self::NeoGeoKizuna4p => {
                Self::multitap_actions(Self::Md6, None)
            }
            Self::SnesPad => {
                rows.extend([
                    pad(Button::B, "B"),
                    pad(Button::Y, "Y"),
                    pad(Button::A, "A"),
                    pad(Button::X, "X"),
                    pad(Button::L, "L"),
                    pad(Button::R, "R"),
                    pad(Start, "Start"),
                    pad(Button::Select, "Select"),
                ]);
                rows
            }
            Self::PcfxPad => {
                rows.extend([
                    pad(Button::A, "I"),
                    pad(Button::B, "II"),
                    pad(Button::Y, "III"),
                    pad(Button::X, "IV"),
                    pad(Button::L, "V"),
                    pad(Button::R, "VI"),
                    pad(Button::Select, "Select"),
                    pad(Start, "Run"),
                    (12, "MODE 1", None),
                    (13, "MODE 2", None),
                ]);
                rows
            }
            Self::NesPad => {
                rows.extend([
                    pad(Button::B, "B"),
                    pad(Button::A, "A"),
                    pad(Button::Select, "Select"),
                    pad(Start, "Start"),
                    pad(Button::X, "Mic (P2)"),
                ]);
                rows
            }
            Self::SnesMultitap => Self::multitap_actions(Self::SnesPad, None),
            Self::PcePad => {
                rows.extend([
                    pad(Button::B, "II"),
                    pad(Button::A, "I"),
                    pad(Button::Select, "Select"),
                    pad(Start, "Run"),
                    pad(Button::Y, "III"),
                    pad(Button::L, "IV"),
                    pad(Button::X, "V"),
                    pad(Button::R, "VI"),
                ]);
                rows
            }
            Self::PceMultitap => Self::multitap_actions(Self::PcePad, None),
            Self::NesFourScore | Self::NesHori4p => {
                Self::multitap_actions(Self::NesPad, Some(Button::X as u16))
            }
            Self::NeoGeoMahjong => NEOGEO_MAHJONG_KEYS
                .iter()
                .map(|&(action, name, usage)| (action, name, Some(usage)))
                .collect(),
            Self::Md3 | Self::Md6 => {
                rows.extend([
                    pad(Button::Y, "A"),
                    pad(Button::B, "B"),
                    pad(Button::A, "C"),
                    pad(Start, "Start"),
                ]);
                if self == Self::Md6 {
                    rows.extend([
                        pad(Button::L, "X"),
                        pad(Button::X, "Y"),
                        pad(Button::R, "Z"),
                        pad(Button::Select, "Mode"),
                    ]);
                }
                rows
            }
            Self::SgPad | Self::SmsPad | Self::GgPad => {
                rows.extend([pad(Button::B, "Button 1"), pad(Button::A, "Button 2")]);
                if self == Self::GgPad {
                    rows.push(pad(Start, "Start"));
                }
                rows
            }
            Self::SaturnKeyboard | Self::Ps2Keyboard | Self::XbandKeyboard => {
                top_host_api::keyboard::SATURN_KEYS
                    .iter()
                    .map(|&(usage, _, code)| (u16::from(code), "", Some(usage)))
                    .collect()
            }
            Self::ScKeyboard => (0u16..)
                .zip(SC_KEYS)
                .flat_map(|(row, keys)| {
                    (0u16..)
                        .zip(keys)
                        .filter(|(_, usage)| *usage != 0)
                        .map(move |(bit, usage)| (row * 16 + bit, "", Some(usage)))
                })
                .chain([(u16::from(SC_RESET), "Reset", Some(0x4c))])
                .collect(),
            _ => {
                let names: &[&str] = match self {
                    Self::SegaMouse | Self::PcfxMouse => &["Left button", "Right button"],
                    Self::MegaMouse => &["Left button", "Right button", "Middle button", "Start"],
                    Self::Menacer => &["B", "Trigger / A", "C", "Start"],
                    Self::Justifier => &["Trigger", "Start"],
                    Self::SportsPad => &["Button 1", "Button 2"],
                    Self::Phaser => &["Trigger"],
                    Self::NeoGeoIrrMaze => &["P1 A", "P1 B", "P2 A", "P2 B"],
                    Self::NeoGeoDial => &["Button 1"],
                    _ => &["Fire"],
                };
                (0..)
                    .zip(names)
                    .map(|(bit, &name)| (bit, name, None))
                    .collect()
            }
        }
    }

    #[must_use]
    pub fn option_key(self, port: usize, action: u16) -> String {
        format!("input.{}.{port}.{action}", self.key())
    }
}

/// Arcade Neo Geo mahjong panel key actions: `(action_id, label, default_usb_usage)`.
/// `action_id = row * 8 + bit` (S-NG-MVS quirk 16).
pub(super) const NEOGEO_MAHJONG_KEYS: &[(u16, &str, u16)] = &[
    (0, "A", 0x04),
    (1, "B", 0x05),
    (2, "C", 0x06),
    (3, "D", 0x07),
    (4, "E", 0x08),
    (5, "F", 0x09),
    (6, "G", 0x0a),
    (8, "H", 0x0b),
    (9, "I", 0x0c),
    (10, "J", 0x0d),
    (11, "K", 0x0e),
    (12, "L", 0x0f),
    (13, "M", 0x10),
    (14, "N", 0x11),
    (16, "PON", 0x12),
    (17, "CHI", 0x13),
    (18, "KAN", 0x14),
    (19, "RON", 0x15),
    (20, "REACH", 0x16),
];

#[derive(Clone, Debug, Default)]
pub struct ProfileBindings {
    pub devices: BTreeMap<(usize, Profile), BTreeMap<u16, Option<Control>>>,
    /// Complete per-player pad rows for device types with their own layout.
    pub pads: BTreeMap<Profile, Vec<super::Binding>>,
}

impl ProfileBindings {
    /// The pad rows sampled on the two ports. Host shortcut conflict reporting
    /// uses this same projection. Console Pause and Reset stay on the base map.
    #[must_use]
    pub fn active_pads(
        &self,
        base: &[super::Binding],
        profiles: [Option<Profile>; 2],
    ) -> Vec<super::Binding> {
        let mut active = base.to_vec();
        for (port, profile) in profiles.into_iter().enumerate() {
            let Some(profile) = profile else { continue };
            let port_id = [super::Port::One, super::Port::Two][port];
            if let Some(rows) = self.pads.get(&profile) {
                let on_pad = |row: &super::Binding| {
                    row.port == port_id
                        && !(matches!(profile, Profile::SgPad | Profile::SmsPad)
                            && matches!(row.button, Button::Start | Button::Select))
                };
                active.retain(|row| !on_pad(row));
                active.extend(rows.iter().filter(|row| on_pad(row)).cloned());
            } else if profile == Profile::GgPad
                && let Some(rows) = self.devices.get(&(port, profile))
            {
                for button in super::BUTTONS {
                    if let Some(control) = rows.get(&(button as u16)) {
                        active.retain(|row| row.port != port_id || row.button != button);
                        if let Some(control) = control {
                            active.push(super::Binding::new(*control, port_id, button));
                        }
                    }
                }
            }
        }
        active
    }

    pub(super) fn buttons(
        &self,
        port: usize,
        profile: Option<Profile>,
        mut levels: u16,
        held: &BTreeSet<Control>,
        capture: bool,
    ) -> u16 {
        if let Some(rows) = profile.and_then(|profile| self.devices.get(&(port, profile))) {
            for (&bit, &control) in rows {
                if bit < 16 {
                    levels &= !(1 << bit);
                    if control.is_some_and(|control| {
                        (!capture || !control.is_key()) && held.contains(&control)
                    }) {
                        levels |= 1 << bit;
                    }
                }
            }
        }
        levels
    }

    pub(super) fn pointer(
        &self,
        port: usize,
        profile: Option<Profile>,
        levels: u8,
        held: &BTreeSet<Control>,
    ) -> u8 {
        self.buttons(port, profile, u16::from(levels), held, false)
            .to_le_bytes()[0]
    }

    pub(super) fn keyboard_code(&self, port: usize, profile: Profile, usage: u16) -> Option<u8> {
        let map = self.devices.get(&(port, profile));
        if let Some((&code, _)) = map.and_then(|rows| {
            rows.iter()
                .find(|(_, control)| **control == Some(Control::Key(usage)))
        }) {
            return u8::try_from(code).ok();
        }
        top_host_api::keyboard::saturn_code(usage)
            .filter(|&code| !map.is_some_and(|rows| rows.contains_key(&u16::from(code))))
    }
}
