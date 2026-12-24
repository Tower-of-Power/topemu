// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy outside a session (ADR-0046).

use top_host_api::DevicePath;
use top_session::vb::{PAD, VB_PAD};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &VirtualBoy;

struct VirtualBoy;

/// The controller is wired to the console, so nothing else fits its port.
const PORTS: &[PortDecl] = &[PortDecl {
    path: DevicePath::port(0),
    label: "Controller port",
    devices: &[DeviceDecl {
        id: VB_PAD,
        label: "Controller",
        controls: Some(&PAD),
        keys: None,
    }],
}];

impl FamilyRuntime for VirtualBoy {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{family::check_ports, launch::vb::boot};

    #[test]
    fn the_ports_are_those_of_the_session() {
        let session = boot(vec![0; 0x400].into(), None, []).unwrap();
        check_ports(PORTS, &session).unwrap();
    }
}
