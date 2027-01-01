// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 controller jacks. The paddles declare their controls. The other
//! devices keep the family's older layout ([`FamilyRuntime::keeps_older_controls`]).
//!
//! # Default sources of a pair of paddles
//!
//! 1. The rows that the player has for the jack in the older table: left and
//!    right turn the first knob, up and down the second, `B` and `A` are the
//!    two buttons. They turn a knob as fast as before, to one percent.
//! 2. The mouse: across for the first knob, down for the second, and its first
//!    two buttons. The first jack with paddles has it.
//! 3. The left stick places the first knob and the right stick the second, on the
//!    controller that the player's rows name for the jack. Both do it from side to
//!    side: a knob turns to the left and to the right, and each hand has one.

use top_host_api::{
    DeviceControls, DevicePath,
    controls::{Axis, ControlKind, ControlSpec, Side},
};
use top_session::{
    A2600_AMIGA_MOUSE, A2600_ATARI_MOUSE, A2600_BOOSTER_GRIP, A2600_COMPUMATE, A2600_DRIVING,
    A2600_JOYSTICK, A2600_JOYSTICK_2B, A2600_KEYPAD, A2600_LIGHT_GUN, A2600_MEGA_DRIVE_PAD,
    A2600_MINDLINK, A2600_PADDLE_PAIR, A2600_PADDLES, A2600_TRACKBALL,
};

use super::{DeviceDecl, FamilyRuntime, PortDecl};
use crate::input::{
    AxisBinding, AxisSource, Binding, Button, HostSource, older_controls, older_pairs,
};

/// A held direction, in percent of the plain speed: about 1500 resistance steps
/// in each field, 0.75 s from end to end. 65,536 steps in 60 fields are 1092.
const HELD: u16 = 137;
/// The same for the mouse: about 340 steps for one count. 65,536 steps in 1024
/// counts are 64.
const MOUSE: u16 = 531;

// The two devices that only save have no name of their own in the session.
const SAVE_KEY: u32 = 8;
const ATARI_VOX: u32 = 9;

pub static RUNTIME: &dyn FamilyRuntime = &Atari2600;

struct Atari2600;

const fn device(id: u32, label: &'static str) -> DeviceDecl {
    DeviceDecl {
        id,
        label,
        controls: if id == A2600_PADDLES {
            Some(&A2600_PADDLE_PAIR)
        } else {
            None
        },
        keys: None,
    }
}

/// The last two are for the right jack only.
const DEVICES: &[DeviceDecl] = &[
    device(A2600_JOYSTICK, "Joystick"),
    device(A2600_PADDLES, "Paddles"),
    device(A2600_DRIVING, "Driving controller"),
    device(A2600_KEYPAD, "Keypad"),
    device(A2600_BOOSTER_GRIP, "Booster Grip"),
    device(A2600_MEGA_DRIVE_PAD, "Mega Drive pad"),
    device(A2600_JOYSTICK_2B, "Joystick 2B+"),
    device(A2600_TRACKBALL, "Trak-Ball"),
    device(A2600_ATARI_MOUSE, "Atari mouse"),
    device(A2600_AMIGA_MOUSE, "Amiga mouse"),
    device(A2600_COMPUMATE, "CompuMate keyboard"),
    device(A2600_MINDLINK, "MindLink"),
    device(A2600_LIGHT_GUN, "XG-1 light gun"),
    device(0, "Nothing"),
    device(SAVE_KEY, "SaveKey"),
    device(ATARI_VOX, "AtariVox"),
];

const PORTS: &[PortDecl] = &[
    PortDecl {
        path: DevicePath::port(0),
        label: "Left jack",
        devices: DEVICES.split_at(DEVICES.len() - 2).0,
    },
    PortDecl {
        path: DevicePath::port(1),
        label: "Right jack",
        devices: DEVICES,
    },
];

