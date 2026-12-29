// SPDX-License-Identifier: MPL-2.0
//! The Dreamcast outside a session: four controller ports (ADR-0060).

use crate::{
    config::Config,
    launch::dc::{BROADCAST_KEY, REGION_KEY, chosen_broadcast, chosen_region, console_profile},
};
use top_core::dc::{Broadcast, ConsoleProfile, ConsoleRegion, VMU_FLASH_LEN, format_default_flash};
use top_host_api::{
    DevicePath, SaveDecl, SaveId,
    clock::{CivilTime, ClockDecl, ClockKind},
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::dc::{CONTROLLER, CONTROLS, EMPTY, VMU, memory_unit};

use super::{DeviceDecl, FamilyRuntime, PortDecl, UnitSlot};

pub static RUNTIME: &dyn FamilyRuntime = &Dreamcast;

struct Dreamcast;

const DEVICES: &[DeviceDecl] = &[
    DeviceDecl {
        id: CONTROLLER,
        label: "Dreamcast controller",
        controls: Some(&CONTROLS),
        keys: None,
    },
    DeviceDecl {
        id: EMPTY,
        label: "Nothing",
        controls: None,
        keys: None,
    },
];

const fn port(port: u32, label: &'static str) -> PortDecl {
    PortDecl {
        path: DevicePath::port(port),
        label,
        devices: DEVICES,
    }
}

const PORTS: &[PortDecl] = &[
    port(0, "Controller port 1"),
    port(1, "Controller port 2"),
    port(2, "Controller port 3"),
    port(3, "Controller port 4"),
];

// The flash follows the console across games and cable changes. A unit
// follows its tag across consoles and sockets (ADR-0070 N1, U2 and U6).
pub(crate) const SAVES: &[SaveDecl] = &[
    SaveDecl {
        key: "flash",
        label: "Console flash memory",
        owner: SaveOwner::Console,
        size: SaveSize::Fixed(0x2_0000),
        form: SaveForm::Raw,
        clock: ClockPart::Beside,
        extension: "sav",
        first: FirstImage::Generated,
    },
    SaveDecl {
        key: "memory-unit",
        label: "Visual Memory Unit",
        owner: SaveOwner::Unit,
        size: SaveSize::Fixed(0x2_0000),
        form: SaveForm::Raw,
        clock: ClockPart::Beside,
        extension: "sav",
        first: FirstImage::Generated,
    },
];

const fn clock(path: DevicePath, role: &'static str) -> ClockDecl {
    ClockDecl {
        path,
        role,
        kind: ClockKind::Date {
            fixed: CivilTime::Y2000,
        },
    }
}

const fn socket(port: u32, slot: u8) -> ClockDecl {
    clock(
        DevicePath {
            port,
            sockets: [slot, 0, 0],
        },
        SAVES[1].key,
    )
}

const CLOCKS: &[ClockDecl] = &[
    clock(DevicePath::CONSOLE, SAVES[0].key),
    socket(0, 1),
    socket(0, 2),
    socket(1, 1),
    socket(1, 2),
    socket(2, 1),
    socket(2, 2),
    socket(3, 1),
    socket(3, 2),
];

const fn unit_slot(port: u32, socket: u8, label: &'static str) -> UnitSlot {
    UnitSlot {
        at: memory_unit(DevicePath {
            port,
            sockets: [socket, 0, 0],
        }),
        device: VMU,
        label,
    }
}

pub(crate) const SLOTS: &[UnitSlot; 8] = &[
    unit_slot(0, 1, "Memory unit socket A1"),
    unit_slot(0, 2, "Memory unit socket A2"),
    unit_slot(1, 1, "Memory unit socket B1"),
    unit_slot(1, 2, "Memory unit socket B2"),
    unit_slot(2, 1, "Memory unit socket C1"),
    unit_slot(2, 2, "Memory unit socket C2"),
    unit_slot(3, 1, "Memory unit socket D1"),
    unit_slot(3, 2, "Memory unit socket D2"),
];

pub(crate) const fn console_key(profile: ConsoleProfile) -> &'static str {
    match (profile.region, profile.broadcast) {
        (ConsoleRegion::Japan, Broadcast::Ntsc) => "jp-ntsc",
        (ConsoleRegion::Japan, Broadcast::Pal) => "jp-pal",
        (ConsoleRegion::Japan, Broadcast::PalM) => "jp-palm",
        (ConsoleRegion::Japan, Broadcast::PalN) => "jp-paln",
        (ConsoleRegion::NorthAmerica, Broadcast::Ntsc) => "us-ntsc",
        (ConsoleRegion::NorthAmerica, Broadcast::Pal) => "us-pal",
        (ConsoleRegion::NorthAmerica, Broadcast::PalM) => "us-palm",
        (ConsoleRegion::NorthAmerica, Broadcast::PalN) => "us-paln",
        (ConsoleRegion::Europe, Broadcast::Ntsc) => "eu-ntsc",
        (ConsoleRegion::Europe, Broadcast::Pal) => "eu-pal",
        (ConsoleRegion::Europe, Broadcast::PalM) => "eu-palm",
        (ConsoleRegion::Europe, Broadcast::PalN) => "eu-paln",
    }
}

