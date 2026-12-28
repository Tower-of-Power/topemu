// SPDX-License-Identifier: MPL-2.0
//! # SLAVE, the player's control microcontroller interface
//!
//! ## Overview
//!
//! The SLAVE is an MC68HC05C8 with a factory-programmed internal ROM (7744
//! bytes of program, 176 bytes of RAM). It handles the pointing devices,
//! keys, the front display, the audio attenuator and system control, and
//! talks to the main processor through four byte-wide channels. Its program
//! interface has no public document. The channels and some messages come
//! from a write-up \[1] made from service manuals and by studying the
//! players' drivers; the rest comes from one reference model \[2] that
//! answers messages without running the microcontroller's program.
//! Confidence of every statement without its own mark: **single source,
//! low**.
//!
//! [`Slave`] answers messages in the same way: it does not run the
//! microcontroller's program.
//!
//! ## Register map
//!
//! Offsets from the SLAVE base (`0x310000` on Mono-I and Mono-II boards,
//! `0x200000` on the older boards). Byte access on the low half of the data
//! bus, so the registers are at odd addresses. Write-up \[1].
//!
//! | Offset | Channel | Carries |
//! |---|---|---|
//! | 1 | A | pointing device: reports, position |
//! | 3 | B | not described |
//! | 5 | C | audio, front display, processor reset, key events, answers to D |
//! | 7 | D | status requests |
//!
//! Messages to the SLAVE; the first byte decides the length.
//!
//! | Channel | First byte | Bytes | Meaning | Source |
//! |---|---|---|---|---|
//! | A | `0x83` | 1 | enable pointer reports | \[1] |
//! | A | `0x84` | 1 | disable pointer reports | \[1] |
//! | A | `0xC0–0xFF` | 3 | set pointer position | \[1]\[2] |
//! | C | `0x80` | 1 | enable key events | \[1] |
//! | C | `0x82` | 1 | mute audio | \[2] |
//! | C | `0x83` | 1 | unmute audio | \[2] |
//! | C | `0x8A` | 1 | reset the main processor | \[1]\[2] |
//! | C | `0xC0–0xCF` | 5 | attenuation left to left, left to right, right to right, right to left | \[2] |
//! | C | `0xF0` | 17 | 16 bytes for the front display | \[2] |
//! | D | `0x80`, `0x81` | 4 | not known | \[2] |
//! | D | `0xB0` | 4 | request disc status | \[2] |
//! | D | `0xB1` | 4 | request disc base; not answered here | \[2] |
//! | D | `0xF0` | 1 | request SLAVE revision | \[2] |
//! | D | `0xF3` | 1 | request pointer type | \[2] |
//! | D | `0xF4` | 1 | request test plug state | \[2] |
//! | D | `0xF6` | 1 | request video standard | \[2] |
//! | D | `0xF7`, `0xFE` | 1 | developer mode on, off; no effect here | \[2] |
//! | D | `0xFA` | 1 | enable disc interface interrupts; no effect here | \[2] |
//!
//! Messages from the SLAVE:
//!
//! | Channel | Bytes | Meaning | Source |
//! |---|---|---|---|
//! | A | `00–3F`, 3 more | pointer state (quirk 2) | \[1]\[2] |
//! | C | `A0`, 2 more | key event | \[1] |
//! | C | `A2`, 1 more | control key event | \[1] |
//! | C | `F0 20 20` | revision | \[2] |
//! | C | `F3 01` | pointer type | \[2] |
//! | C | `F4 nn` | test plug: 1 fitted, 0 not | \[2] |
//! | C | `F6 nn` | video standard: 1 for 60 Hz, 2 for 50 Hz | \[2] |
//! | D | `B0 00 nn 15` | disc: 0 none, 1 audio only, 2 with a data track | \[2] |
//!
//! ## Behaviour and quirks
//!
//! 1. **Interrupt.** The output becomes active when an answer is ready and
//!    inactive when its first byte is read \[2]. The write-up says it is
//!    active while any byte waits \[1]. The model follows the reference,
//!    channel by channel.
//! 2. **Pointer state.** First byte: bit 5 button 2, bit 4 button 1, bit 3
//!    pointer active, bits 2–0 X bits 9–7. Then X bits 6–0, Y bits 9–7 and
//!    Y bits 6–0, one byte each. X runs 0–767 and Y 0–559.
//! 3. **Pointer position.** First byte: bits 5–0 are Y bits 5–0. Second
//!    byte: bits 6–4 are X bits 9–7, bits 3–0 are Y bits 9–6. Third byte:
//!    X bits 6–0.
//! 4. **Answer delay.** The interrupt comes 100 µs after a request, and
//!    250 ms after a disc status request. The reference chose the numbers.
//!    The bytes can be read before.
//! 5. **Video standard.** This answer raises no interrupt; the system
//!    software polls for it.
//! 6. **Empty channel.** Reads as `FF`.
//! 7. **New answer.** It replaces unread bytes on the same channel.
//! 8. **Attenuation.** The four values count steps of 1 dB. In the reference
//!    \[2], steps 45 and above are silent ([`ATTENUATION_SILENT`]). In the
//!    Green Book Audio Mixing Control Unit ([`crate::audio::Attenuator`]),
//!    bits 6–0 span `0..=127` dB and bit 7 (`0x80`) mutes a path; the Mono-I
//!    attenuator floor and the `0xC0–0xCF` command low nibble are [U-4647].
//! 9. **Key event.** In the second byte bit 6 is Control, bit 5 the meta
//!    shift, bit 4 Caps Lock and bit 3 Shift; the low three bits and the
//!    third byte hold the key code. The exact packing is [U-4660]. No key
//!    event is produced here.
//! 10. **Partial messages.** Each channel collects its own message here.
//!     The reference has one buffer for all four. Inferred from the channels
//!     being independent.
//! 11. **Processor stall.** The SLAVE can delay its bus acknowledge to hold
//!     the processor; the timing is not known ([U-4660]). Not modelled.
//! 12. **Pointing-device packet mapping.** [`Slave::apply_packet`] integrates
//!     3-byte `Relative` and `Maneuvering` motion onto `(0..=767, 0..=559)`
//!     with saturating clamping; [`Slave::apply_absolute`] scales 10-bit
//!     `Absolute` and `AbsoluteScreen` coordinates `(0..=1023)` onto
//!     `(0..=767, 0..=559)` by nearest integer, mirrors `pen_down` onto
//!     [`POINTER_ACTIVE`] (moving the pointer to the reported coordinates even
//!     when lifted), and `RequestPointerType` (`0xF3`) still answers `0x01`
//!     for every class (`choice`, [U-4661]).
//!
//! ## Known unknowns
//!
//! - [U-4647]: Mono-I attenuator step floor and `0xC0–0xCF` low-nibble mute
//!   bits.
//! - [U-4660]: channel B, the messages marked not known, key code packing,
//!   real delays, stall timing, internal ROM versions.
//! - [U-4661]: pointing-device `RTS`/`CTS` timing, 10-bit absolute coordinate
//!   scaling into Channel A, `0xF3` per-class codes, and dual-port arbitration.
//!
//! ## References
//!
//! - \[1] cdifan, *cdichips*, `mc6805slave.md`.
//!   <https://github.com/cdifan/cdichips/blob/HEAD/mc6805slave.md>
//! - \[2] MAME, `src/mame/philips/cdislavehle.cpp:55-415` at commit
//!   `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`. Behaviour read; no code
//!   taken.
//!
//! [U-4647]: ../../../docs/unknowns/U-4647-cdi-attenuator-and-mixer.md
//! [U-4660]: ../../../docs/unknowns/U-4660-cdi-slave-messages.md
//! [U-4661]: ../../../docs/unknowns/U-4661-cdi-pointing-devices.md

