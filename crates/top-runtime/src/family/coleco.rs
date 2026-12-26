// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision`: two controller ports, each with the same choice of units.
//!
//! The Roller Controller fills both ports. Port 1 then has the ball and the
//! first of its hand controllers, and port 2 the second one.

use top_host_api::{
    DeviceControls, DeviceKeys, DevicePath, EnhancementClass, OptionDef, OptionValue,
};
use top_session::coleco::{
    COLECO_DRIVING, COLECO_HAND, COLECO_NONE, COLECO_ROLLER, COLECO_SUPER_ACTION, DRIVING, HAND,
    HAND_KEYS, ROLLER, ROLLER_KEYS, SUPER_ACTION, SUPER_ACTION_KEYS,
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::launch::coleco::VIDEO_KEY;

pub static RUNTIME: &dyn FamilyRuntime = &ColecoVision;

struct ColecoVision;

impl FamilyRuntime for ColecoVision {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn options(&self) -> Vec<OptionDef> {
        vec![OptionDef {
            key: VIDEO_KEY.into(),
            label: "Console profile".into(),
            description: "Choose the video standard. Each console needs its own BIOS.".into(),
            category: None,
            values: [("ntsc", "60 Hz (NTSC)"), ("pal", "50 Hz (PAL)")]
                .map(|(key, label)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .into(),
            default: "ntsc".into(),
            takes_effect_on_load: true,
            enhancement: Some(EnhancementClass::Configuration),
        }]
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
    use std::num::NonZeroU64;

    use top_core::coleco::{Cartridge, Config};
    use top_host_api::CoreSession;
    use top_session::{ColecoSession, coleco::ColecoBoot};

    use super::{super::check_ports, *};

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
