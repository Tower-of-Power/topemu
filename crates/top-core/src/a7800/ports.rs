// SPDX-License-Identifier: MPL-2.0
//! The two jacks and the console switches. See the pin map in `io.rs`.
//!
//! `ProLine` pads are resolved here. The 2600 joystick and paddles are the
//! Atari 2600's [`Jack`], run on its own colour-clock time, and the light gun
//! is [`Gun`]. A configured device that has no model yet (issue #725: Trak-Ball,
//! driving, keypad, mice, SNES2Atari, `SaveKey`/`AtariVox`, Mega7800) leaves the
//! jack empty. To add one, give it a [`Device`] and, for a 2600 device, map it
//! in [`Device::jack`].

use top_bus::av::VideoStandard;
use top_cart::a7800::Controller;
use top_maria::{Beam, ColourCode};
use top_state::Pod;
use top_time::{A7800Timebase, Time};

use super::{A7800, System, gun::Gun};
use crate::{
    SubmitError,
    a2600::{self, A2600InputChange, COLOUR_TICKS, Jack, mates},
};

/// A timestamped board input. Ports are 0 (left) and 1 (right).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    /// Libretro joypad bits for a `ProLine` pad, with B as the left button and
    /// A as the right, or for a 2600 joystick, where either one is fire.
    Pad { port: u8, buttons: u16 },
    /// Both paddles of one jack. The resistance step spans 0 Ω to 1 MΩ.
    Paddles {
        port: u8,
        resistance: [u16; 2],
        fire: [bool; 2],
    },
    /// XG-1 aim and trigger. `x` is a column of the 160-wide picture and `y`
    /// an absolute native beam line, with any host calibration applied.
    Gun {
        port: u8,
        x: u16,
        y: u16,
        offscreen: bool,
        trigger: bool,
    },
    Switches {
        reset: bool,
        select: bool,
        left_difficulty_a: bool,
        right_difficulty_a: bool,
    },
    /// The console's Pause button, a momentary switch the game reads. It does
    /// not pause the emulator.
    Pause { pressed: bool },
}

const PAD_MASK: u16 = 0x01f1;
/// The two fire bits of [`PAD_MASK`].
const PAD_BUTTONS: u16 = 0x0101;
pub(super) const HOST_SLOTS: usize = 32;

// Queued event kinds. Per-port kinds add the port.
const PAD: u8 = 0;
const SWITCHES: u8 = 2;
const PAUSE: u8 = 3;
const PADDLES: u8 = 4;
const GUN: u8 = 6;
/// Paddle and gun samples pack two 16-bit values and two flags.
const PACKED: u64 = 1 << 34;

/// What one jack holds, fixed by the resolved cartridge configuration.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub(super) enum Device {
    #[default]
    Empty = 0,
    ProLine = 1,
    Joystick = 2,
    Paddles = 3,
    LightGun = 4,
}

impl Device {
    pub(super) const fn new(controller: Controller) -> Self {
        match controller {
            Controller::ProLine => Self::ProLine,
            Controller::Joystick => Self::Joystick,
            Controller::Paddles => Self::Paddles,
            Controller::LightGun => Self::LightGun,
            Controller::None
            | Controller::Trackball
            | Controller::Driving
            | Controller::Keypad
            | Controller::StMouse
            | Controller::AmigaMouse
            | Controller::AtariVox
            | Controller::Snes2Atari
            | Controller::Mega7800 => Self::Empty,
        }
    }

    /// The shared 2600 device behind this jack. The others leave it open.
    const fn jack(self) -> a2600::Controller {
        match self {
            Self::Joystick => a2600::Controller::Joystick,
            Self::Paddles => a2600::Controller::Paddles,
            Self::Empty | Self::ProLine | Self::LightGun => a2600::Controller::Disconnected,
        }
    }
}

