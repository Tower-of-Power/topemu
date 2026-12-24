// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 host input (ADR-0036 section 6).
//!
//! One report per jack goes out at every field cut. The guest only knows the
//! device plugged into the jack at cold entry; how the host drives it is a
//! setting that can change while the game runs and never joins the machine's
//! identity.
//!
//! A CX52 or Wico jack takes a host stick, digital directions with the centre
//! synthesized, or the mouse. A Masterplay jack only has a digital joystick
//! behind it, so it always takes the ends and the centre. A Trak-Ball jack
//! takes motion from the mouse, the directions and the stick.
//!
//! Every jack has a keypad. Jack 1 also reads fixed keyboard keys, and every
//! jack takes the keys the on-screen keypad holds. A tap shorter than a game's
//! polling interval is held for a few fields.
//!
//! Jacks 1 and 2 use the bindings of ports 1 and 2. Jacks 3 and 4 use the
//! third and fourth controllers with player 1's button layout.
use super::{Binding, Button, Control, Input, Port, apply_change, pad_masks};
use std::collections::BTreeSet;
use top_host_api::{
    EventError, HostEvent, HostEventKind, Time, TrackballInput,
    a5200::{ControllerInput, Key, Profile, digital_axis},
};

/// The controller jacks of a four-port console.
pub const A5200_JACKS: usize = 4;

/// Host sticks as `[left x, left y, right x, right y]` per controller slot,
/// positive to the right and down.
pub type Sticks = [[i16; 4]; A5200_JACKS];

/// Host triggers as `[left, right]` per controller slot, from 0 at rest to
/// `i16::MAX`.
pub type Triggers = [[i16; 2]; A5200_JACKS];

/// The dead zone used until the player changes it, in percent of travel.
pub const A5200_DEAD_ZONE: u8 = 15;

/// Fields a tapped keypad key stays down, so that a game that polls once in a
/// while cannot miss it.
const TAP_FIELDS: u8 = 4;
const KEYS: usize = 15;
/// Guest position units per mouse count for a joystick.
const MOUSE_STICK_STEP: i32 = 2;
/// Trak-Ball motion units per mouse count.
const MOUSE_BALL_STEP: i32 = 4;
/// Trak-Ball motion while a direction is held.
const BALL_KEY_MOTION: i32 = 40;
/// The largest motion the board's ramp takes either way.
const BALL_LIMIT: i32 = 75;
/// How far a stick must lean to count as a digital direction.
const DIGITAL_THRESHOLD: f32 = 0.5;

/// The keyboard keys of jack 1's keypad: the number row and the numeric
/// keypad, with `[` for `*` and `]` for `#`.
const KEYBOARD: [(Key, [u16; 2]); 12] = [
    (Key::One, [0x1e, 0x59]),
    (Key::Two, [0x1f, 0x5a]),
    (Key::Three, [0x20, 0x5b]),
    (Key::Four, [0x21, 0x5c]),
    (Key::Five, [0x22, 0x5d]),
    (Key::Six, [0x23, 0x5e]),
    (Key::Seven, [0x24, 0x5f]),
    (Key::Eight, [0x25, 0x60]),
    (Key::Nine, [0x26, 0x61]),
    (Key::Star, [0x2f, 0x55]),
    (Key::Zero, [0x27, 0x62]),
    (Key::Hash, [0x30, 0x63]),
];

/// How the host drives a CX52 or Wico jack.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum A5200Method {
    /// The controller's left stick; held directions take over.
    #[default]
    Analog,
    /// Directions and the left stick as an on or off joystick.
    Digital,
    /// Mouse motion moves a position that stays where it is left.
    Mouse,
    /// Player 1's right stick, for games played with two joysticks.
    RightStick,
}

impl A5200Method {
    /// The setting value; an unknown one selects the default.
    #[must_use]
    pub fn from_option(value: &str) -> Self {
        match value {
            "digital" => Self::Digital,
            "mouse" => Self::Mouse,
            "right-stick" => Self::RightStick,
            _ => Self::Analog,
        }
    }
}

