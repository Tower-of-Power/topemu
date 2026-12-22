// SPDX-License-Identifier: MPL-2.0
//! The two jacks and the console switches. See the pin map in `io.rs`.
//!
//! The Atari 2600 jack models provide the compatible controllers. The
//! SNES2Atari adapter clocks its serial register from RIOT port A (§6).

use top_a2600::{
    COLOUR_TICKS,
    io::{self as a2600, A2600InputChange, Jack, mates},
};
use top_bus::av::VideoStandard;
use top_cart::a7800::Controller;
use top_maria::{Beam, ColourCode};
use top_state::Pod;
use top_time::{A7800Timebase, Time};

use super::{A7800, PowerOnError, System, gun::Gun};
use crate::SubmitError;

/// A timestamped board input. Ports are 0 (left) and 1 (right).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    /// Libretro joypad bits. B and A are the left and right `ProLine`
    /// buttons and either one fires the 2600 joystick. SNES2Atari uses all
    /// twelve SNES buttons in wire order.
    Pad { port: u8, buttons: u16 },
    /// Both paddles of one jack. The resistance step spans 0 Ω to 1 MΩ.
    Paddles {
        port: u8,
        resistance: [u16; 2],
        fire: [bool; 2],
    },
    /// Signed Gray-code wheel steps and the current fire level.
    Driving { port: u8, steps: i16, fire: bool },
    /// Four keypad rows, with one bit per column.
    Keypad { port: u8, rows: [u8; 4] },
    /// Trak-Ball counts, positive right and down.
    Trackball {
        port: u8,
        dx: i16,
        dy: i16,
        fire: bool,
    },
    /// ST or Amiga mouse counts, positive right and down.
    Mouse {
        port: u8,
        dx: i16,
        dy: i16,
        fire: bool,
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
    /// Unplug a jack and plug `controller` in (`io.rs` §9).
    Attach { port: u8, controller: Controller },
}

const SNES_MASK: u16 = 0x0fff;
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
const DRIVING: u8 = 8;
const KEYPAD: u8 = 10;
const TRACKBALL: u8 = 12;
const MOUSE: u8 = 14;
const ATTACH: u8 = 16;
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
    Trackball = 5,
    Driving = 6,
    Keypad = 7,
    StMouse = 8,
    AmigaMouse = 9,
    Snes2Atari = 10,
    Eeprom = 11,
}

impl Device {
    pub(super) const fn new(controller: Controller) -> Self {
        match controller {
            Controller::ProLine => Self::ProLine,
            Controller::Joystick => Self::Joystick,
            Controller::Paddles => Self::Paddles,
            Controller::LightGun => Self::LightGun,
            Controller::Trackball => Self::Trackball,
            Controller::Driving => Self::Driving,
            Controller::Keypad => Self::Keypad,
            Controller::StMouse => Self::StMouse,
            Controller::AmigaMouse => Self::AmigaMouse,
            Controller::Snes2Atari => Self::Snes2Atari,
            Controller::AtariVox => Self::Eeprom,
            Controller::None | Controller::Mega7800 => Self::Empty,
        }
    }

    const fn controller(self) -> Controller {
        match self {
            Self::Empty => Controller::None,
            Self::ProLine => Controller::ProLine,
            Self::Joystick => Controller::Joystick,
            Self::Paddles => Controller::Paddles,
            Self::LightGun => Controller::LightGun,
            Self::Trackball => Controller::Trackball,
            Self::Driving => Controller::Driving,
            Self::Keypad => Controller::Keypad,
            Self::StMouse => Controller::StMouse,
            Self::AmigaMouse => Controller::AmigaMouse,
            Self::Snes2Atari => Controller::Snes2Atari,
            Self::Eeprom => Controller::AtariVox,
        }
    }

    fn from_value(value: u64) -> Option<Self> {
        [
            Self::Empty,
            Self::ProLine,
            Self::Joystick,
            Self::Paddles,
            Self::LightGun,
            Self::Trackball,
            Self::Driving,
            Self::Keypad,
            Self::StMouse,
            Self::AmigaMouse,
            Self::Snes2Atari,
            Self::Eeprom,
        ]
        .into_iter()
        .find(|&device| device as u64 == value)
    }