/// The 2600 jack's time for a board edge: the same colour clock and the same
/// fraction of it.
pub(super) const fn jack_time(at: u64) -> u64 {
    let colour = A7800Timebase::TIA_COLOUR;
    (at / colour)
        .saturating_mul(COLOUR_TICKS)
        .saturating_add(at % colour * COLOUR_TICKS / colour)
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct InputEdge {
    #[id(1)]
    pub(super) at: u64,
    #[id(2)]
    target: u8,
    #[id(3)]
    value: u64,
}

impl InputEdge {
    pub(super) fn valid(self, devices: [Device; 2]) -> bool {
        let device = devices[usize::from(self.target & 1)];
        self.at < u64::MAX
            && match self.target {
                SWITCHES => self.value & !0xc3 == 0,
                PAUSE => self.value <= 1,
                target => match target & !1 {
                    PAD => {
                        matches!(device, Device::ProLine | Device::Joystick)
                            && self.value & !u64::from(PAD_MASK) == 0
                    }
                    PADDLES => device == Device::Paddles && self.value < PACKED,
                    GUN => device == Device::LightGun && self.value < PACKED,
                    _ => false,
                },
            }
    }
}

fn pack(low: u16, high: u16, first: bool, second: bool) -> u64 {
    u64::from(low) | (u64::from(high) << 16) | (u64::from(first) << 32) | (u64::from(second) << 33)
}

fn unpack(value: u64) -> ([u16; 2], [bool; 2]) {
    let [a0, a1, b0, b1, flags, ..] = value.to_le_bytes();
    (
        [u16::from_le_bytes([a0, a1]), u16::from_le_bytes([b0, b1])],
        [flags & 1 != 0, flags & 2 != 0],
    )
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Ports {
    #[id(1)]
    pads: [u16; 2],
    #[id(2)]
    pub(super) switches: u8,
    #[id(3)]
    devices: [Device; 2],
    #[id(4)]
    jacks: [Jack; 2],
    #[id(5)]
    guns: [Gun; 2],
}

impl Ports {
    /// The jacks still need [`Ports::publish`] at time zero.
    pub(super) fn cold(controllers: [Controller; 2], left_a: bool, right_a: bool) -> Self {
        let devices = controllers.map(Device::new);
        Self {
            pads: [0; 2],
            switches: 0x3f | (u8::from(left_a) << 6) | (u8::from(right_a) << 7),
            devices,
            jacks: devices.map(|device| Jack::cold(device.jack())),
            guns: [Gun::default(); 2],
        }
    }

    pub(super) fn apply(&mut self, edge: InputEdge) {
        let [low, high, ..] = edge.value.to_le_bytes();
        let port = usize::from(edge.target & 1);
        match edge.target {
            SWITCHES => self.switches = (self.switches & !0xc3) | low,
            PAUSE => self.switches = (self.switches & !8) | (low << 3),
            target => match target & !1 {
                PAD => {
                    let buttons = u16::from_le_bytes([low, high]);
                    if self.devices[port] == Device::Joystick {
                        self.sample(
                            port,
                            a2600::Input::Joypad {
                                port: edge.target & 1,
                                directions: (low >> 4) & 15,
                                fire: buttons & PAD_BUTTONS != 0,
                                extra: [false; 2],
                            },
                        );
                    } else {
                        self.pads[port] = buttons;
                    }
                }
                PADDLES => {
                    let (resistance, fire) = unpack(edge.value);
                    self.sample(
                        port,
                        a2600::Input::Paddles {
                            port: edge.target & 1,
                            resistance,
                            fire,
                        },
                    );
                }
                _ => {
                    let ([x, y], [offscreen, trigger]) = unpack(edge.value);
                    self.guns[port].input(x, y, offscreen, trigger);
                }
            },
        }
    }

    fn sample(&mut self, port: usize, input: a2600::Input) {
        // Neither joystick nor paddles look at the port-A outputs.
        self.jacks[port].sample(A2600InputChange::from_input(input), 15);
    }

    /// Re-anchor the paddle capacitors after an input or a VBLANK dump change.
    pub(super) fn publish(&mut self, dumped: bool, at: u64, standard: VideoStandard) {
        let mates = mates(&self.jacks);
        for (jack, mate) in self.jacks.iter_mut().zip(mates) {
            jack.publish(15, dumped, jack_time(at), standard, mate);
        }
    }

    /// Whether the saved jacks fit the configured devices, with no capacitor
    /// ahead of `bound` in jack time.
    pub(super) fn valid(self, devices: [Device; 2], dumped: bool, bound: u64) -> bool {
        let mates = mates(&self.jacks);
        self.devices == devices
            && self.switches & 0x34 == 0x34
            && (0..2).all(|port| {
                let device = devices[port];
                self.pads[port] & !PAD_MASK == 0
                    && (device == Device::ProLine || self.pads[port] == 0)
                    && self.jacks[port].device == device.jack()
                    && self.jacks[port].valid(15, dumped, bound, mates[port])
                    && self.guns[port].valid()
                    && (device == Device::LightGun || self.guns[port] == Gun::default())
            })
    }

    pub(super) fn has_gun(self) -> bool {
        self.devices.contains(&Device::LightGun)
    }

    /// Move the light sensors to the current dot edge. True when a pin-6 level
    /// changes and has to reach the TIA.
    pub(super) fn settle_guns(&mut self) -> bool {
        let mut changed = false;
        for (gun, device) in self.guns.iter_mut().zip(self.devices) {
            if device == Device::LightGun {
                changed |= gun.settle();
            }
        }
        changed
    }

    pub(super) fn see(&mut self, beam: Beam, code: ColourCode, shown: bool) {
        for (gun, device) in self.guns.iter_mut().zip(self.devices) {
            if device == Device::LightGun {
                gun.see(beam, code, shown);
            }
        }
    }

    pub(super) fn swcha(self) -> u8 {
        let mates = mates(&self.jacks);
        let [left, right] = [0, 1].map(|port| match self.devices[port] {
            Device::Empty => 15,
            Device::ProLine => !(self.pads[port].to_le_bytes()[0] >> 4) & 15,
            Device::Joystick | Device::Paddles => self.jacks[port].pins(mates[port]),
            Device::LightGun => self.guns[port].pins(),
        });
        (left << 4) | right
    }

    /// The level of INPT0 to INPT3 while the ports are not dumped.
    pub(super) fn analog(self, index: u8, at: u64, standard: VideoStandard) -> bool {
        let port = usize::from(index / 2);
        match self.devices[port] {
            // Pin 5 (even) is the right button and pin 9 the left.
            Device::ProLine => self.pads[port] & if index & 1 == 0 { 0x100 } else { 1 } != 0,
            Device::Joystick | Device::Paddles => {
                self.jacks[port].analog(usize::from(index & 1), jack_time(at), standard)
            }
            Device::Empty | Device::LightGun => false,
        }
    }

    pub(super) fn trigger_pins(self, riot: top_riot::Registers, tia_selected: bool) -> u8 {
        let port = riot.view();
        let driven_low = port.direction[1] & !port.latch[1];
        let two_button = if tia_selected { 0 } else { driven_low };
        let mates = mates(&self.jacks);
        let mut pins = 0;
        for (port, mode) in [4, 16].into_iter().enumerate() {
            let high = match self.devices[port] {
                Device::Empty => true,
                Device::ProLine => two_button & mode != 0 || self.pads[port] & PAD_BUTTONS == 0,
                Device::Joystick | Device::Paddles => {
                    self.jacks[port].trigger_high(15, mates[port])
                }
                Device::LightGun => self.guns[port].pin6_high(),
            };
            pins |= u8::from(high) << port;
        }
        pins
    }
}

impl System<A7800> {
    /// Port B of the console switches, active low: Reset bit 0, Select bit 1
    /// and Pause bit 3; the left and right difficulty A positions are bits 6
    /// and 7.
    #[must_use]
    pub const fn a7800_console_switches(&self) -> u8 {
        self.machine.sys.bus.ports.switches
    }

    /// Queue a board input. Equal-edge events retain submission order.
    ///
    /// # Errors
    /// Refuses a foreign or past timestamp, a port that does not exist or
    /// does not hold the matching device, or a full queue.
    pub fn a7800_submit_input(&mut self, at: Time, input: Input) -> Result<(), SubmitError> {
        if !A7800Timebase::is_live(at) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge
            || (at == self.cut() && self.machine.sys.maria.dma_bus() == top_maria::DmaBus::Granted)
        {
            return Err(SubmitError::Past);
        }
        let (target, value) = match input {
            Input::Pad {
                port: port @ 0..=1,
                buttons,
            } => (PAD + port, u64::from(buttons & PAD_MASK)),
            Input::Paddles {
                port: port @ 0..=1,
                resistance: [a, b],
                fire: [fire_a, fire_b],
            } => (PADDLES + port, pack(a, b, fire_a, fire_b)),
            Input::Gun {
                port: port @ 0..=1,
                x,
                y,
                offscreen,
                trigger,
            } => (GUN + port, pack(x, y, offscreen, trigger)),
            Input::Pad { .. } | Input::Paddles { .. } | Input::Gun { .. } => {
                return Err(SubmitError::Invalid);
            }
            Input::Switches {
                reset,
                select,
                left_difficulty_a,
                right_difficulty_a,
            } => (
                SWITCHES,
                u64::from(!reset)
                    | (u64::from(!select) << 1)
                    | (u64::from(left_difficulty_a) << 6)
                    | (u64::from(right_difficulty_a) << 7),
            ),
            Input::Pause { pressed } => (PAUSE, u64::from(!pressed)),
        };
        let edge = InputEdge {
            at: at.edge,
            target,
            value,
        };
        if !edge.valid(self.machine.sys.bus.ports.devices) {
            return Err(SubmitError::Invalid);
        }
        let queue = &mut self.machine.sys.board.inputs;
        if queue[HOST_SLOTS - 1].is_some() {
            return Err(SubmitError::Full);
        }
        let insert = queue.partition_point(|edge| edge.is_some_and(|edge| edge.at <= at.edge));
        queue[insert..].rotate_right(1);
        queue[insert] = Some(edge);
        Ok(())
    }
}