impl FamilyRuntime for Dreamcast {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }

    fn unit_slots(&self) -> &'static [UnitSlot] {
        SLOTS
    }

    fn unit_first_image(&self, id: SaveId) -> Option<Vec<u8>> {
        if id.decl != 1 || id.validate(SAVES).is_err() {
            return None;
        }
        let mut flash = vec![0; VMU_FLASH_LEN];
        let formatted = format_default_flash(flash.as_mut_slice());
        debug_assert!(formatted);
        Some(flash)
    }

    fn clocks(&self) -> &'static [ClockDecl] {
        CLOCKS
    }

    fn console(&self, config: &Config, key: &str) -> &'static str {
        // With automatic region selection the library cannot safely pick
        // a flash file to reset until the disc has been opened.
        let setting = |name: &str| {
            config
                .game_options
                .get(key)
                .and_then(|options| options.get(name))
                .or_else(|| config.options.get(name))
                .map(String::as_str)
        };
        chosen_region(setting(REGION_KEY)).map_or("", |region| {
            console_key(console_profile(
                region,
                chosen_broadcast(setting(BROADCAST_KEY)),
            ))
        })
    }

    fn has_console_memory(&self, _: &Config, _: &str) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use top_host_api::CoreSession as _;

    use super::*;
    use crate::family::check_ports;
    use crate::input::{
        Button, Control, ControlChange, Input, Layout, ScriptedInput, declared_devices,
        default_bindings,
    };

    #[test]
    fn flash_selection_follows_the_global_and_game_television_standard() {
        let mut config = Config::default();
        config.options.insert(BROADCAST_KEY.into(), "ntsc".into());
        assert_eq!(RUNTIME.console(&config, "game"), "");
        config.options.insert(REGION_KEY.into(), "europe".into());
        assert_eq!(RUNTIME.console(&config, "game"), "eu-ntsc");
        for (value, expected) in [("pal", "eu-pal"), ("auto", "eu-pal"), ("unknown", "eu-pal")] {
            config
                .game_options
                .entry("game".into())
                .or_default()
                .insert(BROADCAST_KEY.into(), value.into());
            assert_eq!(RUNTIME.console(&config, "game"), expected);
            assert_eq!(RUNTIME.console(&config, "other"), "eu-ntsc");
        }
    }

    #[test]
    fn desktop_controls_reach_the_controller_and_release() {
        let mut session = crate::launch::dc::tests::session();
        let mut desk = ScriptedInput::default();
        for control in [
            Control::Key(0x28), // Enter for Start
            Control::Gamepad(0, Button::Right),
            Control::Gamepad(0, Button::B),
            Control::Gamepad(0, Button::L),
        ] {
            for (field, pressed) in [(0, true), (1, false)] {
                desk.push(field, ControlChange { control, pressed });
            }
        }
        let mut input = Input::for_layout(desk, default_bindings(), Layout::Declared);
        for (field, actions, left) in [(0, 0x89, 255), (1, 0, 0)] {
            input.observe_declared(&declared_devices(session.ports()));
            let devices = [session.ports().device(0), session.ports().device(1)];
            input
                .latch(field, session.cut(), devices, |event| {
                    session.push_event(event)
                })
                .unwrap();
            let sample = session.ports().device_state(DevicePath::port(0)).unwrap();
            assert_eq!(sample.actions, actions);
            assert_eq!(sample.axes[..4], [128, 128, left, 0]);
        }
    }

    #[test]
    fn the_list_is_what_the_session_answers() {
        let mut session = crate::launch::dc::tests::session();
        assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        assert_eq!(crate::family::check_saves("dc", SAVES), Ok(()));
        assert_eq!(crate::family::check_unit_slots(SLOTS, SAVES), Ok(()));
        for port in 0..4 {
            for device in DEVICES {
                session.ports().set_device(port, device.id).unwrap();
                assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
            }
        }
        let generated = RUNTIME.unit_first_image(SLOTS[0].at).unwrap();
        assert_eq!(generated.len(), VMU_FLASH_LEN);
        assert_eq!(&generated[255 * 512..255 * 512 + 16], &[0x55; 16]);
        assert_eq!(RUNTIME.unit_first_image(top_session::dc::FLASH), None);
    }
}