/// The travel recorded for one host stick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StickCalibration {
    pub centre: [i16; 2],
    pub min: [i16; 2],
    pub max: [i16; 2],
}

impl Default for StickCalibration {
    fn default() -> Self {
        Self {
            centre: [0; 2],
            min: [i16::MIN; 2],
            max: [i16::MAX; 2],
        }
    }
}

impl StickCalibration {
    /// The least travel either side of the centre that is a usable record.
    pub const MIN_TRAVEL: i16 = 8_000;

    /// Whether each axis travelled far enough both ways.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        (0..2).all(|axis| {
            self.min[axis].saturating_add(Self::MIN_TRAVEL) <= self.centre[axis]
                && self.centre[axis].saturating_add(Self::MIN_TRAVEL) <= self.max[axis]
        })
    }

    /// `centre x, centre y, min x, min y, max x, max y`.
    #[must_use]
    pub fn to_setting(self) -> String {
        let [cx, cy] = self.centre;
        let [lx, ly] = self.min;
        let [hx, hy] = self.max;
        format!("{cx},{cy},{lx},{ly},{hx},{hy}")
    }

    /// `None` for text that is not six numbers or not a usable record.
    #[must_use]
    pub fn from_setting(text: &str) -> Option<Self> {
        let mut values = text.split(',').map(|value| value.trim().parse::<i16>());
        let mut next = || values.next()?.ok();
        let calibration = Self {
            centre: [next()?, next()?],
            min: [next()?, next()?],
            max: [next()?, next()?],
        };
        (values.next().is_none() && calibration.is_usable()).then_some(calibration)
    }

    fn axis(&self, raw: i16, axis: usize) -> f32 {
        let centre = f32::from(self.centre[axis]);
        let offset = f32::from(raw) - centre;
        let travel = if offset >= 0.0 {
            f32::from(self.max[axis]) - centre
        } else {
            centre - f32::from(self.min[axis])
        };
        (offset / travel.max(1.0)).clamp(-1.0, 1.0)
    }

    /// A stick as `-1.0..=1.0` per axis, with a round dead zone around the
    /// centre and the rest of the travel stretched over the full range.
    #[must_use]
    pub fn shape(&self, raw: [i16; 2], dead_zone: u8) -> [f32; 2] {
        let [x, y] = [self.axis(raw[0], 0), self.axis(raw[1], 1)];
        let reach = x.hypot(y);
        let dead = f32::from(dead_zone.min(90)) / 100.0;
        if reach <= dead {
            return [0.0; 2];
        }
        let scale = (reach - dead) / (1.0 - dead) / reach;
        [(x * scale).clamp(-1.0, 1.0), (y * scale).clamp(-1.0, 1.0)]
    }
}

/// The live host setup of one jack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A5200Stick {
    pub method: A5200Method,
    /// Percent of travel.
    pub dead_zone: u8,
    pub calibration: StickCalibration,
}

impl Default for A5200Stick {
    fn default() -> Self {
        Self {
            method: A5200Method::Analog,
            dead_zone: A5200_DEAD_ZONE,
            calibration: StickCalibration::default(),
        }
    }
}

/// A guest position from `-1.0..=1.0`: 0 left or up, 128 centre, 255 right or
/// down.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Clamped to a byte.
fn position(value: f32) -> u8 {
    let span = if value < 0.0 { 128.0 } else { 127.0 };
    (128.0 + (value.clamp(-1.0, 1.0) * span).round()).clamp(0.0, 255.0) as u8
}

#[derive(Clone, Debug)]
pub(super) struct State {
    /// The devices fixed at cold entry.
    profiles: [Profile; A5200_JACKS],
    sticks: [A5200Stick; A5200_JACKS],
    /// Where the mouse left each joystick.
    mouse: [[i32; 2]; A5200_JACKS],
    /// The motion each Trak-Ball was last told, or `None` when unknown.
    motion: [Option<[i16; 2]>; A5200_JACKS],
    /// Keys the on-screen keypad holds.
    held: [u16; A5200_JACKS],
    /// Fields each tapped key has left.
    taps: [[u8; KEYS]; A5200_JACKS],
}

