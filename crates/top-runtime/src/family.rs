// SPDX-License-Identifier: MPL-2.0
//! What a declared family tells the desktop without a session (ADR-0064 §2.5).
//!
//! Only [`FamilyRuntime::ports`] exists now. The mapping page for all games
//! reads it, because no session is open there to ask
//! (ADR-0065 §11, ADR-0067 K9).
//!
//! # Rules
//!
//! 1. A port list names the session's own constants, by reference. It never
//!    repeats a control or a key.
//! 2. A family's tests plug in each device and call [`check_ports`], so that
//!    the list and the session cannot drift apart.

use std::ptr;

use top_host_api::{DeviceControls, DeviceKeys, DevicePath, PortSet};

pub trait FamilyRuntime: Sync {
    /// The devices each port takes, the console's own controls included.
    fn ports(&self) -> &'static [PortDecl];
}

/// One place that takes a device.
#[derive(Clone, Copy, Debug)]
pub struct PortDecl {
    pub path: DevicePath,
    /// English name: "Controller port 1".
    pub label: &'static str,
    /// The devices it takes. The first is there when nothing was chosen.
    pub devices: &'static [DeviceDecl],
}

#[derive(Clone, Copy, Debug)]
pub struct DeviceDecl {
    /// The id that [`PortSet::set_device`] takes.
    pub id: u32,
    /// English name.
    pub label: &'static str,
    pub controls: Option<&'static DeviceControls>,
    pub keys: Option<&'static DeviceKeys>,
}

/// Whether a port list says what the session answers for the devices that are
/// plugged in now.
///
/// # Errors
/// Names the first place where the two differ.
pub fn check_ports(declared: &[PortDecl], session: &dyn PortSet) -> Result<(), String> {
    for (place, port) in declared.iter().enumerate() {
        let path = port.path;
        if declared[..place].iter().any(|other| other.path == path) {
            return Err(format!("{path:?} is declared twice"));
        }
        // Only a port has an id to ask for. A console or a socket has the one
        // device that its answers match.
        let id = (path.sockets == [0; 3] && path != DevicePath::CONSOLE)
            .then(|| session.device(path.port))
            .flatten();
        let (controls, keys) = (session.controls(path), session.keys(path));
        let fits = |device: &DeviceDecl| {
            id.is_none_or(|id| id == device.id)
                && same(device.controls, controls)
                && same(device.keys, keys)
        };
        let empty = id.is_none() && controls.is_none() && keys.is_none();
        if !empty && !port.devices.iter().any(fits) {
            return Err(format!(
                "{path:?} holds device {id:?} with controls {:?} and keys {:?}, which the list does not have",
                controls.map(|controls| controls.key),
                keys.map(|keys| keys.key),
            ));
        }
    }
    Ok(())
}

/// The same declaration, by content: a constant may have two addresses.
fn same<T: PartialEq>(one: Option<&T>, other: Option<&T>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => ptr::eq(one, other) || one == other,
        (None, None) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use top_host_api::{ControlError, PortDevice};

    use super::*;

    const PAD: DeviceControls = DeviceControls {
        key: "pad",
        controls: &[],
        motors: &[],
    };
    const CASE: DeviceControls = DeviceControls { key: "case", ..PAD };
    const WHEEL: DeviceControls = DeviceControls {
        key: "wheel",
        ..PAD
    };

    const fn device(id: u32, controls: &'static DeviceControls) -> DeviceDecl {
        DeviceDecl {
            id,
            label: controls.key,
            controls: Some(controls),
            keys: None,
        }
    }

    const PORTS: &[PortDecl] = &[
        PortDecl {
            path: DevicePath::CONSOLE,
            label: "Console",
            devices: &[device(0, &CASE)],
        },
        PortDecl {
            path: DevicePath::port(0),
            label: "Port 1",
            devices: &[device(1, &PAD), device(2, &WHEEL)],
        },
    ];

    struct Session {
        id: Option<u32>,
        port: Option<&'static DeviceControls>,
    }

    impl PortSet for Session {
        fn devices(&self, _: u32) -> &[PortDevice] {
            &[]
        }
        fn device(&self, port: u32) -> Option<u32> {
            // A console port is no port: it must not be asked for.
            assert_eq!(port, 0);
            self.id
        }
        fn set_device(&mut self, _: u32, _: u32) -> Result<(), ControlError> {
            Err(ControlError::Unsupported)
        }
        fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
            if path == DevicePath::CONSOLE {
                Some(&CASE)
            } else {
                self.port
            }
        }
    }

    #[test]
    fn a_list_matches_the_session_with_each_device() {
        for (id, port, fits) in [
            (Some(1), Some(&PAD), true),
            (Some(2), Some(&WHEEL), true),
            (None, None, true),
            (Some(1), Some(&WHEEL), false),
            (Some(3), Some(&PAD), false),
            (Some(1), None, false),
        ] {
            let result = check_ports(PORTS, &Session { id, port });
            assert_eq!(result.is_ok(), fits, "{id:?}: {result:?}");
        }
        let twice = [PORTS[0], PORTS[0]];
        let session = Session {
            id: None,
            port: None,
        };
        assert!(check_ports(&twice, &session).is_err());
    }
}
