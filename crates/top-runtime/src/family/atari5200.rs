// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 controller jacks. A two-port console has the first two.

use top_host_api::{DeviceControls, DevicePath, a5200::Profile, controls::ControlSpec};
use top_session::{A5200_KEYPAD, A5200_MASTERPLAY, A5200_STICK, A5200_TRAKBALL};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::input::{Binding, HostSource, a5200};

pub static RUNTIME: &dyn FamilyRuntime = &Atari5200;

struct Atari5200;

const fn device(
    unit: Profile,
    label: &'static str,
    controls: Option<&'static DeviceControls>,
) -> DeviceDecl {
    DeviceDecl {
        id: unit as u32,
        label,
        controls,
        keys: if controls.is_some() {
            Some(&A5200_KEYPAD)
        } else {
            None
        },
    }
}

const DEVICES: &[DeviceDecl] = &[
    device(Profile::Cx52, "CX52 Controller", Some(&A5200_STICK)),
    device(Profile::Trackball, "CX53 Trak-Ball", Some(&A5200_TRAKBALL)),
    device(Profile::Wico, "Wico Command Control", Some(&A5200_STICK)),
    device(
        Profile::Masterplay,
        "Masterplay Interface",
        Some(&A5200_MASTERPLAY),
    ),
    device(Profile::Disconnected, "Disconnected", None),
];

const fn jack(port: u32, label: &'static str) -> PortDecl {
    PortDecl {
        path: DevicePath::port(port),
        label,
        devices: DEVICES,
    }
}

const PORTS: &[PortDecl] = &[
    jack(0, "Port 1"),
    jack(1, "Port 2"),
    jack(2, "Port 3"),
    jack(3, "Port 4"),
];

impl FamilyRuntime for Atari5200 {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn control_defaults(
        &self,
        path: DevicePath,
        device: &DeviceControls,
        control: &ControlSpec,
        first_of_kind: bool,
        _older: &[Binding],
    ) -> Option<Vec<HostSource>> {
        a5200::defaults(path, device, control, first_of_kind)
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use top_core::{
        a5200::{Config, Device, FirmwareRole},
        cartridge::a5200::resolve,
    };
    use top_host_api::CoreSession as _;
    use top_session::{A5200Seed, A5200Session};

    use super::*;
    use crate::family::check_ports;

    #[test]
    fn every_jack_of_the_5200_matches_the_session_with_every_unit() {
        let units = [
            Device::Cx52,
            Device::Trackball,
            Device::Wico,
            Device::Masterplay,
            Device::Disconnected,
        ];
        let image = resolve(&[0; 4096], None).unwrap();
        for first in 0..units.len() {
            let config = Config {
                jacks: std::array::from_fn(|jack| units[(first + jack) % units.len()]),
                ..Config::default()
            };
            let mut session = A5200Session::boot(
                &image,
                config,
                FirmwareRole::Open,
                None,
                A5200Seed::Default,
                NonZeroU64::MIN,
            )
            .unwrap();
            assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        }
    }
}