impl Default for State {
    fn default() -> Self {
        Self {
            profiles: [Profile::Cx52; A5200_JACKS],
            sticks: [A5200Stick::default(); A5200_JACKS],
            mouse: [[128; 2]; A5200_JACKS],
            motion: [Some([0; 2]); A5200_JACKS],
            held: [0; A5200_JACKS],
            taps: [[0; KEYS]; A5200_JACKS],
        }
    }
}

impl State {
    /// A load or rewind moved the machine: drop pending taps and tell every
    /// Trak-Ball its motion again.
    pub(super) fn loaded(&mut self) {
        self.motion = [None; A5200_JACKS];
        self.taps = [[0; KEYS]; A5200_JACKS];
    }

    fn keys(&mut self, port: usize) -> u16 {
        let mut keys = self.held[port];
        for (bit, left) in self.taps[port].iter_mut().enumerate() {
            if *left > 0 {
                keys |= 1 << bit;
                *left -= 1;
            }
        }
        keys
    }
}

/// The controller slot whose stick drives a jack: the one bound to the port,
/// or the jack's own number.
fn slot(bindings: &[Binding], jack: usize) -> usize {
    let port = match jack {
        0 => Port::One,
        1 => Port::Two,
        _ => return jack,
    };
    bindings
        .iter()
        .find_map(|binding| match binding.control {
            Control::Gamepad(slot, _) if binding.port == port => Some(usize::from(slot)),
            _ => None,
        })
        .unwrap_or(jack)
}

/// The host stick a jack is steered with: the controller number and the
/// first of its two axes in [`Sticks`].
#[must_use]
pub fn a5200_stick_source(
    bindings: &[Binding],
    jack: usize,
    method: A5200Method,
) -> (usize, usize) {
    if method == A5200Method::RightStick {
        (slot(bindings, 0).min(A5200_JACKS - 1), 2)
    } else {
        (slot(bindings, jack).min(A5200_JACKS - 1), 0)
    }
}

/// The buttons of jack 3 or 4: player 1's controller layout on another
/// controller.
fn extra_mask(bindings: &[Binding], pressed: &BTreeSet<Control>, controller: u8) -> u16 {
    bindings
        .iter()
        .filter_map(|binding| match binding.control {
            Control::Gamepad(0, source) if binding.port == Port::One => pressed
                .contains(&Control::Gamepad(controller, source))
                .then_some(1 << binding.button as u8),
            _ => None,
        })
        .fold(0, |mask, bit| mask | bit)
}

impl Input {
    /// The devices in the jacks of the machine about to run, and how the host
    /// drives them.
    #[must_use]
    pub fn with_a5200(
        mut self,
        profiles: [Profile; A5200_JACKS],
        sticks: [A5200Stick; A5200_JACKS],
    ) -> Self {
        self.a5200.profiles = profiles;
        self.a5200.sticks = sticks;
        self
    }

    /// Takes effect at the next field's sample.
    pub(crate) fn set_a5200_sticks(&mut self, sticks: [A5200Stick; A5200_JACKS]) {
        self.a5200.sticks = sticks;
    }

    /// The keys the on-screen keypad holds on one jack. A key that goes down
    /// stays down long enough for the game to read it.
    pub(crate) fn set_a5200_keys(&mut self, port: u8, keys: u16) {
        let port = usize::from(port);
        if port >= A5200_JACKS {
            return;
        }
        let pressed = keys & !self.a5200.held[port];
        for (bit, left) in self.a5200.taps[port].iter_mut().enumerate() {
            if pressed & (1 << bit) != 0 {
                *left = TAP_FIELDS;
            }
        }
        self.a5200.held[port] = keys & 0x7fff;
    }

