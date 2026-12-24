// SPDX-License-Identifier: MPL-2.0
//! # Maple host: peripheral bus DMA
//!
//! ## Overview
//!
//! Maple is the serial bus of the four controller ports. A program puts a
//! table of frames into main memory. The host sends each frame to its port
//! and stores the reply, all by DMA. Software starts it, or the end of
//! vertical blanking. (official \[1] §5.1.1, confidence high)
//!
//! [`MapleHost`] holds the registers and walks the table. It touches neither
//! memory nor the devices. While [`MapleHost::step`] names a [`Step`], the
//! owner does what it says and reports back:
//!
//! - [`Step::Word`]: read a word of the table, call [`MapleHost::word`].
//! - [`Step::Frame`]: read the frame, give it to the port, store the reply at
//!   the address of the step (or [`NO_RESPONSE`] or [`PARITY_ERROR`]), and call
//!   [`MapleHost::done`].
//! - [`Step::Line`]: send the pattern to the port, call [`MapleHost::done`].
//!
//! The formats of the frames are in the crate `top-maple`.
//!
//! ## Register map
//!
//! Offsets from [`BASE`]; every register is 32 bits wide. (official \[1]
//! §5.1.2, §8.4.1.2, confidence high)
//!
//! | Offset | Name | Function |
//! |---|---|---|
//! | `04` | `SB_MDSTAR` | table address, bits 28:5 |
//! | `10` | `SB_MDTSEL` | trigger: 0 software, 1 end of vertical blanking |
//! | `14` | `SB_MDEN` | enable; writing 0 aborts |
//! | `18` | `SB_MDST` | start and busy |
//! | `80` | `SB_MSYS` | timeout, single trigger, bit rate, start delay |
//! | `84` | `SB_MST` | status, read only |
//! | `88` | `SB_MSHTCL` | re-arms the single trigger, write only |
//! | `8C` | `SB_MDAPRO` | permitted range of main memory, write only |
//! | `E8` | `SB_MMSEL` | which bit of a word is sent first |
//! | `F4` | `SB_MTXDAD` | address of the last table or frame access, read only |
//! | `F8`, `FC` | `SB_MRXDAD`, `SB_MRXDBD` | address of the reply, read only |
//!
//! `SB_MSYS`: bits 31:16 timeout in units of 20 ns, bit 12 single trigger,
//! bits 9:8 bit rate (0 is 2 Mbit/s, 1 is 1 Mbit/s), bits 3:0 delay of the
//! start after the end of vertical blanking in units of 1.3 ms.
//!
//! `SB_MDAPRO`: bits 31:16 must be `6155` or the write has no effect. Bits
//! 14:8 are the first and bits 6:0 the last permitted megabyte, counted from
//! `08000000`.
//!
//! ## Behaviour and quirks
//!
//! 1. A table entry is an instruction word, the address for the reply, and the
//!    frame. Instruction: bit 31 last entry, bits 17:16 port, bits 10:8
//!    pattern, bits 7:0 words of the frame minus one. (official \[1] §5.1.1,
//!    confidence high)
//! 2. Pattern 0 sends the frame. 2 puts the port into light-gun mode, 3 resets
//!    the port, 4 ends light-gun mode, 7 does nothing for a while. These four
//!    are instruction words alone, without address and frame. (patterns:
//!    official \[1] §5.1.1; no address word: consensus \[2], confidence medium)
//! 3. In light-gun mode the entries have no effect until pattern 4 comes.
//!    (official \[1] §5.1.1, confidence high)
//! 4. After the last entry the busy bit clears and the end interrupt comes.
//!    (official \[1] §8.5.2, confidence high)
//! 5. Writing 0 to `SB_MDEN` lets the port finish its frame, then stops without
//!    an interrupt. (official \[1] §5.1.6, confidence high)
//! 6. `SB_MDTSEL` and `SB_MSYS` do not change while `SB_MDEN` is set.
//!    (official \[1] §5.1.6, confidence high)
//! 7. A write to `SB_MDST` counts only with the software trigger. (official
//!    \[1] §8.4.1.2, confidence high) It needs `SB_MDEN` too.
//! 8. With the other trigger the busy bit is set from the end of vertical
//!    blanking on, and bit 31 of `SB_MST` only after the delay. (official \[1]
//!    §5.1.6, confidence high)
//! 9. With the single trigger bit set, one start disarms the trigger until
//!    `SB_MSHTCL` is written. Selecting the trigger again arms it too.
//!    (official \[1] §5.1.6, §8.4.1.2, confidence high)
//! 10. A table address outside the permitted range raises the illegal address
//!     interrupt when it is written and when a start uses it. Reading outside
//!     the range during the walk raises the overrun interrupt. Both end the
//!     transfer without the end interrupt. (official \[1] §5.1.6, confidence
//!     high)
//! 11. A reply address outside the range raises no interrupt (official \[1]
//!     §5.1.6); the reply is not stored here. (U-5273)
//! 12. A transfer that is active when vertical blanking starts raises the
//!     overrun-into-blank interrupt and goes on. (official \[1] §5.1.6,
//!     confidence high)
//! 13. The undefined patterns 1, 5 and 6 raise the illegal command interrupt
//!     and end the transfer. (the interrupt is official \[1] §8.5.2; that these
//!     patterns are the case is inferred, U-5271)
//!
//! ## Known unknowns
//!
//! U-5271 for the duration of the exchanges, U-5273 for replies outside the
//! range and the bytes after a reply. The bit order of `SB_MMSEL`, the state
//! fields of `SB_MST` and the test registers are not modelled.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, 2 September 1999: §5.1 "Peripherals", §8.4.1.2
//!    "Maple peripheral interface", §8.5.2 "List of interrupt sources".
//! 2. Marcus Comstedt, *Dreamcast Programming*, "Maple bus".
//!    <https://mc.pp.se/dc/maplebus.html>