    /// Whether `port` can hold this device. The save device needs the right
    /// jack and the memory fitted at power-on.
    fn pluggable(self, port: usize, eeprom_slot: bool) -> bool {
        self != Self::Eeprom || (port == 1 && eeprom_slot)
    }

    /// The shared 2600 device behind this jack. The others leave it open.
    const fn jack(self) -> a2600::Controller {
        match self {
            Self::Joystick => a2600::Controller::Joystick,
            Self::Paddles => a2600::Controller::Paddles,
            Self::Trackball => a2600::Controller::Trackball,
            Self::Driving => a2600::Controller::Driving,
            Self::Keypad => a2600::Controller::Keypad,
            Self::StMouse => a2600::Controller::AtariMouse,
            Self::AmigaMouse => a2600::Controller::AmigaMouse,
            Self::Empty | Self::ProLine | Self::LightGun | Self::Snes2Atari | Self::Eeprom => {
                a2600::Controller::Disconnected
            }
        }
    }
}

pub(super) fn validate_controllers([left, right]: [Controller; 2]) -> Result<(), PowerOnError> {
    for (port, controller) in [(0, left), (1, right)] {
        if controller == Controller::Mega7800 || (port == 0 && controller == Controller::AtariVox) {
            return Err(PowerOnError::UnsupportedController { port, controller });
        }
    }
    Ok(())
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
    pub(super) fn attaches_gun(self) -> bool {
        self.attaches()
            .is_some_and(|(_, device)| device == Device::LightGun)
    }

    /// The port this edge samples or attaches; the console switches have none.
    fn port(self) -> Option<usize> {
        match self.target {
            SWITCHES | PAUSE => None,
            target => Some(usize::from(target & 1)),
        }
    }

    /// The device this edge plugs in.
    fn attaches(self) -> Option<(usize, Device)> {
        if self.target & !1 != ATTACH {
            return None;
        }
        Some((
            usize::from(self.target & 1),
            Device::from_value(self.value)?,
        ))
    }

    /// Whether the edge fits `devices`, the jacks as they are when it lands.
    pub(super) fn valid(self, devices: [Device; 2], eeprom_slot: bool) -> bool {
        let port = usize::from(self.target & 1);
        let device = devices[port];
        self.at < u64::MAX
            && match self.target {
                SWITCHES => self.value & !0xc3 == 0,
                PAUSE => self.value <= 1,
                target => match target & !1 {
                    PAD => match device {
                        Device::ProLine | Device::Joystick => {
                            self.value & !u64::from(PAD_MASK) == 0
                        }
                        Device::Snes2Atari => self.value <= u64::from(SNES_MASK),
                        _ => false,
                    },
                    PADDLES => device == Device::Paddles && self.value < PACKED,
                    GUN => device == Device::LightGun && self.value < PACKED,
                    DRIVING => device == Device::Driving && self.value < 1 << 17,
                    KEYPAD => device == Device::Keypad && self.value & !0x0707_0707 == 0,
                    TRACKBALL => device == Device::Trackball && self.value < 1 << 33,
                    MOUSE => {
                        matches!(device, Device::StMouse | Device::AmigaMouse)
                            && self.value < 1 << 33
                    }
                    ATTACH => Device::from_value(self.value)
                        .is_some_and(|device| device.pluggable(port, eeprom_slot)),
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

/// The SNES wire order is the low twelve libretro button bits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
struct SnesShift {
    #[id(1)]
    latched: u16,
    #[id(2)]
    position: u8,
}

impl SnesShift {
    fn clock(&mut self, before: u8, after: u8, buttons: u16) {
        const CLOCK: u8 = 1;
        const LATCH: u8 = 2;
        if (before | after) & LATCH != 0 {
            self.latched = buttons;
            self.position = 0;
        } else if before & CLOCK == 0 && after & CLOCK != 0 {
            self.position = (self.position + 1).min(16);
        }
    }

    fn data_high(self) -> bool {
        self.position < 16 && u32::from(self.latched) & (1 << self.position) == 0
    }

    fn valid(self, rows: u8, buttons: u16) -> bool {
        self.latched <= SNES_MASK
            && self.position <= 16
            && (rows & 2 == 0 || (self.position == 0 && self.latched == buttons))
    }
}

/// RIOT presents pin 1 in bit 0 of each jack's nibble.
fn jack_rows(outputs: u8, port: usize) -> u8 {
    if port == 0 {
        outputs >> 4
    } else {
        outputs & 15
    }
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
    #[id(6)]
    snes: [SnesShift; 2],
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
            snes: [SnesShift::default(); 2],
        }
    }

    pub(super) fn apply(&mut self, edge: InputEdge, outputs: u8) {
        let [low, high, ..] = edge.value.to_le_bytes();
        let port = usize::from(edge.target & 1);
        match edge.target {
            SWITCHES => self.switches = (self.switches & !0xc3) | low,
            PAUSE => self.switches = (self.switches & !8) | (low << 3),
            target => match target & !1 {
                ATTACH => {
                    let (_, device) = edge.attaches().expect("validated input edge");
                    self.plug(port, device);
                }
                PAD => {
                    let buttons = u16::from_le_bytes([low, high]);
                    if self.devices[port] == Device::Joystick {
                        self.sample(
                            port,
                            outputs,
                            a2600::Input::Joypad {
                                port: edge.target & 1,
                                directions: (low >> 4) & 15,
                                fire: buttons & PAD_BUTTONS != 0,
                                extra: [false; 2],
                            },
                        );
                    } else {
                        self.pads[port] = buttons;
                        if self.devices[port] == Device::Snes2Atari {
                            let rows = jack_rows(outputs, port);
                            self.snes[port].clock(rows, rows, buttons);
                        }
                    }
                }
                PADDLES => {
                    let (resistance, fire) = unpack(edge.value);
                    self.sample(
                        port,
                        outputs,
                        a2600::Input::Paddles {
                            port: edge.target & 1,
                            resistance,
                            fire,
                        },
                    );
                }
                DRIVING => self.sample(
                    port,
                    outputs,
                    a2600::Input::Driving {
                        port: edge.target & 1,
                        steps: i16::from_le_bytes([low, high]),
                        fire: edge.value & (1 << 16) != 0,
                    },
                ),
                KEYPAD => {
                    let [a, b, c, d, ..] = edge.value.to_le_bytes();
                    self.sample(
                        port,
                        outputs,
                        a2600::Input::Keypad {
                            port: edge.target & 1,
                            rows: [a, b, c, d],
                        },
                    );
                }
                TRACKBALL | MOUSE => {
                    let [xl, xh, yl, yh, fire, ..] = edge.value.to_le_bytes();
                    self.sample(
                        port,
                        outputs,
                        a2600::Input::Pointer {
                            port: edge.target & 1,
                            dx: i16::from_le_bytes([xl, xh]),
                            dy: i16::from_le_bytes([yl, yh]),
                            fire: fire != 0,
                        },
                    );
                }
                GUN => {
                    let ([x, y], [offscreen, trigger]) = unpack(edge.value);
                    self.guns[port].input(x, y, offscreen, trigger);
                }
                _ => unreachable!("validated input edge"),
            },
        }
    }

    /// Swap the device in a jack. The new one starts released; the paddle
    /// capacitors keep their charge until the jacks are published again.
    fn plug(&mut self, port: usize, device: Device) {
        if self.devices[port] == device {
            return;
        }
        self.devices[port] = device;
        self.pads[port] = 0;
        self.jacks[port].attach(device.jack());
        self.guns[port] = Gun::default();
        self.snes[port] = SnesShift::default();
    }

    /// Check an ordered queue against these jacks. An attach changes what the
    /// later samples must match.
    pub(super) fn queue_valid(
        self,
        eeprom_slot: bool,
        edges: impl IntoIterator<Item = InputEdge>,
    ) -> bool {
        let mut devices = self.devices;
        edges.into_iter().all(|edge| {
            let valid = edge.valid(devices, eeprom_slot);
            if let Some((port, device)) = edge.attaches() {
                devices[port] = device;
            }
            valid
        })
    }

    /// Whether the right jack holds the save device now.
    pub(super) fn holds_eeprom(self) -> bool {
        self.devices[1] == Device::Eeprom
    }

    fn sample(&mut self, port: usize, outputs: u8, input: a2600::Input) {
        self.jacks[port].sample(
            A2600InputChange::from_input(input),
            jack_rows(outputs, port),
        );
    }

    pub(super) fn port_a_changed(&mut self, before: u8, after: u8) {
        for port in 0..2 {
            if self.devices[port] == Device::Snes2Atari {
                self.snes[port].clock(
                    jack_rows(before, port),
                    jack_rows(after, port),
                    self.pads[port],
                );
            }
        }
    }

    /// Re-anchor the capacitors after an input, row-drive or VBLANK change.
    pub(super) fn publish(&mut self, outputs: u8, dumped: bool, at: u64, standard: VideoStandard) {
        let mates = mates(&self.jacks);
        for (port, (jack, mate)) in self.jacks.iter_mut().zip(mates).enumerate() {
            jack.publish(
                jack_rows(outputs, port),
                dumped,
                jack_time(at),
                standard,
                mate,
            );
        }
    }

    /// Whether the saved jacks are ones this machine can hold, with no
    /// capacitor ahead of `bound` in jack time.
    pub(super) fn valid(self, eeprom_slot: bool, outputs: u8, dumped: bool, bound: u64) -> bool {
        let mates = mates(&self.jacks);
        let devices = self.devices;
        (0..2).all(|port| devices[port].pluggable(port, eeprom_slot))
            && self.switches & 0x34 == 0x34
            && (0..2).all(|port| {
                let device = devices[port];
                let rows = jack_rows(outputs, port);
                let pad_valid = match device {
                    Device::ProLine => self.pads[port] & !PAD_MASK == 0,
                    Device::Snes2Atari => self.pads[port] <= SNES_MASK,
                    _ => self.pads[port] == 0,
                };
                pad_valid
                    && self.jacks[port].device == device.jack()
                    && self.jacks[port].valid(rows, dumped, bound, mates[port])
                    && self.guns[port].valid()
                    && (device == Device::LightGun || self.guns[port] == Gun::default())
                    && if device == Device::Snes2Atari {
                        self.snes[port].valid(rows, self.pads[port])
                    } else {
                        self.snes[port] == SnesShift::default()
                    }
            })
    }

    pub(super) fn has_gun(&self) -> bool {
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

    pub(super) fn see_tia(
        &mut self,
        x: u16,
        line: u16,
        code: top_bus::av::PixelCode,
        selected: bool,
    ) {
        for (device, gun) in self.devices.into_iter().zip(&mut self.guns) {
            if device == Device::LightGun {
                gun.see_tia(x, line, code, selected);
            }
        }
    }

    pub(super) fn repeat_gun_sample(&mut self) {
        for (device, gun) in self.devices.into_iter().zip(&mut self.guns) {
            if device == Device::LightGun {
                gun.repeat();
            }
        }
    }

    pub(super) fn swcha(&self) -> u8 {
        let mates = mates(&self.jacks);
        let [left, right] = [0, 1].map(|port| match self.devices[port] {
            Device::ProLine => !(self.pads[port].to_le_bytes()[0] >> 4) & 15,
            Device::LightGun => self.guns[port].pins(),
            _ => self.jacks[port].pins(mates[port]),
        });
        (left << 4) | right
    }

    /// The level of INPT0 to INPT3 while the ports are not dumped.
    pub(super) fn analog(&self, index: u8, at: u64, standard: VideoStandard) -> bool {
        let port = usize::from(index / 2);
        match self.devices[port] {
            // Pin 5 (even) is the right button and pin 9 the left.
            Device::ProLine => self.pads[port] & if index & 1 == 0 { 0x100 } else { 1 } != 0,
            _ => self.jacks[port].analog(usize::from(index & 1), jack_time(at), standard),
        }
    }

    pub(super) fn trigger_pins(&self, riot: top_riot::Registers, tia_selected: bool) -> u8 {
        let outputs = riot.port_a_outputs();
        let port = riot.view();
        let driven_low = port.direction[1] & !port.latch[1];
        let two_button = if tia_selected { 0 } else { driven_low };
        let mates = mates(&self.jacks);
        let mut pins = 0;
        for (port, mode) in [4, 16].into_iter().enumerate() {
            let high = match self.devices[port] {
                Device::ProLine => two_button & mode != 0 || self.pads[port] & PAD_BUTTONS == 0,
                Device::LightGun => self.guns[port].pin6_high(),
                Device::Snes2Atari => driven_low & mode != 0 || self.snes[port].data_high(),
                _ => self.jacks[port].trigger_high(jack_rows(outputs, port), mates[port]),
            };
            pins |= u8::from(high) << port;
        }
        pins
    }
}

fn pointer_value(dx: i16, dy: i16, fire: bool) -> u64 {
    pack(
        u16::from_le_bytes(dx.to_le_bytes()),
        u16::from_le_bytes(dy.to_le_bytes()),
        fire,
        false,
    )
}

impl System<A7800> {
    /// Port B of the console switches, active low: Reset bit 0, Select bit 1
    /// and Pause bit 3; the left and right difficulty A positions are bits 6
    /// and 7.
    #[must_use]
    pub const fn a7800_console_switches(&self) -> u8 {
        self.machine.sys.bus.ports.switches
    }

    /// The controllers in the two jacks once every queued attach has landed.
    /// The configuration holds the ones fitted at power-on.
    #[must_use]
    pub fn a7800_controllers(&self) -> [Controller; 2] {
        self.a7800_devices_at(u64::MAX).map(Device::controller)
    }

    fn a7800_devices_at(&self, at: u64) -> [Device; 2] {
        let mut devices = self.machine.sys.bus.ports.devices;
        for edge in self.machine.sys.board.inputs.iter().flatten() {
            if edge.at <= at
                && let Some((port, device)) = edge.attaches()
            {
                devices[port] = device;
            }
        }
        devices
    }

    /// Queue a board input. Equal-edge events retain submission order.
    ///
    /// # Errors
    /// Refuses a foreign or past timestamp, a port that does not exist or
    /// does not hold the matching device, or a full queue.
    #[allow(clippy::too_many_lines)] // One arm per input event.
    pub fn a7800_submit_input(&mut self, at: Time, input: Input) -> Result<(), SubmitError> {
        if !A7800Timebase::is_live(at) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge
            || (at == self.cut() && self.machine.sys.maria.dma_bus() == top_maria::DmaBus::Granted)
        {
            return Err(SubmitError::Past);
        }
        let devices = self.a7800_devices_at(at.edge);
        let eeprom_slot = self.machine.sys.bus.eeprom.is_some();
        let (target, value) = match input {
            Input::Pad {
                port: port @ 0..=1,
                buttons,
            } => {
                let mask = if devices[usize::from(port)] == Device::Snes2Atari {
                    SNES_MASK
                } else {
                    PAD_MASK
                };
                (PAD + port, u64::from(buttons & mask))
            }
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
            Input::Driving {
                port: port @ 0..=1,
                steps,
                fire,
            } => (
                DRIVING + port,
                u64::from(u16::from_le_bytes(steps.to_le_bytes())) | (u64::from(fire) << 16),
            ),
            Input::Keypad {
                port: port @ 0..=1,
                rows,
            } => (KEYPAD + port, u64::from(u32::from_le_bytes(rows))),
            Input::Trackball {
                port: port @ 0..=1,
                dx,
                dy,
                fire,
            } => (TRACKBALL + port, pointer_value(dx, dy, fire)),
            Input::Mouse {
                port: port @ 0..=1,
                dx,
                dy,
                fire,
            } => (MOUSE + port, pointer_value(dx, dy, fire)),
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
            Input::Attach {
                port: port @ 0..=1,
                controller,
            } if controller != Controller::Mega7800 => {
                (ATTACH + port, Device::new(controller) as u64)
            }
            _ => return Err(SubmitError::Invalid),
        };
        let edge = InputEdge {
            at: at.edge,
            target,
            value,
        };
        if !edge.valid(devices, eeprom_slot) {
            return Err(SubmitError::Invalid);
        }
        let queue = &mut self.machine.sys.board.inputs;
        if let Some((port, _)) = edge.attaches() {
            // Past this swap and up to the jack's next one, what is queued
            // for the jack belonged to the unplugged device.
            let mut swapped_again = false;
            let mut kept = 0;
            for index in 0..HOST_SLOTS {
                let Some(queued) = queue[index] else {
                    continue;
                };
                if queued.at > edge.at && queued.port() == Some(port) {
                    swapped_again |= queued.attaches().is_some();
                    if !swapped_again {
                        continue;
                    }
                }
                queue[kept] = Some(queued);
                kept += 1;
            }
            queue[kept..].fill(None);
        }
        if queue[HOST_SLOTS - 1].is_some() {
            return Err(SubmitError::Full);
        }
        let insert = queue.partition_point(|edge| edge.is_some_and(|edge| edge.at <= at.edge));
        queue[insert..].rotate_right(1);
        queue[insert] = Some(edge);
        Ok(())
    }
}