    #[allow(clippy::too_many_lines)] // One report per jack, in jack order.
    pub(super) fn latch_a5200(
        &mut self,
        field: u64,
        cut: Time,
        mut push: impl FnMut(HostEvent) -> Result<(), EventError>,
    ) -> Result<(), EventError> {
        self.provider.poll(field, &mut |change| {
            apply_change(&mut self.pressed, change);
        });
        let [one, two] = pad_masks(&self.bindings, &self.pressed, false);
        let masks = [
            one,
            two,
            extra_mask(&self.bindings, &self.pressed, 2),
            extra_mask(&self.bindings, &self.pressed, 3),
        ];
        let sticks = self.provider.sticks();
        let mouse = self.provider.mouse();
        let typed = KEYBOARD
            .iter()
            .filter(|(_, usages)| {
                usages
                    .iter()
                    .any(|&usage| self.pressed.contains(&Control::Key(usage)))
            })
            .fold(0, |keys, (key, _)| keys | key.mask());
        // The mouse drives the first jack that asks for it.
        let pointer = (0..A5200_JACKS).find(|&jack| match self.a5200.profiles[jack] {
            Profile::Trackball => true,
            Profile::Cx52 | Profile::Wico => self.a5200.sticks[jack].method == A5200Method::Mouse,
            Profile::Disconnected | Profile::Masterplay => false,
        });
        for (jack, mask) in masks.into_iter().enumerate() {
            let profile = self.a5200.profiles[jack];
            if profile == Profile::Disconnected {
                continue;
            }
            let bit = |button: Button| mask & (1 << button as u8) != 0;
            let mouse = if pointer == Some(jack) {
                mouse
            } else {
                TrackballInput::default()
            };
            let setup = self.a5200.sticks[jack];
            let shaped = |raw: [i16; 2]| setup.calibration.shape(raw, setup.dead_zone);
            let [lx, ly, _, _] = sticks
                .get(slot(&self.bindings, jack))
                .copied()
                .unwrap_or_default();
            let left = shaped([lx, ly]);
            // Each axis as its low and high directions.
            let pad = [
                (bit(Button::Left), bit(Button::Right)),
                (bit(Button::Up), bit(Button::Down)),
            ];
            let past = |value: f32| (value <= -DIGITAL_THRESHOLD, value >= DIGITAL_THRESHOLD);
            let digital = core::array::from_fn(|axis| {
                let lean = past(left[axis]);
                digital_axis(pad[axis].0 || lean.0, pad[axis].1 || lean.1)
            });
            let held_or = |analog: [u8; 2]| -> [u8; 2] {
                core::array::from_fn(|axis| {
                    let (low, high) = pad[axis];
                    if low || high {
                        digital_axis(low, high)
                    } else {
                        analog[axis]
                    }
                })
            };
            let mut keys = self.a5200.keys(jack);
            if jack == 0 {
                keys |= typed;
            }
            if bit(Button::Start) {
                keys |= Key::Start.mask();
            }
            if bit(Button::Select) {
                keys |= Key::Pause.mask();
            }
            let axes = match profile {
                Profile::Trackball => [128; 2],
                Profile::Masterplay => digital,
                Profile::Disconnected | Profile::Cx52 | Profile::Wico => match setup.method {
                    A5200Method::Analog => held_or(left.map(position)),
                    A5200Method::Digital => digital,
                    A5200Method::Mouse => {
                        let at = &mut self.a5200.mouse[jack];
                        for (value, delta) in at.iter_mut().zip(mouse.delta) {
                            *value = (*value + i32::from(delta) * MOUSE_STICK_STEP).clamp(0, 255);
                        }
                        held_or(at.map(|value| u8::try_from(value).unwrap_or(128)))
                    }
                    A5200Method::RightStick => {
                        let (controller, axis) =
                            a5200_stick_source(&self.bindings, jack, setup.method);
                        let raw = [sticks[controller][axis], sticks[controller][axis + 1]];
                        held_or(shaped(raw).map(position))
                    }
                },
            };
            let lower_fire = bit(Button::B) || mouse.buttons & 1 != 0;
            let upper_fire = bit(Button::A) || mouse.buttons & 2 != 0;
            let port = u8::try_from(jack).expect("four jacks");
            let mut event = |kind| {
                push(HostEvent {
                    at: Some(cut),
                    kind,
                })
            };
            event(HostEventKind::Atari5200(ControllerInput {
                port,
                axes,
                keys,
                lower_fire,
                upper_fire,
            }))?;
            if profile == Profile::Trackball {
                let motion: [i16; 2] = core::array::from_fn(|axis| {
                    let (low, high) = pad[axis];
                    // Small whole numbers, at most the ramp's limit.
                    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
                    let lean = (left[axis] * BALL_LIMIT as f32).round() as i32;
                    let total = i32::from(mouse.delta[axis]) * MOUSE_BALL_STEP
                        + BALL_KEY_MOTION * (i32::from(high) - i32::from(low))
                        + lean;
                    i16::try_from(total.clamp(-BALL_LIMIT, BALL_LIMIT)).unwrap_or(0)
                });
                // A zero report releases held motion, so it goes out once.
                if motion != [0; 2] || self.a5200.motion[jack] != Some([0; 2]) {
                    event(HostEventKind::Trackball {
                        port: u32::from(port),
                        input: TrackballInput {
                            delta: motion,
                            buttons: u8::from(lower_fire) | (u8::from(upper_fire) << 1),
                        },
                    })?;
                    self.a5200.motion[jack] = Some(motion);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{ControlChange, InputProvider, Layout};
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Host {
        changes: Arc<Mutex<Vec<ControlChange>>>,
        sticks: Arc<Mutex<Sticks>>,
        mouse: Arc<Mutex<TrackballInput>>,
    }

    impl InputProvider for Host {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            self.changes.lock().unwrap().drain(..).for_each(change);
        }
        fn sticks(&mut self) -> Sticks {
            *self.sticks.lock().unwrap()
        }
        fn mouse(&mut self) -> TrackballInput {
            std::mem::take(&mut *self.mouse.lock().unwrap())
        }
    }

    struct Rig {
        host: Host,
        input: Input,
        field: u64,
    }

    impl Rig {
        fn new(profiles: [Profile; 4], sticks: [A5200Stick; 4]) -> Self {
            let host = Host::default();
            let input = Input::for_layout(
                host.clone(),
                Layout::Atari5200.defaults(),
                Layout::Atari5200,
            )
            .with_a5200(profiles, sticks);
            Self {
                host,
                input,
                field: 0,
            }
        }

        fn press(&self, control: Control, pressed: bool) {
            self.host
                .changes
                .lock()
                .unwrap()
                .push(ControlChange { control, pressed });
        }

        fn run(&mut self) -> Vec<HostEventKind> {
            self.field += 1;
            let mut events = Vec::new();
            self.input
                .latch(self.field, Time::md(self.field), [None; 2], |event| {
                    events.push(event.kind);
                    Ok(())
                })
                .unwrap();
            events
        }

        fn pad(&mut self, jack: u8) -> ControllerInput {
            self.run()
                .into_iter()
                .find_map(|kind| match kind {
                    HostEventKind::Atari5200(pad) if pad.port == jack => Some(pad),
                    _ => None,
                })
                .expect("a report for the jack")
        }
    }

    fn one(profile: Profile) -> [Profile; 4] {
        let mut profiles = [Profile::Disconnected; 4];
        profiles[0] = profile;
        profiles
    }

    fn with_method(method: A5200Method) -> [A5200Stick; 4] {
        [A5200Stick {
            method,
            ..A5200Stick::default()
        }; 4]
    }

    #[test]
    fn a_stick_reaches_the_ends_and_rests_in_the_centre() {
        let mut rig = Rig::new(one(Profile::Cx52), [A5200Stick::default(); 4]);
        rig.host.sticks.lock().unwrap()[0] = [2_000, -2_000, 0, 0];
        assert_eq!(rig.pad(0).axes, [128, 128]);
        rig.host.sticks.lock().unwrap()[0] = [i16::MAX, 0, 0, 0];
        assert_eq!(rig.pad(0).axes, [255, 128]);
        rig.host.sticks.lock().unwrap()[0] = [0, i16::MIN, 0, 0];
        assert_eq!(rig.pad(0).axes, [128, 0]);
    }

    #[test]
    fn held_directions_take_over_from_the_stick() {
        let mut rig = Rig::new(one(Profile::Cx52), [A5200Stick::default(); 4]);
        rig.host.sticks.lock().unwrap()[0] = [i16::MAX, 0, 0, 0];
        rig.press(Control::Gamepad(0, Button::Left), true);
        assert_eq!(rig.pad(0).axes, [0, 128]);
        rig.press(Control::Gamepad(0, Button::Left), false);
        assert_eq!(rig.pad(0).axes, [255, 128]);
    }

    #[test]
    fn a_masterplay_jack_only_sends_the_ends_and_the_centre() {
        let mut rig = Rig::new(one(Profile::Masterplay), [A5200Stick::default(); 4]);
        rig.host.sticks.lock().unwrap()[0] = [12_000, -30_000, 0, 0];
        assert_eq!(rig.pad(0).axes, [128, 0]);
    }

    #[test]
    fn the_mouse_position_stays_where_it_is_left() {
        let mut rig = Rig::new(one(Profile::Cx52), with_method(A5200Method::Mouse));
        rig.host.mouse.lock().unwrap().delta = [10, -10];
        assert_eq!(rig.pad(0).axes, [148, 108]);
        assert_eq!(rig.pad(0).axes, [148, 108]);
    }

    #[test]
    fn a_trackball_releases_its_motion_once() {
        let mut rig = Rig::new(one(Profile::Trackball), [A5200Stick::default(); 4]);
        let motion = |events: Vec<HostEventKind>| {
            events.into_iter().find_map(|kind| match kind {
                HostEventKind::Trackball { input, .. } => Some(input.delta),
                _ => None,
            })
        };
        assert_eq!(motion(rig.run()), None);
        rig.host.mouse.lock().unwrap().delta = [100, -3];
        assert_eq!(motion(rig.run()), Some([75, -12]));
        assert_eq!(motion(rig.run()), Some([0, 0]));
        assert_eq!(motion(rig.run()), None);
    }

    #[test]
    fn a_keypad_tap_lasts_a_few_fields() {
        let mut rig = Rig::new(one(Profile::Cx52), [A5200Stick::default(); 4]);
        rig.input.set_a5200_keys(0, Key::Five.mask());
        rig.input.set_a5200_keys(0, 0);
        for _ in 0..TAP_FIELDS {
            assert_eq!(rig.pad(0).keys, Key::Five.mask());
        }
        assert_eq!(rig.pad(0).keys, 0);
    }

    #[test]
    fn jack_three_uses_the_third_controller() {
        let mut profiles = [Profile::Disconnected; 4];
        profiles[2] = Profile::Cx52;
        let mut rig = Rig::new(profiles, [A5200Stick::default(); 4]);
        rig.press(Control::Gamepad(2, Button::B), true);
        rig.press(Control::Gamepad(2, Button::Start), true);
        let pad = rig.pad(2);
        assert!(pad.lower_fire);
        assert_eq!(pad.keys, Key::Start.mask());
    }

    #[test]
    #[allow(clippy::float_cmp)] // The ends and the centre are exact values.
    fn calibration_round_trips_and_rejects_a_short_travel() {
        let calibration = StickCalibration {
            centre: [100, -200],
            min: [-30_000, -31_000],
            max: [29_000, 32_000],
        };
        assert_eq!(
            StickCalibration::from_setting(&calibration.to_setting()),
            Some(calibration)
        );
        assert_eq!(
            StickCalibration::from_setting("0,0,-100,-100,100,100"),
            None
        );
        assert_eq!(StickCalibration::from_setting("junk"), None);
        assert_eq!(calibration.shape([29_000, -200], 0), [1.0, 0.0]);
    }
}