use top_state::Pod;

use crate::sb::{Interrupts, error, normal};

/// Physical address of the first Maple register.
pub const BASE: u32 = 0x005F_6C00;

pub const SB_MDSTAR: u32 = 0x04;
pub const SB_MDTSEL: u32 = 0x10;
pub const SB_MDEN: u32 = 0x14;
pub const SB_MDST: u32 = 0x18;
pub const SB_MSYS: u32 = 0x80;
pub const SB_MST: u32 = 0x84;
pub const SB_MSHTCL: u32 = 0x88;
pub const SB_MDAPRO: u32 = 0x8C;
pub const SB_MMSEL: u32 = 0xE8;
pub const SB_MTXDAD: u32 = 0xF4;
pub const SB_MRXDAD: u32 = 0xF8;
pub const SB_MRXDBD: u32 = 0xFC;

/// First word of a reply that did not come in time.
pub const NO_RESPONSE: u32 = 0xFFFF_FFFF;
/// First word of a reply with a parity error.
pub const PARITY_ERROR: u32 = 0xFFFF_FF00;
/// Unit of [`MapleHost::timeout`] in nanoseconds.
pub const TIMEOUT_UNIT_NS: u32 = 20;
/// Unit of [`MapleHost::delay`] in nanoseconds.
pub const DELAY_UNIT_NS: u32 = 1_300_000;

/// `SB_MSYS` after reset: a timeout of 300 microseconds.
const MSYS_RESET: u32 = 0x3A98_0000;
/// Defined bits of `SB_MSYS`.
const MSYS_MASK: u32 = 0xFFFF_130F;
/// Upper half of a valid write to `SB_MDAPRO`.
const PROTECTION_KEY: u32 = 0x6155;
/// Bits of a 32-byte aligned physical address.
const ADDRESS_MASK: u32 = 0x1FFF_FFE0;
/// The line monitor of `SB_MST` with every line high.
const LINES_IDLE: u32 = 0xFF;

/// What a port gets that is not a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    /// Hand the second line to the light gun.
    LightGun,
    Reset,
    /// Take the second line back from the light gun.
    LightGunReturn,
    /// Wait; \[1] gives about 160 microseconds.
    Nop,
}

/// What the host does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Read the word at `address`.
    Word { address: u32 },
    /// Send the `words` words from `address` on to `port`. The reply goes to
    /// `reply`; `None` when it must not be stored (quirk 11).
    Frame {
        port: u8,
        address: u32,
        words: u32,
        reply: Option<u32>,
    },
    /// Send a pattern to `port`.
    Line { port: u8, pattern: Pattern },
}

/// Where the walk stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    #[default]
    Idle = 0,
    /// Waiting for the delay after vertical blanking.
    Delay = 1,
    /// Reading an instruction.
    Instruction = 2,
    /// Reading the address for the reply.
    Reply = 3,
    /// Exchanging a frame.
    Frame = 4,
    /// Sending a pattern.
    Line = 5,
}

/// The Maple registers and the table walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct MapleHost {
    #[id(1)]
    table: u32,
    #[id(2)]
    vblank_trigger: bool,
    #[id(3)]
    enabled: bool,
    #[id(4)]
    msb_select: u32,
    #[id(5)]
    system: u32,
    /// Bits 14:0 of `SB_MDAPRO`.
    #[id(6)]
    protection: u32,
    /// The single trigger can start a transfer (quirk 9).
    #[id(7)]
    armed: bool,
    #[id(8)]
    phase: Phase,
    /// Next address of the table.
    #[id(9)]
    #[range(0..0x2000_0000)]
    cursor: u32,
    /// Instruction word of the current entry.
    #[id(10)]
    instruction: u32,
    /// Reply address of the current or last frame.
    #[id(11)]
    reply: u32,
    /// Port in light-gun mode.
    #[id(12)]
    gun: Option<u8>,
}