use top_state::pod_struct;

use crate::pointing::{Absolute, Packet};

/// Bytes of the internal program ROM and RAM of the microcontroller.
pub const ROM_BYTES: usize = 7744;
pub const RAM_BYTES: usize = 176;

/// Largest pointer coordinates (quirk 2).
pub const POINTER_MAX_X: u16 = 767;
pub const POINTER_MAX_Y: u16 = 559;

/// Bits of the first byte of a pointer state message (quirk 2).
pub const POINTER_BUTTON_2: u8 = 0x20;
pub const POINTER_BUTTON_1: u8 = 0x10;
pub const POINTER_ACTIVE: u8 = 0x08;

/// Modifier bits of the second byte of a key event (quirk 9).
pub const KEY_CONTROL: u8 = 0x40;
pub const KEY_META: u8 = 0x20;
pub const KEY_CAPS_LOCK: u8 = 0x10;
pub const KEY_SHIFT: u8 = 0x08;

/// Periods of [`Slave::advance`] in one second.
pub const PERIODS_PER_SECOND: u32 = 10_000;
/// Answer delays in those periods (quirk 4).
pub const ANSWER_DELAY: u16 = 1;
pub const DISC_STATUS_DELAY: u16 = 2_500;
/// First attenuation step that is silent (quirk 8).
pub const ATTENUATION_SILENT: u8 = 45;

