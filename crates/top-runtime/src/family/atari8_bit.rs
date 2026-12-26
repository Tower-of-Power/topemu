// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS ports and their desktop defaults.

use top_host_api::{
    DeviceControls, DevicePath,
    controls::{Axis, ControlKind, ControlSpec, Hint},
};
use top_session::a8::{
    A8_EMPTY, A8_JOYSTICK, A8_LIGHT_GUN, A8_PADDLES, CONSOLE, JOYSTICK, KEYBOARD, LIGHT_GUN,
    PADDLES,
};

use crate::input::{AxisBinding, AxisSource, Binding, Button, Control, HOST_BUTTONS, HostSource};

use super::{DeviceDecl, FamilyRuntime, PortDecl};

pub static RUNTIME: &dyn FamilyRuntime = &Atari8Bit;

struct Atari8Bit;

const fn device(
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

const DEVICES: &[DeviceDecl] = &[
    device(A8_JOYSTICK, "Joystick", Some(&JOYSTICK)),
    device(A8_PADDLES, "Paddle Pair", Some(&PADDLES)),
    device(A8_LIGHT_GUN, "XG-1", Some(&LIGHT_GUN)),
    device(A8_EMPTY, "Disconnected", None),
];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Port 1",
        devices: DEVICES,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Port 2",
        devices: DEVICES,
    },
    PortDecl {
        path: DevicePath::CONSOLE,
        label: "Console",
        // The mapping page and panel offer the keyboard even while unplugged.
        // At a live cut only the attached variant accepts keyboard levels.
        devices: &[
            DeviceDecl {
                keys: Some(&KEYBOARD),
                ..device(0, "XEGS keyboard", Some(&CONSOLE))
            },
            device(0, "Console", Some(&CONSOLE)),
        ],
    },
];

impl FamilyRuntime for Atari8Bit {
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
        use Button::{A, B, Down, Left, Right, Select, Start, Up, X};

        if ![&JOYSTICK, &PADDLES, &LIGHT_GUN, &CONSOLE].contains(&device) {
            return None;
        }
        let player = u8::try_from(path.port).unwrap_or_default();
        let pad = |button| Control::Gamepad(player, button);
        let key = |button| {
            let pair = match button {
                Up => [0x52, 0x0c],
                Down => [0x51, 0x0e],
                Left => [0x50, 0x0d],
                Right => [0x4f, 0x0f],
                B => [0x04, 0x11],
                A => [0x16, 0x10],
                _ => return None,
            };
            pair.get(usize::from(player)).copied().map(Control::Key)
        };

        if let ControlKind::Absolute { slot, .. } = control.kind {
            let (axis, low, high) = if slot == 0 {
                (Axis::X, Left, Right)
            } else {
                (Axis::Y, Up, Down)
            };
            let mut rows: Vec<_> = [Some((pad(low), pad(high))), key(low).zip(key(high))]
                .into_iter()
                .flatten()
                .map(|(low, high)| {
                    HostSource::Axis(AxisBinding {
                        source: AxisSource::Controls {
                            low: Some(low),
                            high: Some(high),
                        },
                        counts: true,
                        ..AxisBinding::default()
                    })
                })
                .collect();
            if first_of_kind {
                rows.push(HostSource::Axis(AxisBinding {
                    source: AxisSource::Mouse(axis),
                    counts: true,
                    ..AxisBinding::default()
                }));
            }
            return Some(rows);
        }

        let Hint::Pad(id) = control.hint else {
            return Some(Vec::new());
        };
        let button = HOST_BUTTONS[usize::from(id)];
        if device == &CONSOLE {
            let usage = match button {
                Start => 0x28,
                Select => 0x15,
                X => 0x12,
                _ => return Some(Vec::new()),
            };
            return Some(vec![
                HostSource::Control(Control::Gamepad(0, button)),
                HostSource::Control(Control::Gamepad(1, button)),
                HostSource::Control(Control::Key(usage)),
            ]);
        }

        let mut rows: Vec<_> = [Some(pad(button)), key(button)]
            .into_iter()
            .flatten()
            .map(HostSource::Control)
            .collect();
        if device == &PADDLES && first_of_kind {
            rows.push(HostSource::Axis(
                AxisSource::MouseButton(u8::from(button == A)).into(),
            ));
        }
        Some(rows)
    }
}

#[cfg(test)]
mod tests {
    use top_core::a8::ControllerKind;
    use top_host_api::CoreSession as _;

    use super::*;
    use crate::{family::check_ports, input::a8::tests::session};

    /// The adjustment dialog sets one sensitivity for every source of a knob,
    /// so the keys and the mouse start from the same one.
    #[test]
    fn a_paddle_starts_with_the_plain_sensitivity_on_every_source() {
        for control in PADDLES.controls {
            if !matches!(control.kind, ControlKind::Absolute { .. }) {
                continue;
            }
            let row = Atari8Bit
                .control_defaults(DevicePath::port(0), &PADDLES, control, true, &[])
                .unwrap();
            assert_eq!(row.len(), 3, "the pad, the keys and the mouse");
            for source in row {
                let HostSource::Axis(binding) = source else {
                    panic!("{source:?}");
                };
                assert!(binding.counts);
                assert_eq!(binding.sensitivity, 100);
            }
        }
    }

    #[test]
    fn xegs_keyboard_matches_the_registered_console_when_attached_and_detached() {
        let runtime = crate::family::of(top_content::Family::Atari8Bit).unwrap();
        let mut session = session([ControllerKind::Empty; 2], None);
        assert_eq!(check_ports(runtime.ports(), session.ports()), Ok(()));
        crate::input::a8::tests::attach_keyboard(&mut session);
        assert_eq!(check_ports(runtime.ports(), session.ports()), Ok(()));
        assert_eq!(session.ports().keys(DevicePath::CONSOLE), Some(&KEYBOARD));
    }

    #[test]
    fn both_ports_match_the_session_with_every_device() {
        let kinds = [
            ControllerKind::Joystick,
            ControllerKind::Paddles,
            ControllerKind::LightGun,
            ControllerKind::Empty,
        ];
        for (port, kind) in kinds.into_iter().enumerate() {
            let mut session = session([kind, kinds[(port + 1) % kinds.len()]], None);
            assert_eq!(check_ports(PORTS, session.ports()), Ok(()));
        }
    }
}