impl Default for MapleHost {
    /// State after reset.
    fn default() -> Self {
        Self {
            table: 0,
            vblank_trigger: false,
            enabled: false,
            msb_select: 1,
            system: MSYS_RESET,
            protection: 0x7F00,
            armed: true,
            phase: Phase::Idle,
            cursor: 0,
            instruction: 0,
            reply: 0,
            gun: None,
        }
    }
}

impl MapleHost {
    /// Reads a register. Write-only registers and gaps read zero, which is
    /// provisional: \[1] calls the value undefined.
    #[must_use]
    pub const fn read(&self, offset: u32) -> u32 {
        match offset {
            SB_MDSTAR => self.table,
            SB_MDTSEL => self.vblank_trigger as u32,
            SB_MDEN => self.enabled as u32,
            SB_MDST => self.busy() as u32,
            SB_MSYS => self.system,
            SB_MST => ((self.active() as u32) << 31) | LINES_IDLE,
            SB_MMSEL => self.msb_select,
            SB_MTXDAD => self.cursor & ADDRESS_MASK,
            SB_MRXDAD | SB_MRXDBD => self.reply,
            _ => 0,
        }
    }

    /// Applies a program write.
    pub fn write(&mut self, offset: u32, value: u32, irq: &mut Interrupts) {
        let bit = value & 1 != 0;
        match offset {
            SB_MDSTAR => {
                self.table = value & ADDRESS_MASK;
                if !self.permits(self.table) {
                    irq.raise_error(error::MAPLE_ILLEGAL_ADDRESS);
                }
            }
            SB_MDTSEL if !self.enabled => {
                self.vblank_trigger = bit;
                self.armed |= bit;
            }
            SB_MDEN => {
                self.enabled = bit;
                if !bit && !matches!(self.phase, Phase::Frame | Phase::Line) {
                    self.phase = Phase::Idle;
                }
            }
            SB_MDST if bit && !self.vblank_trigger && self.enabled && !self.busy() => {
                self.start(irq);
            }
            SB_MSYS if !self.enabled => self.system = value & MSYS_MASK,
            SB_MSHTCL => self.armed |= bit,
            SB_MDAPRO if value >> 16 == PROTECTION_KEY => self.protection = value & 0x7F7F,
            SB_MMSEL => self.msb_select = value & 1,
            _ => {}
        }
    }

