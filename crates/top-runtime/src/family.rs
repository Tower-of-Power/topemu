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
//! 3. A family adds its row to [`FAMILIES`] together with its file. The mapping
//!    page then shows its declared controls.

use std::{collections::BTreeSet, ptr};

use top_content::Family;
use top_host_api::{DeviceControls, DeviceKeys, DevicePath, PortSet};

mod coleco;
mod intv;
mod vb;

/// The families that answer here. The others keep the mapping page they have.
pub static FAMILIES: &[(Family, &dyn FamilyRuntime)] = &[
    (Family::ColecoVision, &coleco::ColecoVision),
    (Family::Intellivision, &intv::Intellivision),
    (Family::VirtualBoy, &vb::VirtualBoy),
];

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
    /// The id that [`PortSet::set_device`] takes. It is 0 on the console and
    /// in a socket, where nothing is chosen by id.
    pub id: u32,
    /// English name.
    pub label: &'static str,
    pub controls: Option<&'static DeviceControls>,
    pub keys: Option<&'static DeviceKeys>,
}

/// Ports looked at for one that the list does not have.
const PORTS: u32 = 8;

/// Whether a port list says what the session answers: the same choice of
/// devices on each port, and the controls and keys of the ones plugged in now.
/// A port may be empty; the console always has what the list says.
///
/// # Errors
/// Names the first place where the two differ.
pub fn check_ports(declared: &[PortDecl], session: &dyn PortSet) -> Result<(), String> {
    for path in (0..PORTS)
        .map(DevicePath::port)
        .chain([DevicePath::CONSOLE])
    {
        let there = session.controls(path).is_some()
            || session.keys(path).is_some()
            || (path != DevicePath::CONSOLE && !session.devices(path.port).is_empty());
        if there && !declared.iter().any(|port| port.path == path) {
            return Err(format!("{path:?} is not in the list"));
        }
    }
    for (place, port) in declared.iter().enumerate() {
        let path = port.path;
        if declared[..place].iter().any(|other| other.path == path) {
            return Err(format!("{path:?} is declared twice"));
        }
        // Only a port has ids to ask for. A console or a socket has the one
        // device that its answers match.
        let is_port = path.sockets == [0; 3] && path != DevicePath::CONSOLE;
        if is_port {
            let offered: BTreeSet<_> = session
                .devices(path.port)
                .iter()
                .map(|device| device.id)
                .collect();
            let listed: BTreeSet<_> = port.devices.iter().map(|device| device.id).collect();
            if offered != listed {
                return Err(format!(
                    "{path:?} takes the devices {offered:?}, and the list has {listed:?}"
                ));
            }
        }
        let id = is_port.then(|| session.device(path.port)).flatten();
        let (controls, keys) = (session.controls(path), session.keys(path));
        let fits = |device: &DeviceDecl| {
            id.is_none_or(|id| id == device.id)
                && same(device.controls, controls)
                && same(device.keys, keys)
        };
        let empty =
            path != DevicePath::CONSOLE && id.is_none() && controls.is_none() && keys.is_none();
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

    const LIST: &[PortDecl] = &[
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
        case: Option<&'static DeviceControls>,
        offers: Vec<PortDevice>,
    }

    impl Session {
        fn with(id: Option<u32>, port: Option<&'static DeviceControls>) -> Self {
            Self {
                id,
                port,
                case: Some(&CASE),
                offers: offers(&[1, 2]),
            }
        }
    }

    fn offers(ids: &[u32]) -> Vec<PortDevice> {
        ids.iter()
            .map(|&id| PortDevice {
                id,
                label: String::new(),
            })
            .collect()
    }

    impl PortSet for Session {
        fn devices(&self, port: u32) -> &[PortDevice] {
            if port == 0 { &self.offers } else { &[] }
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
            match path {
                DevicePath::CONSOLE => self.case,
                _ => self.port.filter(|_| path.port == 0),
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
            let result = check_ports(LIST, &Session::with(id, port));
            assert_eq!(result.is_ok(), fits, "{id:?}: {result:?}");
        }
    }

    #[test]
    fn a_list_with_too_much_or_too_little_is_refused() {
        let session = Session::with(Some(1), Some(&PAD));
        for (list, why) in [
            (vec![LIST[0], LIST[1], LIST[1]], "twice"),
            (vec![LIST[0]], "not in the list"),
            (vec![LIST[1]], "not in the list"),
        ] {
            let error = check_ports(&list, &session).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
        for ids in [&[1][..], &[1, 2, 3], &[]] {
            let session = Session {
                offers: offers(ids),
                ..Session::with(Some(1), Some(&PAD))
            };
            let error = check_ports(LIST, &session).unwrap_err();
            assert!(error.contains("takes the devices"), "{error}");
        }
        // Nobody unplugs a console.
        let bare = Session {
            case: None,
            ..Session::with(None, None)
        };
        assert!(check_ports(LIST, &bare).is_err());
    }
}