/// Longest message to the SLAVE and longest answer.
const MESSAGE_BYTES: usize = 17;
const ANSWER_BYTES: usize = 4;

/// One of the four channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    A,
    B,
    C,
    D,
}

impl Channel {
    /// The channel at an offset from the SLAVE base. `None` for an even
    /// offset or one above 7; what such an access does is not described.
    #[must_use]
    pub const fn at(offset: u8) -> Option<Self> {
        match offset {
            1 => Some(Self::A),
            3 => Some(Self::B),
            5 => Some(Self::C),
            7 => Some(Self::D),
            _ => None,
        }
    }
}

/// A message from the main processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    EnablePointer,
    DisablePointer,
    SetPointerPosition,
    EnableKeyEvents,
    Mute,
    Unmute,
    ResetProcessor,
    SetAttenuation,
    SetDisplay,
    /// `0x80` and `0x81` on channel D; the effect is not known.
    Undescribed,
    RequestDiscStatus,
    RequestDiscBase,
    RequestRevision,
    RequestPointerType,
    RequestTestPlug,
    RequestVideoStandard,
    DeveloperModeOn,
    DeveloperModeOff,
    EnableDiscInterrupts,
}

impl Command {
    /// Recognises a command from its channel and first byte. `None` for
    /// every message the header does not list.
    #[must_use]
    pub const fn of(channel: Channel, first: u8) -> Option<Self> {
        Some(match (channel, first) {
            (Channel::A, 0x83) => Self::EnablePointer,
            (Channel::A, 0x84) => Self::DisablePointer,
            (Channel::A, 0xc0..=0xff) => Self::SetPointerPosition,
            (Channel::C, 0x80) => Self::EnableKeyEvents,
            (Channel::C, 0x82) => Self::Mute,
            (Channel::C, 0x83) => Self::Unmute,
            (Channel::C, 0x8a) => Self::ResetProcessor,
            (Channel::C, 0xc0..=0xcf) => Self::SetAttenuation,
            (Channel::C, 0xf0) => Self::SetDisplay,
            (Channel::D, 0x80 | 0x81) => Self::Undescribed,
            (Channel::D, 0xb0) => Self::RequestDiscStatus,
            (Channel::D, 0xb1) => Self::RequestDiscBase,
            (Channel::D, 0xf0) => Self::RequestRevision,
            (Channel::D, 0xf3) => Self::RequestPointerType,
            (Channel::D, 0xf4) => Self::RequestTestPlug,
            (Channel::D, 0xf6) => Self::RequestVideoStandard,
            (Channel::D, 0xf7) => Self::DeveloperModeOn,
            (Channel::D, 0xfe) => Self::DeveloperModeOff,
            (Channel::D, 0xfa) => Self::EnableDiscInterrupts,
            _ => return None,
        })
    }

    /// Bytes of the whole message.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::SetPointerPosition => 3,
            Self::SetAttenuation => 5,
            Self::SetDisplay => MESSAGE_BYTES,
            Self::Undescribed | Self::RequestDiscStatus | Self::RequestDiscBase => 4,
            _ => 1,
        }
    }
}

/// What the player tells the SLAVE about itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Player {
    pub disc: Disc,
    /// The player's field rate is 60 Hz.
    pub sixty_hertz: bool,
    pub test_plug: bool,
}

/// The disc in the drive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Disc {
    None,
    AudioOnly,
    WithData,
}

/// Work a complete message leaves to the board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Mute(bool),
    ResetProcessor,
    /// Steps left to left, left to right, right to right, right to left.
    Attenuate([u8; 4]),
    Display([u8; 16]),
}

