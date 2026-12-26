// SPDX-License-Identifier: MPL-2.0
//! The SG-1000 and SC-3000 keep both pads beside the cartridge connector.
//! Only GB-800 wiring supplies a pointer there.

use top_host_api::DevicePath;
use top_session::{SG_TABLET, SG_TABLET_ID, SG_TABLET_PORT};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &Sg1000;

struct Sg1000;

const fn pad(port: u32, label: &'static str) -> PortDecl {
    PortDecl {
        path: DevicePath::port(port),
        label,
        devices: &[DeviceDecl {
            id: 1,
            label: "SG/SC pad",
            controls: None,
            keys: None,
        }],
    }
}

pub(super) const PAD_ONE: PortDecl = pad(0, "Port 1");
pub(super) const PAD_TWO: PortDecl = pad(1, "Port 2");
pub(super) const TABLET: PortDecl = PortDecl {
    path: DevicePath::port(SG_TABLET_PORT),
    label: "GB-800",
    devices: &[DeviceDecl {
        id: SG_TABLET_ID,
        label: "Sega Graphic Board (GB-800)",
        controls: Some(&SG_TABLET),
        keys: None,
    }],
};

impl FamilyRuntime for Sg1000 {
    fn ports(&self) -> &'static [PortDecl] {
        &[PAD_ONE, PAD_TWO, TABLET]
    }

    fn keeps_older_controls(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use top_host_api::{CoreSession, GunInput, HostEventKind};
    use top_session::{SmsBoard, SmsBoardChoice, SmsSettings};

    use super::*;
    use crate::input::{ControlChange, Input, InputProvider, Layout, declared_devices};
    use crate::{HostPointer, PortStatus};

    struct Pen(GunInput);

    impl InputProvider for Pen {
        fn poll(&mut self, _: u64, _: &mut dyn FnMut(ControlChange)) {}

        fn gun(&mut self) -> Option<GunInput> {
            Some(self.0)
        }
    }

    #[test]
    fn sg_tablet_latches_the_cartridge_pointer_beside_both_pads() {
        for key in ["auto", "sg-tablet"] {
            let mut session = SmsSettings::new(SmsBoard::Sg1000Ntsc)
                .with_cartridge_board(SmsBoardChoice::from_key(key))
                .load(Box::from([0x76]), None, None, NonZeroU64::MIN)
                .unwrap();
            let attached = key == "sg-tablet";
            let ports = RUNTIME.ports();
            let present = if attached { ports } else { &ports[..2] };
            super::super::check_ports(present, session.ports()).unwrap();
            let pointer = PortStatus::read(session.ports()).pointer;
            assert_eq!(
                pointer,
                attached.then(|| HostPointer::of(SG_TABLET_PORT, &SG_TABLET).unwrap())
            );
            let aim = GunInput {
                x: 88,
                y: 55,
                offscreen: false,
                buttons: 1,
            };
            let layout = Layout::MasterSystem;
            let mut input =
                Input::for_layout(Pen(aim), layout.defaults(), layout).declares(RUNTIME.declares());
            input.set_discrete_board(true);
            input.observe_declared(&declared_devices(session.ports()));
            let mut events = Vec::new();
            input
                .latch(0, session.cut(), [Some(1); 2], |event| {
                    events.push(event.kind.clone());
                    session.push_event(event)
                })
                .unwrap();
            for port in 0..2 {
                assert!(events.contains(&HostEventKind::Pad { port, buttons: 0 }));
            }
            assert_eq!(
                events.contains(&HostEventKind::Gun {
                    port: SG_TABLET_PORT,
                    secondary: false,
                    input: aim,
                }),
                attached
            );
        }
    }
}