    /// `SB_MDST`: a transfer runs or waits for its delay.
    #[must_use]
    pub const fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    /// `SB_MST` bit 31: the ports are being served.
    #[must_use]
    pub const fn active(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Delay)
    }

    /// The port in light-gun mode: its gun can latch the beam position.
    #[must_use]
    pub const fn light_gun(&self) -> Option<u8> {
        self.gun
    }

    /// Longest wait for a reply, from the start of sending, in units of
    /// [`TIMEOUT_UNIT_NS`].
    #[must_use]
    pub const fn timeout(&self) -> u32 {
        self.system >> 16
    }

    /// Wait before a transfer that vertical blanking started, in units of
    /// [`DELAY_UNIT_NS`].
    #[must_use]
    pub const fn delay(&self) -> u32 {
        self.system & 0xF
    }

    /// Bits per second on the wire. The two codes without a meaning give the
    /// default rate.
    #[must_use]
    pub const fn bit_rate(&self) -> u32 {
        if (self.system >> 8) & 3 == 1 {
            1_000_000
        } else {
            2_000_000
        }
    }

    /// The end of vertical blanking. Returns true when a transfer now waits
    /// for [`MapleHost::delay`]; the owner then calls
    /// [`MapleHost::delay_over`].
    pub fn vblank_out(&mut self, irq: &mut Interrupts) -> bool {
        let single = self.system & (1 << 12) != 0;
        if !self.vblank_trigger || !self.enabled || self.busy() || (single && !self.armed) {
            return false;
        }
        self.armed = !single;
        if self.delay() == 0 {
            self.start(irq);
            return false;
        }
        self.phase = Phase::Delay;
        true
    }

    /// The delay after vertical blanking has passed. Does nothing when the
    /// transfer was aborted meanwhile.
    pub fn delay_over(&mut self, irq: &mut Interrupts) {
        if self.phase == Phase::Delay {
            self.start(irq);
        }
    }

    /// The start of vertical blanking (quirk 12).
    pub const fn vblank_in(&self, irq: &mut Interrupts) {
        if self.active() {
            irq.raise_normal(normal::MAPLE_VBLANK_OVER);
        }
    }

    /// What the host does next; `None` when nothing runs.
    #[must_use]
    pub fn step(&self) -> Option<Step> {
        Some(match self.phase {
            Phase::Idle | Phase::Delay => return None,
            Phase::Instruction | Phase::Reply => Step::Word {
                address: self.cursor,
            },
            Phase::Frame => Step::Frame {
                port: self.port(),
                address: self.cursor,
                words: self.words(),
                reply: self.permits(self.reply).then_some(self.reply),
            },
            Phase::Line => Step::Line {
                port: self.port(),
                pattern: self.pattern()?,
            },
        })
    }

    /// Takes the word that [`Step::Word`] asked for.
    pub fn word(&mut self, value: u32, irq: &mut Interrupts) {
        match self.phase {
            Phase::Instruction => {
                self.instruction = value;
                self.cursor = self.cursor.wrapping_add(4);
                self.decode(irq);
            }
            Phase::Reply => {
                self.cursor = self.cursor.wrapping_add(4);
                self.reply = value & ADDRESS_MASK;
                let end = self.cursor + (self.words() - 1) * 4;
                if !self.permits(self.cursor) || !self.permits(end) {
                    self.fail(error::MAPLE_DMA_OVERRUN, irq);
                } else if self.gun.is_some() {
                    self.next_entry(irq);
                } else {
                    self.phase = Phase::Frame;
                }
            }
            Phase::Idle | Phase::Delay | Phase::Frame | Phase::Line => {}
        }
    }

    /// The port has finished the frame or the pattern of the last step.
    pub fn done(&mut self, irq: &mut Interrupts) {
        match self.phase {
            Phase::Line => match self.pattern() {
                Some(Pattern::LightGun) => self.gun = Some(self.port()),
                Some(Pattern::LightGunReturn) => self.gun = None,
                Some(Pattern::Reset | Pattern::Nop) | None => {}
            },
            Phase::Frame => {}
            Phase::Idle | Phase::Delay | Phase::Instruction | Phase::Reply => return,
        }
        if self.enabled {
            self.next_entry(irq);
        } else {
            self.phase = Phase::Idle;
        }
    }

    fn start(&mut self, irq: &mut Interrupts) {
        if !self.permits(self.table) {
            self.fail(error::MAPLE_ILLEGAL_ADDRESS, irq);
            return;
        }
        self.cursor = self.table;
        self.phase = Phase::Instruction;
    }

    /// Acts on a new instruction word (quirks 2, 3 and 13).
    fn decode(&mut self, irq: &mut Interrupts) {
        if self.instruction & 0x700 == 0 {
            self.phase = Phase::Reply;
            self.check_cursor(irq);
            return;
        }
        match self.pattern() {
            None => self.fail(error::MAPLE_ILLEGAL_COMMAND, irq),
            Some(Pattern::LightGunReturn) => self.phase = Phase::Line,
            Some(_) if self.gun.is_some() => self.next_entry(irq),
            Some(_) => self.phase = Phase::Line,
        }
    }

    /// Goes to the entry after the current one, or ends (quirk 4).
    fn next_entry(&mut self, irq: &mut Interrupts) {
        if self.instruction & 0x700 == 0 {
            self.cursor = self.cursor.wrapping_add(self.words() * 4);
        }
        if self.instruction >> 31 != 0 {
            self.phase = Phase::Idle;
            irq.raise_normal(normal::MAPLE_DMA_DONE);
            return;
        }
        self.phase = Phase::Instruction;
        self.check_cursor(irq);
    }

    /// Ends the transfer when the next table word is out of range (quirk 10).
    fn check_cursor(&mut self, irq: &mut Interrupts) {
        if !self.permits(self.cursor) {
            self.fail(error::MAPLE_DMA_OVERRUN, irq);
        }
    }

    const fn fail(&mut self, bit: u32, irq: &mut Interrupts) {
        self.phase = Phase::Idle;
        irq.raise_error(bit);
    }

    /// Whether `address` lies in the range of `SB_MDAPRO`.
    const fn permits(&self, address: u32) -> bool {
        let megabyte = address >> 20;
        let first = 0x80 | (self.protection >> 8);
        let last = 0x80 | (self.protection & 0x7F);
        first <= megabyte && megabyte <= last
    }

    const fn port(&self) -> u8 {
        ((self.instruction >> 16) & 3).to_le_bytes()[0]
    }

    const fn words(&self) -> u32 {
        (self.instruction & 0xFF) + 1
    }

    /// The pattern of the current instruction; `None` for a frame and for the
    /// undefined ones.
    const fn pattern(&self) -> Option<Pattern> {
        match (self.instruction >> 8) & 7 {
            2 => Some(Pattern::LightGun),
            3 => Some(Pattern::Reset),
            4 => Some(Pattern::LightGunReturn),
            7 => Some(Pattern::Nop),
            _ => None,
        }
    }
}