/// One channel: the message being collected and the answer being read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Port {
    message: [u8; MESSAGE_BYTES],
    received: u8,
    answer: [u8; ANSWER_BYTES],
    /// Next byte to read and bytes in the answer.
    next: u8,
    length: u8,
    /// Periods until the interrupt, 0 when none is due.
    delay: u16,
    interrupt: bool,
}

pod_struct!(Port {
    1 => message: [u8; MESSAGE_BYTES],
    2 => received: u8,
    3 => answer: [u8; ANSWER_BYTES],
    4 => next: u8,
    5 => length: u8,
    6 => delay: u16,
    7 => interrupt: bool,
});

impl Default for Port {
    fn default() -> Self {
        Self::RESET
    }
}

impl Port {
    const RESET: Self = Self {
        message: [0; MESSAGE_BYTES],
        received: 0,
        answer: [0; ANSWER_BYTES],
        next: 0,
        length: 0,
        delay: 0,
        interrupt: false,
    };

    /// Replaces the answer (quirk 7). A delay of 0 raises no interrupt.
    fn answer(&mut self, bytes: &[u8], delay: u16) {
        self.answer = [0; ANSWER_BYTES];
        self.length = 0;
        for (slot, &byte) in self.answer.iter_mut().zip(bytes) {
            *slot = byte;
            self.length += 1;
        }
        self.next = 0;
        self.delay = delay;
        self.interrupt = false;
    }

    fn read(&mut self) -> u8 {
        if self.next >= self.length {
            return 0xff;
        }
        let value = self.answer[usize::from(self.next) % ANSWER_BYTES];
        self.next += 1;
        self.delay = 0;
        self.interrupt = false;
        value
    }
}

/// The SLAVE as the main processor sees it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Slave {
    ports: [Port; 4],
    x: u16,
    y: u16,
    buttons: u8,
}

pod_struct!(Slave {
    1 => ports: [Port; 4],
    2 => x: u16,
    3 => y: u16,
    4 => buttons: u8,
});

impl Default for Slave {
    fn default() -> Self {
        Self::RESET
    }
}

impl Slave {
    /// No message, no answer, pointer in the top left corner.
    pub const RESET: Self = Self {
        ports: [Port::RESET; 4],
        x: 0,
        y: 0,
        buttons: 0,
    };

    /// Level of the interrupt output (quirk 1).
    #[must_use]
    pub fn interrupt(&self) -> bool {
        self.ports.iter().any(|port| port.interrupt)
    }

    /// Pointer position, X then Y.
    #[must_use]
    pub const fn pointer(&self) -> (u16, u16) {
        (self.x, self.y)
    }

    /// A processor read of a channel.
    pub fn read(&mut self, channel: Channel) -> u8 {
        self.ports[channel as usize].read()
    }

    /// A processor write to a channel. A first byte that starts no known
    /// message is dropped.
    pub fn write(&mut self, channel: Channel, value: u8, player: Player) -> Option<Action> {
        let port = &mut self.ports[channel as usize];
        let at = usize::from(port.received) % MESSAGE_BYTES;
        port.message[at] = value;
        let command = Command::of(channel, port.message[0]);
        let Some(command) = command else {
            port.received = 0;
            return None;
        };
        if at + 1 < command.bytes() {
            port.received += 1;
            return None;
        }
        port.received = 0;
        let message = port.message;
        self.run(command, message, player)
    }