impl FamilyRuntime for Atari2600 {
    fn ports(&self) -> &'static [PortDecl] {
        PORTS
    }

    fn control_defaults(
        &self,
        path: DevicePath,
        device: &DeviceControls,
        control: &ControlSpec,
        first_of_kind: bool,
        older: &[Binding],
    ) -> Option<Vec<HostSource>> {
        if device != &A2600_PADDLE_PAIR {
            return None;
        }
        let turned = |source, sensitivity| AxisBinding {
            source,
            sensitivity,
            ..AxisBinding::default()
        };
        let mut row = Vec::new();
        match control.kind {
            ControlKind::Absolute { slot: knob, .. } => {
                // The controller of the player's rows, when they have one.
                let slot = older
                    .iter()
                    .filter(|row| row.port as u32 == path.port)
                    .find_map(|row| row.control.slot())
                    .unwrap_or_else(|| u8::try_from(path.port).unwrap_or(0));
                let (stick, axis, ends) = if knob == 0 {
                    (Side::Left, Axis::X, [Button::Left, Button::Right])
                } else {
                    (Side::Right, Axis::Y, [Button::Up, Button::Down])
                };
                let like = turned(AxisSource::None, HELD);
                row.extend(older_pairs(older, path.port, ends, like));
                if first_of_kind {
                    row.push(HostSource::Axis(turned(AxisSource::Mouse(axis), MOUSE)));
                }
                row.push(HostSource::Axis(
                    AxisSource::Stick {
                        slot,
                        stick,
                        axis: Axis::X,
                    }
                    .into(),
                ));
            }
            ControlKind::Action { bit, .. } => {
                let button = if bit == 0 { Button::B } else { Button::A };
                row.extend(older_controls(older, path.port, button).map(HostSource::Control));
                if first_of_kind {
                    let button = u8::from(bit != 0);
                    row.push(HostSource::Axis(AxisSource::MouseButton(button).into()));
                }
            }
            _ => {}
        }
        Some(row)
    }

    fn keeps_older_controls(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use std::{
        num::NonZeroU64,
        sync::{Arc, Mutex},
    };

    use top_core::a2600::{Config, Controller};
    use top_host_api::{
        CoreSession as _, DeviceInput, HostEventKind, PortSet as _, Time, TrackballInput,
    };
    use top_session::{A2600Session, A2600Settings};

    use super::*;
    use crate::{
        family::check_ports,
        input::{
            Control, ControlChange, Declares, Input, InputProvider, Layout, ProfileBindings,
            Sticks, declared_devices, option_key,
        },
    };

    fn session(controllers: [Controller; 2], eeprom_slot: bool) -> A2600Session {
        let config = Config {
            controllers,
            eeprom_slot,
            ..Config::default()
        };
        let rom = vec![0xea; 4096];
        A2600Session::new(
            A2600Settings::new(config),
            rom.into(),
            None,
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    #[test]
    fn both_jacks_of_the_2600_match_the_session_with_every_device() {
        for port in PORTS {
            for device in port.devices {
                let mut session = session([Controller::Joystick; 2], true);
                let jack = port.path.port;
                session.set_device(jack, device.id).unwrap();
                assert_eq!(
                    check_ports(PORTS, session.ports()),
                    Ok(()),
                    "{}",
                    device.label
                );
            }
        }
    }

    #[test]
    fn the_light_gun_aims_over_the_whole_picture() {
        use crate::session::RuntimeSession as _;
        let plain = session([Controller::Joystick; 2], false);
        assert_eq!(plain.a2600_gun_window(), None);
        assert_eq!(plain.software_gun_geometry(), None);

        let gun = session([Controller::Joystick, Controller::LightGun], false);
        let window = gun.window();
        let height = window.height;
        assert_eq!(gun.a2600_gun_window(), Some([window.first, height]));
        let geometry = gun.software_gun_geometry().unwrap();
        assert_eq!(geometry.source, [160, u32::from(height)]);
        assert_eq!(geometry.beam, [160, height]);
    }

    #[derive(Default)]
    struct Hands {
        changes: Vec<ControlChange>,
        mouse: TrackballInput,
        sticks: Sticks,
    }

    #[derive(Clone, Default)]
    struct Desk(Arc<Mutex<Hands>>);

    impl InputProvider for Desk {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            let changes = std::mem::take(&mut self.0.lock().unwrap().changes);
            changes.into_iter().for_each(change);
        }
        fn mouse(&mut self) -> TrackballInput {
            std::mem::take(&mut self.0.lock().unwrap().mouse)
        }
        fn sticks(&mut self) -> Sticks {
            self.0.lock().unwrap().sticks
        }
    }

    /// A player at a machine that takes every event.
    struct Rig {
        desk: Desk,
        input: Input,
        session: A2600Session,
        field: u64,
    }

    impl Rig {
        fn new(controllers: [Controller; 2]) -> Self {
            let desk = Desk::default();
            let layout = Layout::Atari2600;
            let input = Input::for_layout(desk.clone(), layout.defaults(), layout)
                .declares(Declares::Mixed);
            let session = session(controllers, false);
            Self {
                desk,
                input,
                session,
                field: 0,
            }
        }

        fn press(&self, control: Control, pressed: bool) {
            let change = ControlChange { control, pressed };
            self.desk.0.lock().unwrap().changes.push(change);
        }

        fn mouse(&self, delta: [i16; 2], buttons: u8) {
            self.desk.0.lock().unwrap().mouse = TrackballInput { delta, buttons };
        }

        /// The samples of the paddles that one field sends, by jack.
        fn field(&mut self) -> Vec<(u32, DeviceInput)> {
            let ports = self.session.ports();
            self.input.observe_declared(&declared_devices(ports));
            let devices = [0, 1].map(|port| ports.device(port));
            let mut samples = Vec::new();
            let cut = Time::md(self.field);
            self.input
                .latch(self.field, cut, devices, |event| {
                    if let HostEventKind::Device { path, input } = event.kind {
                        samples.push((path.port, input));
                    }
                    Ok(())
                })
                .unwrap();
            self.field += 1;
            samples
        }
    }

    fn knobs(input: &DeviceInput) -> [i32; 2] {
        [input.axes[0], input.axes[1]]
    }

    /// Both knobs of a sample are where they were with the older events, to one
    /// part in a hundred of a motion of 1500 steps.
    fn assert_near(input: &DeviceInput, places: [i32; 2]) {
        for (now, place) in knobs(input).into_iter().zip(places) {
            assert!(now.abs_diff(place) <= 15, "{now} for {place}");
        }
    }

    const PADDLES: Controller = Controller::Paddles;
    const STICK: Controller = Controller::Joystick;

    /// The speeds from before the declared controls: 1500 steps for a held
    /// direction, 340 for a count of the mouse, from the middle. To the right
    /// and down, the resistance falls.
    #[test]
    fn the_paddles_of_both_jacks_turn_as_fast_as_before() {
        for (controllers, jack, right, down) in [
            ([PADDLES, STICK], 0, 0x4f, 0x51),
            ([STICK, PADDLES], 1, 0x0f, 0x0e),
        ] {
            let keys = Layout::Atari2600.defaults();
            let port = [crate::input::Port::One, crate::input::Port::Two][jack as usize];
            let has =
                |usage, button| keys.contains(&Binding::new(Control::Key(usage), port, button));
            assert!(has(right, Button::Right) && has(down, Button::Down));
            let mut rig = Rig::new(controllers);
            let first = rig.field();
            assert_eq!(first.len(), 1);
            assert_eq!((first[0].0, knobs(&first[0].1)), (jack, [32_768; 2]));
            rig.press(Control::Key(right), true);
            assert_near(&rig.field()[0].1, [31_268, 32_768]);
            rig.press(Control::Key(right), false);
            rig.press(Control::Key(down), true);
            assert_near(&rig.field()[0].1, [31_268, 31_268]);
            rig.press(Control::Key(down), false);
            rig.mouse([-3, 2], 1);
            let sample = rig.field()[0].1;
            assert_near(&sample, [31_268 + 1020, 31_268 - 680]);
            assert_eq!(sample.actions, 1);
            rig.press(Control::Key(right), true);
            let last = (0..40).filter_map(|_| rig.field().pop()).last().unwrap();
            assert_eq!(last.1.axes[0], 0);
        }
    }

    /// With paddles in both jacks, the mouse turns those of the first one.
    #[test]
    fn the_mouse_turns_the_paddles_of_one_jack() {
        let mut rig = Rig::new([PADDLES, PADDLES]);
        assert_eq!(rig.field().len(), 2);
        rig.mouse([10, 0], 1);
        let samples = rig.field();
        assert_eq!(samples.len(), 1);
        assert_eq!((samples[0].0, samples[0].1.actions), (0, 1));
        assert_near(&samples[0].1, [29_368, 32_768]);
    }

    /// A row of the older table drives the knob until the paddle has a row of
    /// its own.
    #[test]
    fn the_paddles_follow_the_older_rows_until_they_have_their_own() {
        let mut rig = Rig::new([PADDLES, STICK]);
        rig.field();
        let mut rows = Layout::Atari2600.defaults();
        let moved = Control::Key(0x1d);
        crate::input::assign(&mut rows, moved, crate::input::Port::One, Button::Right);
        rig.input
            .configure(rows.clone(), ProfileBindings::default());
        rig.press(moved, true);
        assert_near(&rig.field()[0].1, [31_268, 32_768]);
        rig.press(moved, false);
        rig.field();

        let mut profiles = ProfileBindings::default();
        let key = option_key(DevicePath::port(0), A2600_PADDLE_PAIR.key, "first-knob");
        assert!(profiles.declared.read(&key, r#"{"Key":27}"#));
        rig.input.configure(rows, profiles);
        rig.press(moved, true);
        assert!(rig.field().is_empty());
    }

    #[test]
    fn a_stick_places_the_knob_of_its_side() {
        let mut rig = Rig::new([PADDLES, STICK]);
        rig.field();
        rig.desk.0.lock().unwrap().sticks[0] = [i16::MAX, 0, i16::MIN, 0];
        assert_eq!(knobs(&rig.field()[0].1), [0, 65_535]);
    }
}
