// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision`: two controller ports, each with the same choice of units.
//!
//! The Roller Controller fills both ports. Port 1 then has the ball and the
//! first of its hand controllers, and port 2 the second one.

use std::num::NonZeroU64;

use top_host_api::{
    CoreSession, DeviceControls, DeviceKeys, DevicePath, EnhancementClass, FrameRef, OptionDef,
    OptionValue, PortSet, SaveDecl, StateError, Time,
    saves::{ClockPart, FirstImage, SaveForm, SaveOwner, SaveSize},
};
use top_session::{
    ColecoSession, FrameDigests,
    coleco::{
        COLECO_DRIVING, COLECO_HAND, COLECO_NONE, COLECO_ROLLER, COLECO_SUPER_ACTION, DRIVING,
        Em1Session, HAND, HAND_KEYS, ROLLER, ROLLER_KEYS, SUPER_ACTION, SUPER_ACTION_KEYS,
    },
    save_set::SaveSet,
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::{
    launch::coleco::{BOARD_KEY, CONTROLLERS_KEY, Console, MODULE_KEY, VIDEO_KEY},
    save_media::SaveStore,
    session::{FieldCadence, FixedVsyncField, RuntimeSession},
};

pub static RUNTIME: &dyn FamilyRuntime = &ColecoVision;

struct ColecoVision;

pub(crate) const SAVES: &[SaveDecl] = &[SaveDecl {
    key: "eeprom",
    label: "Cartridge EEPROM",
    owner: SaveOwner::Content { role: "cartridge" },
    size: SaveSize::ByContent { most: 0x8000 },
    form: SaveForm::Raw,
    clock: ClockPart::None,
    extension: "sav",
    first: FirstImage::Fill(0xff),
}];

impl FamilyRuntime for ColecoVision {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        SAVES
    }

    fn options(&self) -> Vec<OptionDef> {
        vec![
            choice(
                VIDEO_KEY,
                "Console profile",
                "Choose the video standard. Each console needs its own BIOS.",
                [("ntsc", "60 Hz (NTSC)"), ("pal", "50 Hz (PAL)")],
            ),
            choice(
                MODULE_KEY,
                "Super Game Module",
                "Add 32 KB of RAM and an AY-3-8910 sound chip.",
                [("off", "Off"), ("on", "On")],
            ),
            choice(
                CONTROLLERS_KEY,
                "Controllers",
                "The Roller Controller uses both ports and keeps both hand controllers.",
                [
                    ("hands", "Hand Controllers"),
                    ("roller", "Roller Controller"),
                ],
            ),
            choice(
                BOARD_KEY,
                "Cartridge board",
                "Automatic detects the board. Select the EEPROM for 64 KB Activision saves.",
                [
                    ("auto", "Automatic"),
                    ("activision", "Activision without EEPROM"),
                    ("24c02", "Activision + 24C02"),
                    ("24c08", "Activision + 24C08"),
                    ("24c16", "Activision + 24C16"),
                    ("24c256", "Activision + 24C256"),
                ],
            ),
        ]
    }
}

fn choice<const N: usize>(
    key: &str,
    label: &str,
    description: &str,
    values: [(&str, &str); N],
) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: description.into(),
        category: None,
        default: values[0].0.into(),
        values: values
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

impl RuntimeSession for Console {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        ColecoSession::ticks_per_second()
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.session.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        self.session.device(0)
    }

    fn port_two_device(&self) -> Option<u32> {
        self.session.device(1)
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn frame_digests(&mut self) -> Option<FrameDigests> {
        self.session.digests()
    }

    fn saves(&mut self) -> Option<&mut SaveSet> {
        Some(self.session.saves())
    }

    fn take_save_store(&mut self) -> Option<SaveStore> {
        self.files.take()
    }
}

/// Only the adapter's clock, detected fields and jacks reach the driver.
impl RuntimeSession for Em1Session {
    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        self.unit().cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        RuntimeSession::ticks_per_second(self.unit())
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        RuntimeSession::fixed_vsync_field(self.unit())
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let info = self.take_last_field()?;
        Some(FieldCadence {
            ticks: info.end.edge.saturating_sub(info.start.edge),
            aligned: info.aligned,
        })
    }

    fn state_hash(&mut self) -> Result<u64, StateError> {
        Em1Session::state_hash(self)
    }

    fn active_lines(&self) -> Option<u32> {
        Some(self.av_info().height)
    }

    fn port_one_device(&self) -> Option<u32> {
        self.device(0)
    }

    fn port_two_device(&self) -> Option<u32> {
        self.device(1)
    }

    fn console_switches(&self) -> Option<top_session::ConsoleSwitches> {
        Some(self.unit().console_switches())
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        self.unit().retained_picture()
    }

    fn frame_digests(&mut self) -> Option<FrameDigests> {
        self.unit().digests()
    }
}

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Controller port 1",
        devices: &[
            HAND_UNIT,
            SUPER_ACTION_UNIT,
            DRIVING_UNIT,
            roller(&ROLLER, &ROLLER_KEYS),
            EMPTY,
        ],
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Controller port 2",
        devices: &[
            HAND_UNIT,
            SUPER_ACTION_UNIT,
            DRIVING_UNIT,
            roller(&HAND, &HAND_KEYS),
            EMPTY,
        ],
    },
];

const HAND_UNIT: DeviceDecl = DeviceDecl {
    id: COLECO_HAND,
    label: "Hand Controller",
    controls: Some(&HAND),
    keys: Some(&HAND_KEYS),
};

const SUPER_ACTION_UNIT: DeviceDecl = DeviceDecl {
    id: COLECO_SUPER_ACTION,
    label: "Super Action Controller",
    controls: Some(&SUPER_ACTION),
    keys: Some(&SUPER_ACTION_KEYS),
};

const DRIVING_UNIT: DeviceDecl = DeviceDecl {
    id: COLECO_DRIVING,
    label: "Expansion Module #2",
    controls: Some(&DRIVING),
    keys: None,
};

const EMPTY: DeviceDecl = DeviceDecl {
    id: COLECO_NONE,
    label: "Disconnected",
    controls: None,
    keys: None,
};

const fn roller(controls: &'static DeviceControls, keys: &'static DeviceKeys) -> DeviceDecl {
    DeviceDecl {
        id: COLECO_ROLLER,
        label: "Roller Controller",
        controls: Some(controls),
        keys: Some(keys),
    }
}

#[cfg(test)]
mod tests {
    use top_core::coleco::{Cartridge, Config};
    use top_session::coleco::ColecoBoot;

    use super::{super::check_ports, *};

    #[test]
    fn activision_memory_belongs_to_the_cartridge() {
        super::super::check_saves("coleco", SAVES).unwrap();
        assert_eq!(SAVES[0].first, FirstImage::Fill(0xff));
    }

    #[test]
    fn the_list_is_what_the_session_answers_with_every_unit() {
        let mut session = ColecoSession::boot(
            ColecoBoot {
                config: Config::default(),
                firmware: Some(vec![0; 0x2000].into()),
                cartridge: Cartridge::Empty,
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        let session = session.ports();
        check_ports(PORTS, session).unwrap();
        for port in PORTS {
            for device in port.devices {
                session.set_device(port.path.port, device.id).unwrap();
                assert_eq!(session.device(port.path.port), Some(device.id));
                check_ports(PORTS, session)
                    .unwrap_or_else(|error| panic!("{}: {error}", device.label));
            }
        }
    }
}