    fn run(
        &mut self,
        command: Command,
        message: [u8; MESSAGE_BYTES],
        player: Player,
    ) -> Option<Action> {
        let [first, second, third, fourth, fifth, ..] = message;
        let [_, _, status, requests] = &mut self.ports;
        match command {
            Command::SetPointerPosition => {
                let x = (u16::from(second & 0x70) << 3) | u16::from(third & 0x7f);
                let y = (u16::from(second & 0x0f) << 6) | u16::from(first & 0x3f);
                self.x = x.min(POINTER_MAX_X);
                self.y = y.min(POINTER_MAX_Y);
            }
            Command::Mute => return Some(Action::Mute(true)),
            Command::Unmute => return Some(Action::Mute(false)),
            Command::ResetProcessor => return Some(Action::ResetProcessor),
            Command::SetAttenuation => {
                return Some(Action::Attenuate([second, third, fourth, fifth]));
            }
            Command::SetDisplay => {
                let mut segments = [0; 16];
                segments.copy_from_slice(&message[1..]);
                return Some(Action::Display(segments));
            }
            Command::RequestDiscStatus => {
                let disc = match player.disc {
                    Disc::None => 0,
                    Disc::AudioOnly => 1,
                    Disc::WithData => 2,
                };
                requests.answer(&[0xb0, 0x00, disc, 0x15], DISC_STATUS_DELAY);
            }
            Command::RequestRevision => status.answer(&[0xf0, 0x20, 0x20], ANSWER_DELAY),
            Command::RequestPointerType => status.answer(&[0xf3, 0x01], ANSWER_DELAY),
            Command::RequestTestPlug => {
                status.answer(&[0xf4, u8::from(player.test_plug)], ANSWER_DELAY);
            }
            Command::RequestVideoStandard => {
                status.answer(&[0xf6, if player.sixty_hertz { 1 } else { 2 }], 0);
            }
            Command::EnablePointer
            | Command::DisablePointer
            | Command::EnableKeyEvents
            | Command::Undescribed
            | Command::RequestDiscBase
            | Command::DeveloperModeOn
            | Command::DeveloperModeOff
            | Command::EnableDiscInterrupts => {}
        }
        None
    }

    /// Moves the pointer and sets its buttons. A change is reported at once
    /// on channel A.
    pub fn move_pointer(&mut self, dx: i16, dy: i16, button_1: bool, button_2: bool) {
        let buttons = if button_1 { POINTER_BUTTON_1 } else { 0 }
            | if button_2 { POINTER_BUTTON_2 } else { 0 };
        if dx == 0 && dy == 0 && buttons == self.buttons {
            return;
        }
        self.buttons = buttons;
        self.x = self.x.saturating_add_signed(dx).min(POINTER_MAX_X);
        self.y = self.y.saturating_add_signed(dy).min(POINTER_MAX_Y);
        self.emit_pointer(buttons | POINTER_ACTIVE);
    }

    /// Applies an absolute (`T`) or absolute-screen (`S`) pointing-device
    /// packet, scaling its 10-bit coordinates onto `0..=POINTER_MAX_X` and
    /// `0..=POINTER_MAX_Y` (`choice`, [U-4661]).
    pub fn apply_absolute(&mut self, report: Absolute) {
        let (x, y) = report.scale_to_display(POINTER_MAX_X, POINTER_MAX_Y);
        let buttons = if report.button_1 { POINTER_BUTTON_1 } else { 0 }
            | if report.button_2 { POINTER_BUTTON_2 } else { 0 };
        let active = if report.pen_down { POINTER_ACTIVE } else { 0 };
        self.buttons = buttons;
        self.x = x;
        self.y = y;
        self.emit_pointer(buttons | active);
    }

    /// Applies any decoded serial pointing-device packet to Channel A.
    pub fn apply_packet(&mut self, packet: Packet) {
        match packet {
            Packet::Motion(motion) => self.move_pointer(
                i16::from(motion.x),
                i16::from(motion.y),
                motion.button_1,
                motion.button_2,
            ),
            Packet::Absolute(abs) => self.apply_absolute(abs),
        }
    }

    fn emit_pointer(&mut self, flags: u8) {
        let [x_high, x_low] = split(self.x);
        let [y_high, y_low] = split(self.y);
        let [pointer, ..] = &mut self.ports;
        pointer.answer(&[flags | x_high, x_low, y_high, y_low], 0);
        pointer.interrupt = true;
    }

    /// Periods until the next interrupt that is due, if any.
    #[must_use]
    pub fn next_event(&self) -> Option<u16> {
        self.ports
            .iter()
            .map(|port| port.delay)
            .filter(|&delay| delay != 0)
            .min()
    }

    /// Passes time, in periods of [`PERIODS_PER_SECOND`].
    pub fn advance(&mut self, periods: u16) {
        for port in &mut self.ports {
            if port.delay != 0 {
                port.delay = port.delay.saturating_sub(periods);
                port.interrupt |= port.delay == 0;
            }
        }
    }
}

/// Bits 9–7 and bits 6–0 of a coordinate.
const fn split(value: u16) -> [u8; 2] {
    let [high, low] = (value << 1).to_be_bytes();
    [high & 7, low >> 1]
}
