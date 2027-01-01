// SPDX-License-Identifier: MPL-2.0
use std::fmt::Write as _;
use top_activity::{Area, Level};
use top_i18n::t;
use top_platform_sdl::{key_label, ui_key_for_usage};
use top_runtime::{
    Command,
    input::{self, Control, Layout},
};
use top_ui::{
    Modifiers, PadControl, PadDeviceId, PadGlyphSet,
    game_list::System,
    settings::{
        AssignedPad, BindingEdit, BindingTarget, Conflict, ConflictChoice, ControlsPage, HotkeyRow,
        PlayerCard,
        controls_model::{assign_slot, control_badge, player_title, swap_slots},
    },
    shell::{Hotkey, KeyboardShortcut},
};

use super::{
    Desktop,
    declared_controls::{Scope, replace_card},
    input_profiles_pads as pads,
};
use crate::library;

/// A capture moved a control away from other rows (UX-A10). The page
/// offers to swap the rows' controls or to keep the control on both.
pub(super) struct PendingConflict {
    layout: Layout,
    game: Option<String>,
    control: Control,
    /// The captured row.
    row: (input::Port, input::Button),
    /// The rows the control left.
    others: Vec<(input::Port, input::Button)>,
    /// The captured row's controls of the same kind before the capture.
    previous: Vec<Control>,
    message: String,
}

/// One keyboard device of the running game eligible for typing mode
/// (ADR-0067 §4.2 H4, §4.4 H13).
pub(super) struct TypingEntry {
    pub(super) device: top_ui::shell::TypingDevice,
    pub(super) keys: input::TypingKeys,
    pub(super) characters: &'static [top_host_api::keys::Stroke],
    pub(super) start: bool,
}

/// The controller each player port's pad rows name: the first one found
/// on the port, by binding order.
fn port_slots(bindings: &[input::Binding]) -> [Option<u8>; 2] {
    let mut slots = [None; 2];
    for binding in bindings {
        if let Control::Gamepad(slot, _) = binding.control
            && let Some(entry) = slots.get_mut(binding.port as usize)
            && entry.is_none()
        {
            *entry = Some(slot);
        }
    }
    slots
}

/// Move each port's pad rows from its controller in `before` to the one in
/// `after`. Controls of other controllers and keys stay as they are.
fn reslot(bindings: &mut [input::Binding], before: &[Option<u8>], after: &[Option<u8>]) {
    for binding in bindings {
        let port = binding.port as usize;
        if let Control::Gamepad(slot, button) = binding.control
            && before.get(port) == Some(&Some(slot))
            && let Some(&Some(to)) = after.get(port)
        {
            binding.control = Control::Gamepad(to, button);
        }
    }
}

/// The physical control a `RetroPad` position is, for glyph badges.
pub(super) const fn pad_control(button: input::Button) -> PadControl {
    match button {
        input::Button::B => PadControl::South,
        input::Button::A => PadControl::East,
        input::Button::Y => PadControl::West,
        input::Button::X => PadControl::North,
        input::Button::Select => PadControl::Back,
        input::Button::Start => PadControl::Start,
        input::Button::Up | input::Button::Down | input::Button::Left | input::Button::Right => {
            PadControl::DPad
        }
        input::Button::L => PadControl::LeftShoulder,
        input::Button::R => PadControl::RightShoulder,
        input::Button::L2 => PadControl::LeftTrigger,
        input::Button::R2 => PadControl::RightTrigger,
        input::Button::L3 => PadControl::LeftStick,
        input::Button::R3 => PadControl::RightStick,
    }
}

/// The Atari 2600 devices whose buttons mean something different.
#[derive(Clone, Copy, PartialEq)]
enum A26Device {
    Nothing,
    Joystick,
    Paddles,
    Driving,
    Keypad,
    MegaDrivePad,
    /// A Booster Grip or a Joystick 2B+.
    TwoButtons,
    /// A Trak-Ball, an Atari mouse or an Amiga mouse.
    Pointer,
    /// The `CompuMate` keyboard, which fills both jacks.
    CompuMate,
    MindLink,
    LightGun,
}

fn a26_device(code: u8) -> Option<A26Device> {
    Some(match u32::from(code) {
        top_session::A2600_JOYSTICK => A26Device::Joystick,
        top_session::A2600_PADDLES => A26Device::Paddles,
        top_session::A2600_DRIVING => A26Device::Driving,
        top_session::A2600_KEYPAD => A26Device::Keypad,
        top_session::A2600_MEGA_DRIVE_PAD => A26Device::MegaDrivePad,
        top_session::A2600_BOOSTER_GRIP | top_session::A2600_JOYSTICK_2B => A26Device::TwoButtons,
        top_session::A2600_TRACKBALL
        | top_session::A2600_ATARI_MOUSE
        | top_session::A2600_AMIGA_MOUSE => A26Device::Pointer,
        top_session::A2600_COMPUMATE => A26Device::CompuMate,
        top_session::A2600_MINDLINK => A26Device::MindLink,
        top_session::A2600_LIGHT_GUN => A26Device::LightGun,
        0 | 8 | 9 => A26Device::Nothing,
        _ => return None,
    })
}

