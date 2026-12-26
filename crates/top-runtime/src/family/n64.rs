// SPDX-License-Identifier: MPL-2.0
//! The Nintendo 64: four controller ports, the connector in each controller
//! and the reset button (ADR-0059).

use top_host_api::{DeviceControls, DevicePath, SaveDecl};
use top_session::n64::{
    CONSOLE, CONTROLLER, N64_CONTROLLER, N64_CONTROLLER_PAK, N64_NO_PAK, N64_NOTHING,
    N64_RUMBLE_PAK, N64_TRANSFER_PAK, RUMBLE_PAK, SAVES,
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &N64;

struct N64;

const DEVICES: &[DeviceDecl] = &[
    DeviceDecl {
        id: N64_CONTROLLER,
        label: "Controller",
        controls: Some(&CONTROLLER),
        keys: None,
    },
    DeviceDecl {
        id: N64_NOTHING,
        label: "Disconnected",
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

const fn pak(
    id: u32,
    label: &'static str,
    controls: Option<&'static DeviceControls>,
) -> DeviceDecl {
    DeviceDecl {
        id,
        label,
        controls,
        keys: None,
    }
}

const PAKS: &[DeviceDecl] = &[
    pak(N64_NO_PAK, "Nothing", None),
    pak(N64_CONTROLLER_PAK, "Controller Pak", None),
    pak(N64_RUMBLE_PAK, "Rumble Pak", Some(&RUMBLE_PAK)),
    pak(N64_TRANSFER_PAK, "Transfer Pak", None),
];

const fn connector(port: u32, label: &'static str) -> PortDecl {
    PortDecl {
        path: DevicePath {
            port,
            sockets: [1, 0, 0],
        },
        label,
        devices: PAKS,
    }
}

const PORTS: &[PortDecl] = &[
    port(0, "Controller port 1"),
    port(1, "Controller port 2"),
    port(2, "Controller port 3"),
    port(3, "Controller port 4"),
    connector(0, "Controller 1 connector"),
    connector(1, "Controller 2 connector"),
    connector(2, "Controller 3 connector"),
    connector(3, "Controller 4 connector"),
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Console",
        devices: &[DeviceDecl {
            id: 0,
            label: "Console buttons",
            controls: Some(&CONSOLE),
            keys: None,
        }],
    },
];

impl FamilyRuntime for N64 {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn saves(&self) -> &'static [SaveDecl] {
        &SAVES
    }
}

#[cfg(test)]
mod tests {
    use top_host_api::{CoreSession as _, HostEvent, HostEventKind};

    use super::{
        super::{check_ports, check_saves},
        *,
    };

    #[test]
    fn the_list_is_what_the_session_answers() {
        let mut session = crate::launch::n64::tests::session();
        assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        for port in 0..4 {
            for device in DEVICES {
                session.ports().set_device(port, device.id).unwrap();
                assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
            }
        }
        for port in PORTS.iter().filter(|port| port.path.sockets[0] != 0) {
            let accepted: Vec<_> = {
                let ports = session.ports();
                ports.set_device(port.path.port, N64_CONTROLLER).unwrap();
                let accepted = ports.socket_devices(port.path);
                accepted.iter().map(|device| device.id).collect()
            };
            let listed: Vec<_> = port.devices.iter().map(|device| device.id).collect();
            assert_eq!(accepted, listed);
            for device in [N64_RUMBLE_PAK, N64_NO_PAK] {
                let kind = HostEventKind::Attach {
                    path: port.path,
                    device,
                };
                session.push_event(HostEvent { at: None, kind }).unwrap();
                assert_eq!(session.ports().socket_device(port.path), Some(device));
                assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
            }
        }
    }

    #[test]
    fn the_save_list_stands() {
        assert_eq!(check_saves("n64", &SAVES), Ok(()));
    }
}