/// What each row of an Atari 2600 jack means for a device, and whether the
/// device uses it. Rows are in page order: Up, Down, Left, Right, Fire,
/// Button 2 and Button 3.
fn a26_rows(device: A26Device) -> ([&'static str; 7], [bool; 7]) {
    match device {
        A26Device::Paddles => (
            [
                "Paddle 2 left",
                "Paddle 2 right",
                "Paddle 1 left",
                "Paddle 1 right",
                "Paddle 1 fire",
                "Paddle 2 fire",
                "Button 3",
            ],
            [true, true, true, true, true, true, false],
        ),
        A26Device::Driving => (
            [
                "Up",
                "Down",
                "Turn left",
                "Turn right",
                "Fire",
                "Button 2",
                "Button 3",
            ],
            [false, false, true, true, true, false, false],
        ),
        A26Device::Pointer => (
            [
                "Move up",
                "Move down",
                "Move left",
                "Move right",
                "Button",
                "Button 2",
                "Button 3",
            ],
            [true, true, true, true, true, false, false],
        ),
        A26Device::MindLink => (
            [
                "Up",
                "Down",
                "Sensor lower",
                "Sensor higher",
                "Button",
                "Button 2",
                "Button 3",
            ],
            [false, false, true, true, true, false, false],
        ),
        A26Device::LightGun => (
            [
                "Up", "Down", "Left", "Right", "Trigger", "Button 2", "Button 3",
            ],
            [false, false, false, false, true, false, false],
        ),
        A26Device::Keypad | A26Device::Nothing | A26Device::CompuMate => (
            [
                "Up", "Down", "Left", "Right", "Fire", "Button 2", "Button 3",
            ],
            [false; 7],
        ),
        A26Device::Joystick => (
            [
                "Up", "Down", "Left", "Right", "Fire", "Button 2", "Button 3",
            ],
            [true, true, true, true, true, false, false],
        ),
        A26Device::MegaDrivePad => (
            ["Up", "Down", "Left", "Right", "B", "C", "Button 3"],
            [true, true, true, true, true, true, false],
        ),
        A26Device::TwoButtons => (
            [
                "Up", "Down", "Left", "Right", "Fire", "Button 2", "Button 3",
            ],
            [true; 7],
        ),
    }
}

/// Whether a 7800 controller is moved by the mouse, one jack at a time.
fn uses_the_mouse(device: u32) -> bool {
    matches!(
        device,
        input::A7800_PADDLES
            | input::A7800_DRIVING
            | input::A7800_TRACKBALL
            | input::A7800_ST_MOUSE
            | input::A7800_AMIGA_MOUSE
    )
}

/// Name a 7800 jack's rows for its controller and drop the rows it has not.
fn describe_a7800_jack(
    device: u32,
    mouse_taken: bool,
    section: &mut top_ui::settings::PortBindings,
) {
    if device == input::A7800_SNES2ATARI {
        // The pad's two face buttons read by their SNES names here.
        for (row, name) in section.rows.iter_mut().skip(4).zip(["B", "A"]) {
            row.action = name.into();
        }
        section.title.push_str(" · SNES pad on the adapter");
        return;
    }
    section.rows.truncate(6);
    // The mouse follows the first jack that can use it.
    let (kind, note) = match device {
        input::A7800_PADDLES if mouse_taken => (
            Some(A26Device::Paddles),
            " · direction keys turn the paddles; the mouse is on the left jack",
        ),
        input::A7800_DRIVING if mouse_taken => (
            Some(A26Device::Driving),
            " · direction keys turn the wheel; the mouse is on the left jack",
        ),
        input::A7800_TRACKBALL | input::A7800_ST_MOUSE | input::A7800_AMIGA_MOUSE
            if mouse_taken =>
        {
            (
                Some(A26Device::Pointer),
                " · direction keys move it; the mouse is on the left jack",
            )
        }
        input::A7800_PADDLES => (
            Some(A26Device::Paddles),
            " · mouse turns paddle 1, buttons fire",
        ),
        input::A7800_DRIVING => (Some(A26Device::Driving), " · mouse turns the wheel"),
        input::A7800_KEYPAD => (
            Some(A26Device::Keypad),
            " · fixed keys: 1–9, 0, [ for *, ] for #",
        ),
        input::A7800_TRACKBALL | input::A7800_ST_MOUSE | input::A7800_AMIGA_MOUSE => (
            Some(A26Device::Pointer),
            " · mouse or direction keys move it, buttons press its button",
        ),
        input::A7800_LIGHT_GUN => (None, " · mouse aims and fires"),
        input::A7800_ATARIVOX => (None, " · saves only, nothing to press"),
        0 => (None, " · nothing to press here"),
        _ => (None, ""),
    };
    if let Some(kind) = kind {
        let (names, active) = a26_rows(kind);
        for ((row, name), active) in section.rows.iter_mut().zip(names).zip(active) {
            row.action = name.into();
            row.inactive = !active;
        }
    } else if device == input::A7800_LIGHT_GUN {
        for (index, row) in section.rows.iter_mut().enumerate() {
            row.inactive = index != 4;
            if index == 4 {
                row.action = "Trigger".into();
            }
        }
    } else if matches!(device, 0 | input::A7800_ATARIVOX) {
        for row in &mut section.rows {
            row.inactive = true;
        }
    }
    section.title.push_str(note);
}

pub(super) fn input_layout_or_default(family: Option<top_content::Family>) -> Layout {
    family.map_or(Layout::MegaDrive, input_layout)
}

const fn input_layout(family: top_content::Family) -> Layout {
    match family {
        top_content::Family::S32x | top_content::Family::MegaDrive => Layout::MegaDrive,
        top_content::Family::Lynx => Layout::Lynx,
        top_content::Family::Gamecom => Layout::Gamecom,
        top_content::Family::Odyssey2 => Layout::Odyssey2,
        top_content::Family::Jaguar => Layout::Jaguar,
        top_content::Family::GameBoy | top_content::Family::GameBoyColor => Layout::GameBoy,
        top_content::Family::GameBoyAdvance => Layout::GameBoyAdvance,
        top_content::Family::MasterSystem
        | top_content::Family::Sg1000
        | top_content::Family::Sc3000 => Layout::MasterSystem,
        top_content::Family::GameGear => Layout::GameGear,
        top_content::Family::NeoGeoCd => Layout::NeoGeoCd,
        top_content::Family::Pcfx => Layout::PcFx,
        top_content::Family::NeoGeo => Layout::NeoGeo,
        top_content::Family::Atari2600 => Layout::Atari2600,
        top_content::Family::Atari7800 => Layout::Atari7800,
        top_content::Family::NeoGeoPocket | top_content::Family::NeoGeoPocketColor => {
            Layout::NeoGeoPocket
        }
        top_content::Family::Snes | top_content::Family::Tdo => Layout::Snes,
        top_content::Family::PcEngine | top_content::Family::SuperGrafx => Layout::PcEngine,
        top_content::Family::Nes | top_content::Family::Fds => Layout::Nes,
        // A family without an older layout declares its ports and controls
        // (ADR-0064 step 5, ADR-0065).
        _ => Layout::Declared,
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// Logical host gamepad slot currently bound to player 1 (used for motion).
    pub(super) fn port_zero_pad_slot(&self) -> u8 {
        port_slots(&self.live_bindings())[0].unwrap_or(0)
    }

    /// A pad drives the window with no game, and whenever the UI owns the
    /// input: a dialog or the settings over the game, an open menu, the
    /// slot picker or a focused text field (Q97).
    pub(super) fn pad_drives_ui(&self) -> bool {
        self.game.is_none()
            || self.ui_owns_input()
            || self.a5200.takes_pad()
            || self.console_panel.takes_pad()
    }

    /// Every keyboard device of the running game that can take typing mode
    /// (ADR-0067 §4.2 H4), together with its bound host keys, active character
    /// table (H13), and whether **Type when the game starts** (H11) is enabled.
    pub(super) fn typing_devices(&self) -> Vec<TypingEntry> {
        use top_ui::shell::TypingDevice;

        let Some(game) = &self.game else {
            return Vec::new();
        };
        let status = game.core.runtime.status();
        let profiles = crate::desktop::input_profiles::bindings(&self.config.settings, &game.key);
        let mut out = Vec::new();

        // 1. Declared keyboard devices (with at least one non-quick key, H2/H4).
        if let Some(runtime) = top_runtime::family::of(game.family) {
            let ports = runtime.ports();
            let plugged: Vec<_> = ports
                .iter()
                .filter_map(|port| {
                    let chosen = status
                        .ports
                        .device(port.path)
                        .and_then(|id| port.devices.iter().find(|dev| dev.id == id))
                        .or_else(|| port.devices.first())?;
                    Some((port.path, chosen))
                })
                .collect();
            for &(path, device) in &plugged {
                let Some(keys) = device.keys else {
                    continue;
                };
                if status.a8_keyboard == Some(false) || !input::has_non_quick_keys(keys) {
                    continue;
                }
                let table =
                    input::TypingKeys::for_declared(&plugged, path, keys, &profiles.declared);
                let characters = if profiles.declared.key_layout(path, keys.key)
                    == input::KeyLayout::Character
                {
                    keys.characters
                } else {
                    &[]
                };
                let start =
                    profiles.declared.typing_start(path, keys.key) == input::TypingStart::Start;
                out.push(TypingEntry {
                    device: TypingDevice {
                        path,
                        label: device.label.into(),
                        plain_escape: !table.has_escape(),
                    },
                    keys: table,
                    characters,
                    start,
                });
            }
        }

        // 2. Legacy keyboards (enter the exact same rule via their key tables,
        //    ADR-0067 §11 step 6; skipped once their family declares keys).
        Self::push_legacy_typing_devices(game.family, &status, &profiles, &mut out);
        out
    }

    fn push_legacy_typing_devices(
        family: top_content::Family,
        status: &top_runtime::Status,
        profiles: &input::ProfileBindings,
        out: &mut Vec<TypingEntry>,
    ) {
        use top_host_api::DevicePath;
        use top_ui::shell::TypingDevice;

        let has_path = |list: &[TypingEntry], path: DevicePath| {
            list.iter().any(|entry| entry.device.path == path)
        };
        let mut push = |path: DevicePath, label: String, table: input::TypingKeys| {
            if !has_path(out, path) {
                out.push(TypingEntry {
                    device: TypingDevice {
                        path,
                        label,
                        plain_escape: !table.has_escape(),
                    },
                    keys: table,
                    characters: &[],
                    start: false,
                });
            }
        };
        if family == top_content::Family::Atari2600
            && [status.port_one_device, status.port_two_device]
                .contains(&Some(top_session::A2600_COMPUMATE))
        {
            push(
                DevicePath::CONSOLE,
                "CompuMate keyboard".into(),
                input::TypingKeys::for_compumate(),
            );
        }
        if matches!(
            family,
            top_content::Family::MegaDrive | top_content::Family::S32x
        ) {
            Self::push_md_typing_devices(status, profiles, &mut push);
        }
        if family == top_content::Family::Snes
            && status.port_two_device == Some(top_session::SNES_XBAND_KEYBOARD)
        {
            push(
                DevicePath::port(1),
                "XBAND keyboard".into(),
                input::TypingKeys::for_md_keyboard(1, input::Profile::XbandKeyboard, profiles),
            );
        }
    }

    fn push_md_typing_devices(
        status: &top_runtime::Status,
        profiles: &input::ProfileBindings,
        push: &mut impl FnMut(top_host_api::DevicePath, String, input::TypingKeys),
    ) {
        let attached: Vec<_> = [status.port_one_device, status.port_two_device]
            .into_iter()
            .enumerate()
            .filter_map(|(port, device)| {
                let profile = match device? {
                    top_session::MD_SATURN_KEYBOARD => input::Profile::SaturnKeyboard,
                    top_session::MD_PS2_LOW | top_session::MD_PS2_HIGH => {
                        input::Profile::Ps2Keyboard
                    }
                    top_session::MD_XBAND_KEYBOARD => input::Profile::XbandKeyboard,
                    _ => return None,
                };
                Some((port, profile))
            })
            .collect();
        let both = attached.len() > 1;
        for (port, profile) in attached {
            let path = top_host_api::DevicePath::port(u32::try_from(port).unwrap_or(0));
            let table = input::TypingKeys::for_md_keyboard(port, profile, profiles);
            let name = match profile {
                input::Profile::SaturnKeyboard => "Saturn keyboard",
                input::Profile::Ps2Keyboard => "PS/2 keyboard",
                _ => "XBAND keyboard",
            };
            let label = if both {
                format!("Port {} · {name}", port + 1)
            } else {
                name.into()
            };
            push(path, label, table);
        }
    }

    /// The active typing target for the platform layer, or `None` if typing
    /// mode is off or its device was unplugged (H9).
    pub(super) fn typing_target(&self) -> Option<input::TypingTarget> {
        let active = self.game.as_ref()?.typing?;
        self.typing_devices()
            .into_iter()
            .find(|entry| entry.device.path == active)
            .map(|entry| input::TypingTarget {
                path: entry.device.path,
                keys: entry.keys,
                characters: entry.characters,
            })
    }

    pub(super) fn typing_active(&self) -> bool {
        self.typing_target().is_some()
    }

    /// Shell-facing typing state (available devices and active path).
    pub(super) fn typing_state(&self) -> top_ui::shell::TypingState {
        let devices: Vec<_> = self
            .typing_devices()
            .into_iter()
            .map(|entry| entry.device)
            .collect();
        let active = self
            .game
            .as_ref()
            .and_then(|game| game.typing)
            .filter(|path| devices.iter().any(|dev| dev.path == *path));
        top_ui::shell::TypingState { devices, active }
    }

    pub(super) fn set_typing(&mut self, target: Option<top_host_api::DevicePath>) {
        let valid = target.filter(|path| {
            self.typing_devices()
                .iter()
                .any(|entry| entry.device.path == *path)
        });
        if let Some(game) = &mut self.game {
            game.typing = valid;
        }
    }

    /// Whether the mouse drives a jack: a Mega Drive or SNES mouse, a Master
    /// System Sports Pad, a Roller Controller, a Neo Geo trackball or dial,
    /// or an Atari 2600 paddle, driving controller, pointing device or `MindLink`.
    #[allow(clippy::too_many_lines)] // One check per family with a pointer device.
    pub(super) fn relative_mouse(&self) -> bool {
        self.game.as_ref().is_some_and(|game| {
            let status = game.core.runtime.status();
            if crate::launch::pcfx::game_key(&game.key) {
                return [status.port_one_device, status.port_two_device]
                    .contains(&Some(top_session::PCFX_MOUSE));
            }
            if game.family == top_content::Family::Jaguar {
                // The ST and Amiga mice, controller codes 5 to 7.
                return [status.port_one_device, status.port_two_device]
                    .into_iter()
                    .flatten()
                    .any(|device| (5..=7).contains(&device));
            }
            if game.family == top_content::Family::MasterSystem {
                return [status.port_one_device, status.port_two_device]
                    .contains(&Some(top_session::SMS_SPORTS_PAD));
            }
            if game.family == top_content::Family::Snes {
                return [status.port_one_device, status.port_two_device]
                    .contains(&Some(top_session::SNES_MOUSE));
            }
            if matches!(
                game.family,
                top_content::Family::Nes | top_content::Family::Fds
            ) {
                return [status.port_one_device, status.port_two_device]
                    .contains(&Some(top_session::NES_SNES_MOUSE));
            }
            if game.family == top_content::Family::Atari8Bit {
                return [status.port_one_device, status.port_two_device]
                    .contains(&Some(top_runtime::input::A8_PADDLES));
            }
            if game.hardware_family == top_content::Family::Atari7800 {
                return [status.port_one_device, status.port_two_device]
                    .into_iter()
                    .flatten()
                    .any(|device| {
                        matches!(
                            device,
                            top_runtime::input::A7800_PADDLES
                                | top_runtime::input::A7800_DRIVING
                                | top_runtime::input::A7800_TRACKBALL
                                | top_runtime::input::A7800_ST_MOUSE
                                | top_runtime::input::A7800_AMIGA_MOUSE
                        )
                    });
            }
            if matches!(
                game.family,
                top_content::Family::PcEngine | top_content::Family::SuperGrafx
            ) {
                return matches!(
                    status.port_one_device,
                    Some(top_session::pce::PCE_MOUSE | top_session::pce::PCE_MULTITAP_MOUSE)
                );
            }
            if game.a5200.is_some() || game.family == top_content::Family::Coleco {
                return self.declared_mouse();
            }
            if game.family == top_content::Family::NeoGeo {
                return [status.port_one_device, status.port_two_device]
                    .into_iter()
                    .flatten()
                    .any(|device| {
                        matches!(
                            device,
                            top_session::NEOGEO_IRRMAZE_TRACKBALL
                                | top_session::NEOGEO_POPBOUNCE_DIAL
                        )
                    });
            }
            if game.family == top_content::Family::Atari2600 {
                return [status.port_one_device, status.port_two_device]
                    .into_iter()
                    .flatten()
                    .any(|device| {
                        matches!(
                            device,
                            top_session::A2600_PADDLES
                                | top_session::A2600_DRIVING
                                | top_session::A2600_TRACKBALL
                                | top_session::A2600_ATARI_MOUSE
                                | top_session::A2600_AMIGA_MOUSE
                                | top_session::A2600_MINDLINK
                        )
                    });
            }
            matches!(
                game.family,
                top_content::Family::MegaDrive | top_content::Family::S32x
            ) && [status.port_one_device, status.port_two_device]
                .into_iter()
                .any(|device| {
                    matches!(
                        device,
                        Some(top_session::MD_SEGA_MOUSE | top_session::MD_MEGA_MOUSE)
                    )
                })
        })
    }

    pub(super) fn mega_mouse_start_available(&self) -> bool {
        self.game.as_ref().is_some_and(|game| {
            let status = game.core.runtime.status();
            [status.port_one_device, status.port_two_device]
                .contains(&Some(top_session::MD_MEGA_MOUSE))
        }) && !self
            .live_bindings()
            .iter()
            .any(|binding| binding.control == Control::Key(0x28))
    }

    /// The UI holds the keyboard and the pad, so neither reaches the game.
    pub(super) fn ui_owns_input(&self) -> bool {
        if self.shell.game_only() && self.game.is_some() {
            return false;
        }
        (self.game.is_some() && self.session.front() != super::session_flow::Front::Game)
            || self.settings_window.owns_input()
            || self.tdo_nvram.is_open()
            || self.jag_saves.is_open()
            || self.vdp_viewers.editing_palette()
            || self.import.is_some()
            || self.disc_search.is_some()
            || self.dialog.is_some()
            || self.disc_prompt.is_some()
            || self.lynx_geometry_prompt.is_some()
            || self.a5200_scheme_prompt.is_some()
            || self.a8_type_prompt.is_some()
            || self.a5200.modal()
            || self.libretro.picker.is_open()
            || self.nes_board_prompt.is_some()
            || self.pce_order_prompt.is_some()
            || self.a7800_board_prompt.is_some()
            || self.link_prompt.is_some()
            || self.link_picker.is_some()
            || self.xband_prompt.is_some()
            || self.shell.owns_input(&self.bridge)
    }

    /// A window or dialog drawn after the shell in the same pass is open:
    /// Escape and the controller are its own before the quick menu's
    /// (UX-A4, the first step of the Escape and Guide order).
    pub(super) fn host_overlay_open(&self) -> bool {
        self.settings_window.is_open()
            || self.tdo_nvram.is_open()
            || self.jag_saves.is_open()
            || self.memory_cards.window.is_open()
            || self.hack_browser.is_some()
            || self.vdp_viewers.editing_palette()
            || self.import.is_some()
            || self.disc_search.is_some()
            || self.dialog.is_some()
            || self.disc_prompt.is_some()
            || self.lynx_geometry_prompt.is_some()
            || self.a5200_scheme_prompt.is_some()
            || self.a8_type_prompt.is_some()
            || self.a5200.is_open()
            || self.screen_overlay.is_open()
            || self.input_roll.is_open()
            || self.console_panel.is_open()
            || self.libretro.picker.is_open()
            || self.nes_board_prompt.is_some()
            || self.pce_order_prompt.is_some()
            || self.a7800_board_prompt.is_some()
            || self.link_prompt.is_some()
            || self.link_picker.is_some()
            || self.xband_prompt.is_some()
            || self.mdplus_prompt.is_some()
            || self.mdplus_failure.is_some()
            || self.mdplus_import.is_some()
            || self.neogeo_manager.is_open()
            || self.achievements.reset_prompt.is_some()
    }

    /// The game whose bindings the controls page edits: the settings
    /// window's, or none (the global layer) for the living room.
    pub(super) fn controls_game(&self) -> Option<&str> {
        if self.living_room_settings_system().is_some() {
            None
        } else {
            self.settings_window.game()
        }
    }

    /// The binding row waiting for a press, on the living room's
    /// Controllers screen while it is in front, else in the settings
    /// window.
    pub(super) fn controls_capturing(&self) -> Option<BindingTarget> {
        if self.living_room_controls() {
            self.shell.living_room.capturing()
        } else {
            self.settings_window.capturing()
        }
    }

    fn controls_assigning_pad(&self) -> Option<usize> {
        if self.living_room_controls() {
            self.shell.living_room.assigning_pad()
        } else {
            self.settings_window.assigning_pad()
        }
    }

    fn controls_testing(&self) -> bool {
        if self.living_room_controls() {
            self.shell.living_room.testing_controls()
        } else {
            self.settings_window.testing_controls()
        }
    }

    fn controls_guided(&self) -> bool {
        if self.living_room_controls() {
            self.shell.living_room.guided_setup().is_some()
        } else {
            self.settings_window.guided_setup().is_some()
        }
    }

    /// Ends the capture with `outcome`, where it waits.
    pub(super) fn finish_controls_capture(&mut self, outcome: impl Into<String>) {
        if self.living_room_controls() {
            self.shell.living_room.finish_capture(outcome);
        } else {
            self.settings_window.finish_capture(outcome);
        }
    }

    fn cancel_controls_capture(&mut self, outcome: impl Into<String>) {
        if self.living_room_controls() {
            self.shell.living_room.cancel_capture(outcome);
        } else {
            self.settings_window.cancel_capture(outcome);
        }
    }

    fn stop_controls_test(&mut self) {
        if self.living_room_controls() {
            self.shell.living_room.stop_test_mode();
        } else {
            self.settings_window.stop_test_mode();
        }
    }

    /// Says `note` where the controls are shown.
    pub(super) fn say_controls_note(&mut self, note: impl Into<String>) {
        if self.living_room_controls() {
            self.shell.living_room.controls_note(note);
        } else {
            self.settings_window.controls_note(note);
        }
    }

    /// A binding row waits for the next key or controller button: give it
    /// the first one pressed. Returns whether one was.
    pub(super) fn take_capture(&mut self, pressed: &[Control]) -> bool {
        let moved = self.declared_move();
        // Only the rows of declared controls take the triggers and the stick
        // buttons.
        let basic: Vec<Control>;
        let pressed = if pressed.is_empty() || self.declared_press() {
            pressed
        } else {
            basic = pressed
                .iter()
                .copied()
                .filter(
                    |control| !matches!(control, Control::Gamepad(_, button) if !button.is_basic()),
                )
                .collect();
            &basic
        };
        if self.settings_window.capturing_rewind_controller() {
            return self.capture_rewind_controller(pressed);
        }
        if let Some(port) = self.controls_assigning_pad() {
            return self.assign_by_press(port, pressed);
        }
        // Escape ends a guided setup, not only its current row.
        if pressed.contains(&Control::Key(0x29)) && self.controls_guided() {
            self.cancel_controls_capture(t!("controls-guided-cancelled"));
            return true;
        }
        match (self.controls_capturing(), pressed.first(), moved) {
            (Some(target), Some(&control), _) => {
                self.capture(target, control);
                true
            }
            (Some(target), None, Some(by)) => self.capture_declared(target, by),
            _ => self.test_press(pressed),
        }
    }

    /// "Assign by press": the first controller button pressed gives its
    /// controller to the waiting port; Escape cancels; keys are ignored.
    fn assign_by_press(&mut self, port: usize, pressed: &[Control]) -> bool {
        if pressed.contains(&Control::Key(0x29)) {
            self.finish_controls_capture(t!(
                "controls-assign-cancelled",
                player = player_title(port)
            ));
            return true;
        }
        let Some(slot) = pressed.iter().find_map(|control| match control {
            Control::Gamepad(slot, _) => Some(*slot),
            Control::Key(_) => None,
        }) else {
            return false;
        };
        let outcome = self.assign_pad(port, slot);
        self.finish_controls_capture(outcome);
        true
    }

    /// Test mode: the last press lights its rows; Escape ends it.
    fn test_press(&mut self, pressed: &[Control]) -> bool {
        if !self.controls_testing() {
            if self.controls_lit.is_empty() && self.controls_moved.is_empty() {
                return false;
            }
            self.controls_lit.clear();
            self.controls_moved.clear();
            return true;
        }
        if pressed.contains(&Control::Key(0x29)) {
            self.stop_controls_test();
            self.controls_lit.clear();
            self.controls_moved.clear();
            return true;
        }
        let moved = self.test_moves(pressed);
        if pressed.is_empty() {
            return moved;
        }
        pressed.clone_into(&mut self.controls_lit);
        true
    }

    /// Hot-plug: the pads connected now. A pad seen before and missing now
    /// stays on its card as disconnected. Returns whether a card changed.
    pub(super) fn set_connected_pads(&mut self, pads: Vec<AssignedPad>) -> bool {
        let mut changed = false;
        for known in self.known_pads.values_mut() {
            if known.connected
                && !pads
                    .iter()
                    .any(|pad| pad.slot == known.slot && pad.id == known.id)
            {
                known.connected = false;
                changed = true;
            }
        }
        for pad in pads {
            if self.known_pads.get(&pad.slot) != Some(&pad) {
                self.known_pads.insert(pad.slot, pad);
                changed = true;
            }
        }
        changed
    }

    pub(super) fn pad_title(&self, slot: u8) -> String {
        self.known_pads.get(&slot).map_or_else(
            || t!("controls-pad-controller", number = usize::from(slot) + 1),
            AssignedPad::title,
        )
    }

    /// Give controller `slot` to the player on `port`; the player who had
    /// it takes `port`'s old one. Returns the outcome to say.
    pub(super) fn assign_pad(&mut self, port: usize, slot: u8) -> String {
        if let Some(outcome) = self.assign_declared(port, slot) {
            return outcome;
        }
        let layout = self.selected_layout();
        let game = self.controls_game().map(str::to_owned);
        let scope = self.declared_scope();
        self.assign_pad_in(layout, game.as_deref(), scope.as_ref(), port, slot)
    }

    /// [`assign_pad`](Self::assign_pad) in `layout`'s bindings for `game`
    /// (`None`: every game).
    fn assign_pad_in(
        &mut self,
        layout: Layout,
        game: Option<&str>,
        declared: Option<&Scope>,
        port: usize,
        slot: u8,
    ) -> String {
        let player = player_title(port);
        let before = self.seat_slots(layout, game, declared);
        if before.get(port).copied().flatten().is_none() {
            return t!("controls-assign-no-rows", player = player);
        }
        self.reassign_pads(
            layout,
            game,
            declared,
            &before,
            &assign_slot(&before, port, slot),
        );
        t!(
            "controls-assign-done",
            controller = self.pad_title(slot),
            player = player
        )
    }

    /// The players on ports `a` and `b` exchange controllers.
    pub(super) fn swap_players(&mut self, a: usize, b: usize) {
        let layout = self.selected_layout();
        let game = self.controls_game().map(str::to_owned);
        let scope = self.declared_scope();
        let note = self.swap_players_in(layout, game.as_deref(), scope.as_ref(), a, b);
        self.say_controls_note(note);
    }

    /// [`swap_players`](Self::swap_players) in `layout`'s bindings for
    /// `game` (`None`: every game). Returns the outcome to say.
    fn swap_players_in(
        &mut self,
        layout: Layout,
        game: Option<&str>,
        declared: Option<&Scope>,
        a: usize,
        b: usize,
    ) -> String {
        let before = self.seat_slots(layout, game, declared);
        let both = [a, b]
            .iter()
            .all(|&port| before.get(port).copied().flatten().is_some());
        if both {
            self.reassign_pads(layout, game, declared, &before, &swap_slots(&before, a, b));
            t!(
                "controls-swap-done",
                first = player_title(a),
                second = player_title(b)
            )
        } else {
            t!("controls-swap-nothing")
        }
    }

    /// The running game's input layout, and the binding layer the living
    /// room's quick menu edits: the game's own when it keeps bindings of
    /// its own in that layout, else every game's.
    fn running_bindings(&self) -> Option<(Layout, Option<String>)> {
        let game = self.game.as_ref()?;
        let key = &game.key;
        let layout = if game.hosted.is_some() {
            Layout::Libretro
        } else if crate::launch::ngcd::game_key(key) {
            Layout::NeoGeoCd
        } else if let Some(system) = self.game_system(key) {
            self.options.resolve(system).1.layout
        } else {
            input_layout_or_default(self.game_family(key))
        };
        let own = self
            .config
            .settings
            .game_bindings(layout)
            .contains_key(key)
            .then(|| key.clone());
        Some((layout, own))
    }

    /// The running game's players for the living room's quick menu
    /// (UX-D3): each of the first two ports with pad or key rows, and the
    /// controller its pad rows name.
    pub(super) fn living_room_players(&self) -> Vec<PlayerCard> {
        let declared = self.declared_running();
        if let Some(scope) = declared.as_ref().filter(|scope| !scope.mixed) {
            return self.declared_players(scope);
        }
        let Some((layout, game)) = self.running_bindings() else {
            return Vec::new();
        };
        let mut players: Vec<_> = (0..2)
            .filter_map(|port| {
                let bindings = self.port_rows(layout, game.as_deref(), port);
                if !bindings.iter().any(|binding| binding.port as usize == port) {
                    return None;
                }
                let slot = port_slots(&bindings)[port];
                Some(PlayerCard {
                    port,
                    slot,
                    pad: slot.and_then(|slot| self.known_pads.get(&slot).cloned()),
                    active: false,
                })
            })
            .collect();
        for card in declared.map_or_else(Vec::new, |scope| self.declared_players(&scope)) {
            replace_card(&mut players, card);
        }
        players
    }

    /// The living room's "Use this controller": the connected controller
    /// `device` goes to the running game's player on `port`, at once.
    pub(super) fn living_room_assign(&mut self, port: usize, device: PadDeviceId) {
        let Some(slot) = self
            .known_pads
            .values()
            .find(|pad| pad.connected && pad.id == device)
            .map(|pad| pad.slot)
        else {
            return;
        };
        let declared = self.declared_running();
        let note = if let Some(scope) = declared.as_ref().filter(|scope| !scope.mixed) {
            self.assign_declared_in(scope, port, slot)
        } else if let Some((layout, game)) = self.running_bindings() {
            self.assign_pad_in(layout, game.as_deref(), declared.as_ref(), port, slot)
        } else {
            return;
        };
        self.diagnostic_as(
            Level::Info,
            Area::Input,
            format_args!("Living room: {note}"),
        );
    }

    /// The living room's "Swap with …" for the running game.
    pub(super) fn living_room_swap(&mut self, a: usize, b: usize) {
        let declared = self.declared_running();
        let note = if let Some(scope) = declared.as_ref().filter(|scope| !scope.mixed) {
            self.swap_declared(scope, a, b)
        } else if let Some((layout, game)) = self.running_bindings() {
            self.swap_players_in(layout, game.as_deref(), declared.as_ref(), a, b)
        } else {
            return;
        };
        self.diagnostic_as(
            Level::Info,
            Area::Input,
            format_args!("Living room: {note}"),
        );
    }

    /// The controller of each player: of the declared rows, on a port that
    /// has them.
    fn seat_slots(
        &self,
        layout: Layout,
        game: Option<&str>,
        declared: Option<&Scope>,
    ) -> Vec<Option<u8>> {
        let slots = port_slots(&self.binding_layer(layout, game));
        declared.map_or_else(|| slots.to_vec(), |scope| self.mixed_slots(scope, &slots))
    }

    /// Move the players' pad rows from the controllers in `before` to those in
    /// `after`: in the layout's bindings, in its 6-button and discrete-board
    /// maps, which keep rows of their own, and in the declared rows.
    fn reassign_pads(
        &mut self,
        layout: Layout,
        game: Option<&str>,
        declared: Option<&Scope>,
        before: &[Option<u8>],
        after: &[Option<u8>],
    ) {
        let mut bindings = self.binding_layer(layout, game);
        reslot(&mut bindings, before, after);
        let mut pads_changed = false;
        for (profile, pad_layout) in pads::LAYOUTS {
            if pad_layout != layout {
                continue;
            }
            let rows = pads::rows(&self.config.settings, profile, layout, game);
            let mut moved = rows.clone();
            reslot(&mut moved, before, after);
            if moved != rows {
                pads::store(&mut self.config.settings, profile, game, &rows, &moved);
                pads_changed = true;
            }
        }
        self.store_layout_bindings(layout, game, bindings);
        if pads_changed {
            self.bindings_changed();
        }
        if let Some(scope) = declared {
            let scope = self.follow_older(scope, game);
            self.move_declared(&scope, before, after);
        }
    }

    /// Settle the pending conflict: swap the rows' controls, or keep the
    /// control on both rows.
    fn resolve_conflict(&mut self, choice: ConflictChoice) {
        let Some(conflict) = self.controls_conflict.take() else {
            return;
        };
        let mut bindings = self.binding_layer(conflict.layout, conflict.game.as_deref());
        let row = library::row_name(conflict.layout, conflict.row.0, conflict.row.1);
        let Some(&(port, button)) = conflict.others.first() else {
            return;
        };
        let other = library::row_name(conflict.layout, port, button);
        let note = match choice {
            ConflictChoice::Swap => {
                // Lossless: the first row the control left takes the
                // captured row's old controls beside any it still has, and
                // every further row (a control kept on both) gets it back.
                for &control in &conflict.previous {
                    let present = bindings.iter().any(|binding| {
                        binding.control == control
                            && binding.port == port
                            && binding.button == button
                    });
                    if !present {
                        bindings.push(input::Binding::new(control, port, button));
                    }
                }
                for &(port, button) in &conflict.others[1..] {
                    bindings.push(input::Binding::new(conflict.control, port, button));
                }
                t!("controls-conflict-swapped", row = row, other = other)
            }
            ConflictChoice::KeepBoth => {
                for &(port, button) in &conflict.others {
                    bindings.push(input::Binding::new(conflict.control, port, button));
                }
                t!(
                    "controls-conflict-kept",
                    control = library::control_label(conflict.control, &key_label),
                    row = row,
                    other = other
                )
            }
        };
        self.store_layout_bindings(conflict.layout, conflict.game.as_deref(), bindings);
        self.say_controls_note(note);
    }
    /// The hotkey this key also triggers, by the shell's table.
    pub(super) fn hotkey(&self, usage: u16) -> Option<&'static str> {
        let key = ui_key_for_usage(usage)?;
        self.shell
            .hotkeys
            .action(KeyboardShortcut::new(Modifiers::NONE, key))
            .map(Hotkey::title)
    }

    pub(super) fn game_family(&self, key: &str) -> Option<top_content::Family> {
        if crate::launch::ngcd::game_key(key) || crate::launch::pcfx::game_key(key) {
            return None;
        }
        if self
            .game
            .as_ref()
            .is_some_and(|game| game.key == key && game.hosted.is_some())
        {
            return None;
        }
        self.game
            .as_ref()
            .filter(|game| game.key == key)
            .map(|game| game.family)
            .or_else(|| {
                self.cartridge_page
                    .as_ref()
                    .filter(|(candidate, ..)| candidate == key)
                    .and_then(|(_, _, _, family)| *family)
            })
    }

    pub(super) fn game_system(&self, key: &str) -> Option<System> {
        if let Some(game) = self.game.as_ref().filter(|game| game.key == key) {
            return game
                .hosted
                .is_none()
                .then(|| super::settings_ui::running_system(game));
        }
        if top_runtime::content_key::is_neogeo_set(key) {
            return Some(System::NeoGeo);
        }
        if key == top_runtime::content_key::CHANNELF_EMPTY {
            return Some(System::Channelf);
        }
        if top_runtime::content_key::is_odyssey_card(key) {
            return Some(System::Odyssey);
        }
        if crate::launch::tdo::game_key(key) {
            return Some(System::Tdo);
        }
        if crate::launch::jag::cd_game_key(key) {
            return Some(System::JaguarCd);
        }
        if crate::launch::pcfx::game_key(key) {
            return Some(System::Pcfx);
        }
        if crate::launch::psx::game_key(key) {
            return Some(System::Psx);
        }
        if crate::launch::dc::game_key(key) {
            return Some(System::Dc);
        }
        if top_runtime::content_key::is_saturn_disc(key) {
            return Some(System::Saturn);
        }
        if top_runtime::content_key::is_pippin(key) {
            return Some(System::Pippin);
        }
        if top_runtime::content_key::is_a8_console(key) {
            return Some(System::Atari8Bit);
        }
        if crate::launch::ngcd::game_key(key) {
            return Some(System::NeoGeoCd);
        }
        if crate::launch::mld::is_game_key(key) {
            return Some(System::MegaLd);
        }
        if crate::launch::pceld::game_key(key) {
            return Some(System::PcEngineLd);
        }
        if crate::launch::pcecd::game_key(key) {
            return Some(System::PcEngineCd);
        }
        if crate::launch::x32cd_game_key(key) {
            return Some(System::X32Cd);
        }
        if self.known.get(key).is_some_and(|source| {
            source.member.is_none() && crate::launch::disc_launch_path(&source.path)
        }) {
            return Some(System::MegaCd);
        }
        // The family the launch resolves. A file it cannot resolve keeps the
        // system the library lists it under.
        self.game_family(key)
            .map(top_content::Family::system)
            .or_else(|| self.listed_systems.get(key).copied())
    }

    pub(super) fn selected_settings_system(&self) -> Option<System> {
        if let Some(system) = self.living_room_settings_system() {
            return Some(system);
        }
        self.settings_window
            .game()
            .and_then(|key| self.game_system(key))
            .or_else(|| self.settings_window.selected_system())
    }

    pub(super) fn selected_layout(&self) -> Layout {
        if self.settings_window.hosted_controls() {
            return Layout::Libretro;
        }
        if let Some(key) = self.settings_window.game()
            && self
                .game
                .as_ref()
                .is_some_and(|game| game.key == key && game.hosted.is_some())
        {
            return Layout::Libretro;
        }
        if let Some(system) = self.selected_settings_system() {
            return self.options.resolve(system).1.layout;
        }
        self.settings_window
            .game()
            .map_or(self.controls_layout, |key| {
                if crate::launch::ngcd::game_key(key) {
                    Layout::NeoGeoCd
                } else {
                    input_layout_or_default(self.game_family(key))
                }
            })
    }

    /// The bindings a game runs with: the global layer and its overrides.
    pub(super) fn binding_layer(&self, layout: Layout, game: Option<&str>) -> Vec<input::Binding> {
        let config = &self.config.settings;
        if self.tdo_bindings(game) {
            let stored =
                game.map_or_else(Vec::new, |key| crate::launch::tdo::overrides(config, key));
            return input::effective(&crate::launch::tdo::global_bindings(config), &stored);
        }
        input::effective(
            config.bindings(layout),
            game.and_then(|key| config.game_bindings(layout).get(key))
                .map_or(&[], Vec::as_slice),
        )
    }

    fn tdo_bindings(&self, game: Option<&str>) -> bool {
        game.map_or_else(
            || self.selected_settings_system() == Some(System::Tdo),
            crate::launch::tdo::game_key,
        )
    }

    #[cfg(test)]
    pub(super) fn game_bindings(&self, game: &str) -> Vec<input::Binding> {
        self.binding_layer(input_layout_or_default(self.game_family(game)), Some(game))
    }

    /// The devices on both Jaguar ports, for this game or globally.
    pub(super) fn jag_devices(&self, game: Option<&str>) -> [u32; 2] {
        crate::launch::jag::ports(&self.config.settings, game.unwrap_or_default())
    }

    pub(super) fn port_setting(&self, game: Option<&str>, option: &str) -> Option<&str> {
        let config = &self.config.settings;
        game.and_then(|game| config.game_options.get(game))
            .and_then(|options| options.get(option))
            .or_else(|| config.options.get(option))
            .map(String::as_str)
    }

    /// Whether a port has a 6-button pad, for this game or globally.
    fn six_button(&self, game: Option<&str>, option: &str) -> bool {
        self.port_setting(game, option) == Some("6")
    }

    pub(super) fn pbc_md_pad(&self, game: Option<&str>) -> Option<bool> {
        let key = game?;
        let config = &self.config.settings;
        (crate::launch::system_choice(config, key) == Some(top_content::PBC_KEY)).then(|| {
            crate::launch::pbc_option(config, key, top_session::PbcLaunch::PAD) == Some("md3")
        })
    }

    pub(super) fn input_board(&self, game: Option<&str>) -> Option<top_session::SmsBoard> {
        self.game
            .as_ref()
            .filter(|r| game == Some(r.key.as_str()))
            .and_then(|r| r.board.sms_profile)
            .or_else(|| {
                self.cartridge_page
                    .as_ref()
                    .filter(|(k, ..)| Some(k.as_str()) == game)
                    .and(self.cartridge_sms_board)
            })
    }

    pub(super) fn controls_page(&self) -> ControlsPage {
        self.declared_page().unwrap_or_else(|| {
            let mut page = self.older_page();
            self.add_declared(&mut page);
            page
        })
    }

    /// The page of a layout from before the declared controls.
    #[allow(clippy::too_many_lines)] // Builds player cards, bindings, and peripheral picks.
    fn older_page(&self) -> ControlsPage {
        let game = self.controls_game();
        let selected_system = self.selected_settings_system();
        let layout = self.selected_layout();
        let bindings = game.map(|game| self.binding_layer(layout, Some(game)));
        let tdo = selected_system == Some(System::Tdo);
        let tdo_global = tdo.then(|| crate::launch::tdo::global_bindings(&self.config.settings));
        let tdo_stored = tdo.then(|| {
            game.map_or_else(Vec::new, |key| {
                crate::launch::tdo::overrides(&self.config.settings, key)
            })
        });
        let global = tdo_global
            .as_deref()
            .unwrap_or_else(|| self.config.settings.bindings(layout));
        let stored = tdo_stored.as_deref().unwrap_or_else(|| {
            game.and_then(|game| self.config.settings.game_bindings(layout).get(game))
                .map_or(&[][..], Vec::as_slice)
        });
        let hotkey = |usage| self.hotkey(usage);
        let running_board = self.input_board(game);
        let mut page = ControlsPage {
            catalog: self.device_catalog(),
            players: Vec::new(),
            vibration: Vec::new(),
            keys: Vec::new(),
            conflict: self
                .controls_conflict
                .as_ref()
                .filter(|pending| pending.layout == layout && pending.game.as_deref() == game)
                .map(|pending| Conflict {
                    message: pending.message.clone(),
                    can_swap: !pending.previous.is_empty(),
                }),
            options: if tdo {
                top_i18n::with_locale(self.bridge.locale(), crate::launch::tdo::options)
                    .into_iter()
                    .filter(|option| crate::launch::tdo::PORTS.contains(&option.key.as_str()))
                    .collect()
            } else if layout == Layout::Jaguar {
                crate::launch::jag::options(false)
                    .1
                    .into_iter()
                    .filter(|option| crate::launch::jag::PORTS.contains(&option.key.as_str()))
                    .collect()
            } else if layout == Layout::PcFx {
                crate::launch::pcfx::options()
                    .into_iter()
                    .filter(|option| crate::launch::pcfx::PORTS.contains(&option.key.as_str()))
                    .collect()
            } else if layout == Layout::Atari2600 {
                top_session::a2600_option_schema(true)
                    .1
                    .into_iter()
                    .filter(|option| top_session::A2600_PORT_KEYS.contains(&option.key.as_str()))
                    .collect()
            } else if layout == Layout::Atari7800 {
                top_runtime::launch::a7800::a7800_option_schema()
                    .1
                    .into_iter()
                    .filter(|option| {
                        top_runtime::launch::a7800::A7800_PORT_KEYS.contains(&option.key.as_str())
                    })
                    .collect()
            } else if layout == Layout::MasterSystem
                && !matches!(selected_system, Some(System::Sg1000 | System::Sc3000))
            {
                use top_host_api::OptionSet;
                top_session::SmsSettings::new(
                    game.and(running_board)
                        .unwrap_or(top_session::SmsBoard::Sms2ExportNtsc),
                )
                .schema()
                .iter()
                .filter(|option| top_session::SMS_PORT_KEYS.contains(&option.key.as_str()))
                .cloned()
                .collect()
            } else if layout == Layout::Snes {
                top_session::snes_option_schema()
                    .1
                    .into_iter()
                    .filter(|option| top_session::SNES_PORT_KEYS.contains(&option.key.as_str()))
                    .collect()
            } else if layout == Layout::Nes {
                top_session::nes_option_schema()
                    .1
                    .into_iter()
                    .filter(|option| top_session::NES_PORT_KEYS.contains(&option.key.as_str()))
                    .collect()
            } else {
                Vec::new()
            },
            ports: library::bindings_page(
                &library::BindingsView {
                    bindings: bindings.as_deref().unwrap_or(global),
                    global: bindings.is_some().then_some(global),
                    stored,
                    pbc_md_pad: self.pbc_md_pad(game),
                    sms_reset: game.is_none_or(|key| {
                        matches!(
                            crate::launch::system_choice(&self.config.settings, key),
                            None | Some("auto" | "sms" | "sms1-export-ntsc" | "sms1-export-pal")
                        )
                    }),
                    six_button: library::PORTS.map(|(_, _, option)| self.six_button(game, option)),
                    key: &key_label,
                    hotkey: &hotkey,
                },
                layout,
            ),
        };
        if tdo {
            let devices =
                crate::launch::tdo::ports(&self.config.settings, game.unwrap_or_default());
            for (section, (key, device)) in page
                .ports
                .iter_mut()
                .zip(crate::launch::tdo::PORTS.into_iter().zip(devices))
            {
                section.device = Some(key.into());
                if matches!(device, 0 | 2 | 4) {
                    section.rows.clear();
                } else {
                    let () = top_i18n::with_locale(self.bridge.locale(), || {
                        describe_tdo_buttons(section, device);
                    });
                }
            }
            return page;
        }
        if layout == Layout::Jaguar {
            // An empty port and the mice have no pad rows: the mouse moves
            // the guest pointer and its two buttons.
            let devices = self.jag_devices(game);
            for (section, device) in page.ports.iter_mut().zip(devices) {
                if device == 0 || device >= 5 {
                    section.rows.clear();
                }
            }
            self.player_cards(&mut page, layout, game);
            return page;
        }
        if layout == Layout::PcFx {
            // Only a pad has rows here; port 2 starts empty.
            let devices =
                crate::launch::pcfx::ports(&self.config.settings, game.unwrap_or_default());
            for (section, device) in page.ports.iter_mut().zip(devices) {
                if device != top_session::PCFX_PAD {
                    section.rows.clear();
                }
            }
            self.player_cards(&mut page, layout, game);
            return page;
        }
        let ea_occupies_ports = self
            .game
            .as_ref()
            .filter(|running| game.is_none_or(|key| key == running.key))
            .map_or_else(
                || self.port_setting(game, "md_pad_2") == Some("ea-tap"),
                |running| {
                    running.core.runtime.status().port_two_device == Some(top_session::MD_EA_TAP)
                        || (game.is_none() && self.port_setting(None, "md_pad_2") == Some("ea-tap"))
                },
            );
        if layout == Layout::Atari2600 {
            for (port, section) in page.ports.iter_mut().enumerate().take(2) {
                self.describe_jack(game, port, section);
            }
        }
        if layout == Layout::Atari7800 {
            self.describe_a7800_jacks(game, &mut page);
        }
        for (port, section) in page.ports.iter_mut().enumerate().take(2) {
            if let Some(profile) = self.port_pad_profile(layout, game, port) {
                let converter_pause = (profile == input::Profile::SmsPad && port == 0)
                    .then(|| section.rows.pop())
                    .flatten();
                section.rows = self.profile_section(profile, port, game).rows;
                section.rows.extend(converter_pause);
            } else if section
                .device
                .as_deref()
                .and_then(|key| self.port_setting(game, key))
                .is_some_and(|device| {
                    // A 7800 jack keeps its rows for every controller it can
                    // hold; only an empty jack and a save device have nothing
                    // to bind.
                    if layout == Layout::Atari7800 {
                        device == "none" || (port == 1 && device == "atarivox")
                    } else if layout == Layout::Atari2600 && device == "lightgun" {
                        false
                    } else {
                        !matches!(device, "3" | "pad")
                    }
                })
            {
                section.rows.clear();
            }
            if port == 0 && layout == Layout::MegaDrive && ea_occupies_ports {
                section.title = "Port 1 (used by EA 4 Way Play)".into();
                section.device = None;
                section.rows.clear();
            }
        }
        self.player_cards(&mut page, layout, game);
        page
    }

    /// The pad rows a player port answers to: its 6-button or discrete-board
    /// map when the port has one, else the layout's.
    fn port_rows(&self, layout: Layout, game: Option<&str>, port: usize) -> Vec<input::Binding> {
        self.port_pad_profile(layout, game, port)
            .filter(|profile| pads::layout(*profile).is_some())
            .map_or_else(
                || self.binding_layer(layout, game),
                |profile| pads::rows(&self.config.settings, profile, layout, game),
            )
    }

    /// One card per player port (UX-A10): the controller its pad rows
    /// name, its badges by that pad's label family, and in test mode the
    /// rows of the last press.
    fn player_cards(&self, page: &mut ControlsPage, layout: Layout, game: Option<&str>) {
        let pbc_md_pad = self.pbc_md_pad(game);
        for (index, section) in page.ports.iter_mut().enumerate().take(2) {
            if section.rows.is_empty() && section.device.is_none() {
                continue;
            }
            let bindings = self.port_rows(layout, game, index);
            let slot = port_slots(&bindings)[index];
            let mut active = false;
            for (row, binding) in section.rows.iter_mut().enumerate() {
                let Some((port, button)) =
                    target_binding(layout, BindingTarget { port: index, row }, pbc_md_pad)
                else {
                    continue;
                };
                let row_controls = bindings
                    .iter()
                    .filter(|b| b.port == port && b.button == button)
                    .map(|b| b.control);
                for control in row_controls {
                    binding.pressed |= self.controls_lit.contains(&control);
                    if let Control::Gamepad(slot, position) = control
                        && binding.badge.is_none()
                    {
                        let glyphs = self
                            .known_pads
                            .get(&slot)
                            .map_or(PadGlyphSet::Generic, |pad| pad.glyphs);
                        binding.badge = control_badge(glyphs, pad_control(position));
                    }
                }
                active |= binding.pressed;
            }
            page.players.push(PlayerCard {
                port: index,
                slot,
                pad: slot.and_then(|slot| self.known_pads.get(&slot).cloned()),
                active,
            });
        }
    }

    /// The jack's rows say what each button does for the device in the jack:
    /// two knobs for paddles, a wheel for the driving controller, and so on.
    fn describe_jack(
        &self,
        game: Option<&str>,
        port: usize,
        section: &mut top_ui::settings::PortBindings,
    ) {
        let running = self
            .game
            .as_ref()
            .filter(|running| game.is_none_or(|key| key == running.key))
            .filter(|running| running.family == top_content::Family::Atari2600)
            .and_then(|running| {
                let status = running.core.runtime.status();
                [status.port_one_device, status.port_two_device][port]
            })
            .and_then(|code| u8::try_from(code).ok())
            .and_then(a26_device);
        let stored = top_session::A2600_PORT_KEYS
            .get(port)
            .and_then(|key| self.port_setting(game, key))
            .and_then(top_session::a2600_controller_choice)
            .and_then(|controller| a26_device(controller.code()));
        let device = running.or(stored).unwrap_or(A26Device::Joystick);
        let (names, active) = a26_rows(device);
        for ((row, name), active) in section.rows.iter_mut().zip(names).zip(active) {
            row.action = name.into();
            row.inactive = !active;
        }
        let note = match device {
            A26Device::Driving => " · mouse turns the wheel",
            A26Device::Keypad => " · fixed keys: 1–9, 0, [ for *, ] for #",
            A26Device::Nothing => " · nothing to press here",
            A26Device::Pointer => " · mouse or direction keys move it, buttons press its button",
            A26Device::MindLink => " · mouse or Left and Right move the sensor",
            A26Device::LightGun => " · mouse aims and fires",
            A26Device::CompuMate => " · fills both jacks; capture the keyboard to type",
            _ => "",
        };
        section.title.push_str(note);
    }

    /// What each 7800 jack's rows do for the controller in it, as on the
    /// 2600 page. A SNES2Atari adapter also keeps its Start, Select and X
    /// away from the console.
    fn describe_a7800_jacks(&self, game: Option<&str>, page: &mut ControlsPage) {
        let [left, right] = [0, 1].map(|port| self.a7800_device(game, port));
        for (port, (device, mouse_taken)) in [(left, false), (right, uses_the_mouse(left))]
            .into_iter()
            .enumerate()
        {
            if let Some(section) = page.ports.get_mut(port) {
                describe_a7800_jack(device, mouse_taken, section);
            }
        }
        // The console rows are the left pad's.
        if left == input::A7800_SNES2ATARI
            && let Some(console) = page.ports.get_mut(2)
        {
            console.title.push_str(if right == input::A7800_SNES2ATARI {
                " · the SNES2Atari pads do not press these; use the hotkeys"
            } else {
                " · the left SNES2Atari pad does not press these; use the right pad or the hotkeys"
            });
            for row in &mut console.rows {
                row.inactive = true;
            }
        }
    }

    /// The controller in a 7800 jack: what the running game has there, else
    /// the stored choice. "From the game" reads as a `ProLine` pad.
    fn a7800_device(&self, game: Option<&str>, port: usize) -> u32 {
        self.game
            .as_ref()
            .filter(|running| game.is_none_or(|key| key == running.key))
            .filter(|running| running.hardware_family == top_content::Family::Atari7800)
            .and_then(|running| {
                let status = running.core.runtime.status();
                [status.port_one_device, status.port_two_device][port]
            })
            .or_else(|| {
                top_runtime::launch::a7800::A7800_PORT_KEYS
                    .get(port)
                    .and_then(|key| self.port_setting(game, key))
                    .and_then(top_runtime::launch::a7800::device_id)
                    // The save device only works in the right jack.
                    .filter(|&device| port == 1 || device != input::A7800_ATARIVOX)
            })
            .unwrap_or(input::A7800_PROLINE)
    }

    fn port_pad_profile(
        &self,
        layout: Layout,
        game: Option<&str>,
        port: usize,
    ) -> Option<input::Profile> {
        if port < 2 && self.pbc_md_pad(game) == Some(false) {
            return Some(input::Profile::SmsPad);
        }
        if layout == Layout::MegaDrive
            && self.port_setting(game, top_session::PAD_KEYS.get(port)?) == Some("6")
            && self.pbc_md_pad(game).is_none()
        {
            return Some(input::Profile::Md6);
        }
        if layout == Layout::MasterSystem
            && port < 2
            && matches!(
                self.selected_settings_system(),
                Some(System::Sg1000 | System::Sc3000)
            )
        {
            return Some(input::Profile::SgPad);
        }
        None
    }

    /// The bindings a hotkey competes with: the running game's, with its
    /// overrides, or the global layer.
    pub(super) fn live_bindings(&self) -> Vec<input::Binding> {
        let base = self.base_bindings();
        let Some(game) = &self.game else { return base };
        let status = game.core.runtime.status();
        let discrete = matches!(
            game.family,
            top_content::Family::Sg1000 | top_content::Family::Sc3000
        );
        let profiles = [status.port_one_device, status.port_two_device].map(|device| {
            if game.is_pbc() && device.is_none() {
                Some(input::Profile::SmsPad)
            } else {
                input::Profile::attached(game.input_layout(), device, discrete)
            }
        });
        if !profiles.iter().flatten().any(|p| {
            matches!(p, input::Profile::Md6 | input::Profile::SgPad)
                || (game.linked && *p == input::Profile::GgPad)
                || (game.is_pbc() && *p == input::Profile::SmsPad)
        }) {
            return base;
        }
        super::input_profiles::bindings(&self.config.settings, &game.key)
            .active_pads(&base, profiles)
    }

    fn base_bindings(&self) -> Vec<input::Binding> {
        // The runtime binds the declared controls itself.
        if self.declared_game() {
            return Vec::new();
        }
        let game = self.game.as_ref().map(|game| game.key.as_str());
        let mut bindings = self.binding_layer(self.live_layout(), game);
        // A Game Boy game on a GBA keeps its own controls and takes `L` and
        // `R`, which switch the picture, from the GBA ones.
        if self.game.as_ref().is_some_and(|game| game.gb_on_gba) {
            bindings.extend(
                self.binding_layer(Layout::GameBoyAdvance, game)
                    .into_iter()
                    .filter(|binding| {
                        matches!(binding.button, input::Button::L | input::Button::R)
                    }),
            );
        }
        library::launch_bindings(bindings, self.game.as_ref().is_some_and(|game| game.linked))
    }

    pub(super) fn live_layout(&self) -> Layout {
        self.game
            .as_ref()
            .map_or(self.controls_layout, super::Running::input_layout)
    }

    pub(super) fn hotkey_rows(&self) -> Vec<HotkeyRow> {
        let bindings = self.live_bindings();
        library::hotkey_rows(&self.shell.hotkeys, &|key| {
            bindings.iter().find_map(|binding| match binding.control {
                Control::Key(usage) if ui_key_for_usage(usage) == Some(key) => Some(
                    library::row_name(self.live_layout(), binding.port, binding.button),
                ),
                _ => None,
            })
        })
    }

    /// The key or button pressed for a binding row: bind it, clear the
    /// row (Delete), or cancel (Escape). Tab is refused, as for hotkeys
    /// (Q74). In a game's settings the change becomes that game's override.
    pub(super) fn capture(&mut self, target: BindingTarget, control: Control) {
        self.controls_conflict = None;
        if self.capture_declared(target, input::edit::HostMove::Control(control)) {
            return;
        }
        if target.port == top_ui::settings::PROFILE_BINDINGS {
            self.capture_profile(target.row, control);
            return;
        }
        let layout = self.selected_layout();
        if let Some(profile) = self
            .port_pad_profile(layout, self.controls_game(), target.port)
            .filter(|p| target.row < p.actions().len())
        {
            self.capture_device(profile, target.port, target.row, control);
        } else {
            self.capture_pad(
                layout,
                target,
                control,
                self.pbc_md_pad(self.controls_game()),
            );
        }
    }

    pub(super) fn capture_pad(
        &mut self,
        layout: Layout,
        target: BindingTarget,
        control: Control,
        pbc_md_pad: Option<bool>,
    ) {
        let Some((port, title, rows)) = library::control_section(layout, target.port, pbc_md_pad)
        else {
            self.finish_controls_capture("Nothing changed.");
            return;
        };
        let Some(&(button, action)) = rows.get(target.row) else {
            self.finish_controls_capture("Nothing changed.");
            return;
        };
        let row = if layout == Layout::MegaDrive && pbc_md_pad.is_some() {
            if button == input::Button::Select {
                action.into()
            } else {
                format!("{action} on {}", title.to_lowercase())
            }
        } else {
            library::row_name(layout, port, button)
        };
        let game = self.controls_game().map(str::to_owned);
        let mut bindings = self.binding_layer(layout, game.as_deref());
        let outcome = match control {
            Control::Key(0x29) => format!("Cancelled. {} is unchanged.", capitalised(&row)),
            Control::Key(0x2b) => format!(
                "Tab moves between controls, so it cannot be bound. {} is unchanged.",
                capitalised(&row)
            ),
            Control::Key(0x4c) => {
                input::clear_row(&mut bindings, port, button);
                format!("{} is now unbound.", capitalised(&row))
            }
            control => {
                let name = library::control_label(control, &key_label);
                let assigned = input::assign(&mut bindings, control, port, button);
                let mut outcome = format!("{name} now presses {row}.");
                for &(port, button) in &assigned.displaced {
                    let _ = write!(
                        outcome,
                        " It no longer presses {}.",
                        library::row_name(layout, port, button)
                    );
                }
                if let Some(&(other_port, other_button)) = assigned.displaced.first() {
                    self.controls_conflict = Some(PendingConflict {
                        layout,
                        game: game.clone(),
                        control,
                        row: (port, button),
                        message: t!(
                            "controls-conflict-moved",
                            control = name.as_str(),
                            row = row.as_str(),
                            other = library::row_name(layout, other_port, other_button)
                        ),
                        others: assigned.displaced,
                        previous: assigned.replaced,
                    });
                }
                if let Control::Key(usage) = control
                    && let Some(action) = self.hotkey(usage)
                {
                    let _ = write!(outcome, " It is also the {action} hotkey.");
                }
                outcome
            }
        };
        if !matches!(control, Control::Key(0x29 | 0x2b)) {
            self.store_layout_bindings(layout, game.as_deref(), bindings);
        }
        self.finish_controls_capture(outcome);
    }

    /// Store a layer: the global bindings, or a game's as overrides of them.
    /// A change that leaves the layer as stored writes nothing.
    #[cfg(test)]
    pub(super) fn store_bindings(&mut self, game: Option<&str>, bindings: Vec<input::Binding>) {
        self.store_layout_bindings(self.selected_layout(), game, bindings);
    }

    pub(super) fn store_layout_bindings(
        &mut self,
        layout: Layout,
        game: Option<&str>,
        bindings: Vec<input::Binding>,
    ) {
        if self.tdo_bindings(game) {
            crate::launch::tdo::save_bindings(&mut self.config.settings, game, &bindings);
            self.bindings_changed();
            return;
        }
        let config = &mut self.config.settings;
        match game {
            None if config.bindings(layout) == bindings => return,
            None => {
                let Some(table) = config.bindings_mut(layout) else {
                    return;
                };
                *table = bindings;
            }
            Some(game) => {
                let previous = config
                    .game_bindings(layout)
                    .get(game)
                    .map_or(&[][..], Vec::as_slice);
                let rows = input::overrides_for(config.bindings(layout), &bindings, previous);
                if rows == previous {
                    return;
                }
                let Some(table) = config.game_bindings_mut(layout) else {
                    return;
                };
                if rows.is_empty() {
                    table.remove(game);
                } else {
                    table.insert(game.to_owned(), rows);
                }
            }
        }
        self.bindings_changed();
    }

    /// Save the bindings and hand the running game its own.
    pub(super) fn bindings_changed(&mut self) {
        self.save_config();
        let bindings = self.base_bindings();
        if let Some(game) = &mut self.game
            && let Err(error) = game.core.send(Command::ConfigureInput(
                bindings,
                super::input_profiles::bindings(&self.config.settings, &game.key),
            ))
        {
            self.report(error);
        }
    }

    pub(super) fn binding_edit(&mut self, edit: BindingEdit) {
        let game = self.controls_game().map(str::to_owned);
        let layout = self.selected_layout();
        if !matches!(edit, BindingEdit::ResolveConflict(_)) {
            self.controls_conflict = None;
        }
        if self.declared_edit(&edit) {
            return;
        }
        if self.tdo_bindings(game.as_deref()) && self.reset_tdo_binding(&edit, game.as_deref()) {
            return;
        }
        match (edit, game) {
            (BindingEdit::SelectPeripheral { port, choice }, _) => {
                self.input_profile_port = port;
                self.input_profile =
                    choice.and_then(|index| self.compatible_profiles().get(index).copied());
            }
            (BindingEdit::SwapPlayers(a, b), _) => self.swap_players(a, b),
            (BindingEdit::ResolveConflict(choice), _) => self.resolve_conflict(choice),
            (BindingEdit::Reset(top_ui::settings::PROFILE_BINDINGS), _) => self.reset_profile(None),
            (BindingEdit::UseGlobal(target), _)
                if target.port == top_ui::settings::PROFILE_BINDINGS =>
            {
                self.reset_profile(Some(target.row));
            }
            (BindingEdit::Reset(index), None) => {
                if let Some(profile) = self.port_pad_profile(layout, None, index) {
                    self.reset_device(profile, index, None);
                    return;
                }
                if let Some((port, _, rows)) = library::binding_section(layout, index)
                    && let Some(table) = self.config.settings.bindings_mut(layout)
                {
                    input::reset_layout_rows(table, layout, port, |button| {
                        rows.iter().any(|&(candidate, _)| candidate == button)
                    });
                    self.bindings_changed();
                }
            }
            (BindingEdit::UseGlobal(target), Some(game)) => {
                if let Some(profile) = self
                    .port_pad_profile(layout, Some(&game), target.port)
                    .filter(|p| target.row < p.actions().len())
                {
                    self.reset_device(profile, target.port, Some(target.row));
                    return;
                }
                let binding = target_binding(layout, target, self.pbc_md_pad(Some(&game)));
                if let (Some((port, button)), Some(rows)) = (
                    binding,
                    self.config
                        .settings
                        .game_bindings_mut(layout)
                        .and_then(|games| games.get_mut(&game)),
                ) {
                    rows.retain(|row| (row.port, row.button) != (port, button));
                    if rows.is_empty()
                        && let Some(games) = self.config.settings.game_bindings_mut(layout)
                    {
                        games.remove(&game);
                    }
                    self.bindings_changed();
                }
            }
            (BindingEdit::ResetGame, Some(game)) => {
                if layout != Layout::Libretro
                    && self.game_family(&game) == Some(top_content::Family::Atari8Bit)
                {
                    self.reset_a8_controls(&game);
                } else {
                    self.reset_game_input(&game, layout);
                }
            }
            _ => {}
        }
    }

    fn reset_tdo_binding(&mut self, edit: &BindingEdit, game: Option<&str>) -> bool {
        let layout = Layout::Snes;
        let mut bindings = self.binding_layer(layout, game);
        match (edit, game) {
            (BindingEdit::Reset(port), None) => {
                if let Some((port, _, _)) = library::binding_section(layout, *port) {
                    input::reset_layout_rows(&mut bindings, layout, port, |_| true);
                }
            }
            (BindingEdit::UseGlobal(target), Some(_)) => {
                if let Some((port, button)) = target_binding(layout, *target, None) {
                    input::clear_row(&mut bindings, port, button);
                    for binding in crate::launch::tdo::global_bindings(&self.config.settings) {
                        if (binding.port, binding.button) == (port, button) {
                            input::assign(&mut bindings, binding.control, port, button);
                        }
                    }
                }
            }
            (BindingEdit::ResetGame, Some(_)) => {
                bindings = crate::launch::tdo::global_bindings(&self.config.settings);
            }
            _ => return false,
        }
        self.store_layout_bindings(layout, game, bindings);
        true
    }

    #[allow(clippy::too_many_lines)] // One reset per layout.
    fn reset_game_input(&mut self, game: &str, layout: Layout) {
        let mut inherited = Vec::new();
        if let Some(running) = self
            .game
            .as_ref()
            .filter(|r| r.key == game && !r.is_pbc() && r.hosted.is_none())
        {
            let keys = match running.family {
                top_content::Family::MegaDrive | top_content::Family::S32x => {
                    &top_session::PAD_KEYS[..]
                }
                top_content::Family::MasterSystem => &top_session::SMS_PORT_KEYS[..],
                top_content::Family::Atari2600 => &top_session::A2600_PORT_KEYS[..],
                top_content::Family::Snes => &top_session::SNES_PORT_KEYS,
                top_content::Family::Nes | top_content::Family::Fds => &top_session::NES_PORT_KEYS,
                _ => &[],
            };
            for &key in keys {
                if self
                    .config
                    .settings
                    .game_options
                    .get(game)
                    .is_some_and(|opts| opts.contains_key(key))
                {
                    let default = match layout {
                        Layout::MasterSystem | Layout::Snes | Layout::Nes => "pad",
                        Layout::Atari2600 => "joystick",
                        _ => "3",
                    };
                    inherited.push(top_host_api::HostEvent {
                        at: None,
                        kind: top_host_api::HostEventKind::Option {
                            key: key.into(),
                            value: self.port_setting(None, key).unwrap_or(default).into(),
                        },
                    });
                }
            }
        }
        let profiles_changed =
            if let Some(options) = self.config.settings.game_options.get_mut(game) {
                let before = options.len();
                options.retain(|key, _| !key.starts_with("input."));
                let removed = before != options.len();
                if options.is_empty() {
                    self.config.settings.game_options.remove(game);
                }
                removed
            } else {
                false
            };
        let changed = if layout == Layout::MegaDrive {
            let removed_sms = self.pbc_md_pad(Some(game)).is_some()
                && self
                    .config
                    .settings
                    .game_sms_bindings
                    .remove(game)
                    .is_some();
            library::reset_game_controls(&mut self.config.settings, game) || removed_sms
        } else {
            let config = &mut self.config.settings;
            let mut changed = config
                .game_bindings_mut(layout)
                .is_some_and(|games| games.remove(game).is_some());
            if matches!(
                layout,
                Layout::MasterSystem
                    | Layout::Atari2600
                    | Layout::Atari7800
                    | Layout::Snes
                    | Layout::Nes
                    | Layout::PcFx
                    | Layout::Jaguar
            ) && let Some(options) = config.game_options.get_mut(game)
            {
                let keys: &[&str] = match layout {
                    Layout::MasterSystem => &top_session::SMS_PORT_KEYS,
                    Layout::Atari2600 => &top_session::A2600_PORT_KEYS,
                    Layout::Atari7800 => &top_runtime::launch::a7800::A7800_PORT_KEYS,
                    Layout::Snes => &top_session::SNES_PORT_KEYS,
                    Layout::Nes => &top_session::NES_PORT_KEYS,
                    Layout::PcFx => &crate::launch::pcfx::PORTS,
                    Layout::Jaguar => &crate::launch::jag::PORTS,
                    _ => &[],
                };
                for key in keys {
                    changed |= options.remove(*key).is_some();
                }
                if options.is_empty() {
                    config.game_options.remove(game);
                }
            }
            changed
        };
        if changed || profiles_changed {
            self.bindings_changed();
            if layout == Layout::PcFx {
                let devices = crate::launch::pcfx::ports(&self.config.settings, game);
                if let Some(running) = self.game.as_mut().filter(|running| running.key == game) {
                    for (port, device) in [0, 1].into_iter().zip(devices) {
                        if let Err(error) = running
                            .core
                            .send(top_runtime::Command::SetPortDevice { port, device })
                        {
                            self.report(error);
                            break;
                        }
                    }
                }
            }
            if layout == Layout::Jaguar {
                let devices = self.jag_devices(Some(game));
                if let Some(running) = self.game.as_mut().filter(|running| running.key == game) {
                    for (port, device) in [0, 1].into_iter().zip(devices) {
                        if let Err(error) = running
                            .core
                            .send(top_runtime::Command::SetPortDevice { port, device })
                        {
                            self.report(error);
                            break;
                        }
                    }
                }
            }
            for event in inherited {
                if let Some(running) = &mut self.game
                    && let Err(error) = running.core.send(Command::Input(event))
                {
                    self.report(error);
                }
            }
        }
    }

    /// A shortcut for a hotkey, from the Hotkeys page. A shortcut another
    /// action holds moves here, and the page says so (Q74).
    pub(super) fn hotkey_edit(&mut self, index: usize, shortcut: Option<KeyboardShortcut>) {
        let Some(&action) = Hotkey::ALL.get(index) else {
            return;
        };
        let outcome = match self.shell.hotkeys.bind(action, shortcut) {
            Err(_) => format!(
                "This shortcut is reserved. {} is unchanged.",
                action.title()
            ),
            Ok(displaced) => {
                let mut outcome = match shortcut {
                    Some(shortcut) => format!(
                        "{} is now {}.",
                        action.title(),
                        library::shortcut_text(shortcut)
                    ),
                    None => format!("{} has no shortcut now.", action.title()),
                };
                if let Some(holder) = displaced {
                    let _ = write!(outcome, " {} has none now.", holder.title());
                }
                let bindings = self.live_bindings();
                let pad = shortcut
                    .filter(|s| s.modifiers.is_none())
                    .and_then(|s| {
                        bindings.iter().find(|b| {
                            matches!(b.control, Control::Key(usage)
                                if ui_key_for_usage(usage) == Some(s.logical_key))
                        })
                    })
                    .map(|b| library::row_name(self.live_layout(), b.port, b.button));
                if let Some(row) = pad {
                    let _ = write!(outcome, " That key also presses {row}.");
                }
                let changed: Vec<Hotkey> =
                    [Some(action), displaced].into_iter().flatten().collect();
                library::store_hotkeys(
                    &self.shell.hotkeys,
                    &mut self.config.settings.hotkeys,
                    &changed,
                );
                self.save_config();
                outcome
            }
        };
        self.finish_controls_capture(outcome);
    }
}

fn describe_tdo_buttons(section: &mut top_ui::settings::PortBindings, device: u32) {
    for row in &mut section.rows {
        let label = match (row.action.as_str(), device) {
            ("X", 5) => t!("tdo-control-fire"),
            ("X", 513) => t!("tdo-control-coin"),
            ("X", _) => {
                row.inactive = true;
                continue;
            }
            ("Y", _) => "A".into(),
            ("A", _) => "C".into(),
            ("Select", _) => "X".into(),
            ("Start", _) if device != 513 => "P".into(),
            _ => continue,
        };
        row.action = label;
    }
}

fn target_binding(
    layout: Layout,
    target: BindingTarget,
    pbc_md_pad: Option<bool>,
) -> Option<(input::Port, input::Button)> {
    let (port, _, rows) = library::control_section(layout, target.port, pbc_md_pad)?;
    let &(button, _) = rows.get(target.row)?;
    Some((port, button))
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
