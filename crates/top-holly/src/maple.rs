// SPDX-License-Identifier: MPL-2.0
//! # Maple host: peripheral bus DMA
//!
//! **Used in:** Sega Dreamcast (HKT-3000), Sega NAOMI / NAOMI 2 (315-6146
//! MIE / JVS bridge and direct filter-board ports), and Sammy Atomiswave
//! (JAMMA Maple I/O). (Dreamcast: official \[1]; NAOMI MIE and Atomiswave:
//! single-source \[3]\[4])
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
//! For raw vendor commands and programmable endpoints (such as NAOMI's
//! 315-6146 MIE microcontroller streaming command `0x86` replies through its
//! 32-byte staging window, or Atomiswave's Maple I/O bridge),
//! [`MapleContinuation`] drives [`MapleHost`] against a [`MapleEndpoint`] and
//! [`MapleMemory`] without changing [`MapleHost`]'s saved-state layout:
//!
//! - Transmitted words follow the DMA descriptor length independently of the
//!   header's payload-word byte, keeping raw command bytes unmodified.
//! - Replies may stay [`MapleReplyPoll::Pending`] while the endpoint runs
//!   firmware, arrive incrementally as [`MapleReplyPoll::Chunk`] segments
//!   across buffer boundaries, stay [`MapleReplyPoll::Silent`] until the
//!   `SB_MSYS` timeout expires, or terminate with [`MapleReplyPoll::ParityError`].
//!
//! Console peripheral frame formats live in the crate `top-maple`.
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
//! 14. Raw vendor frames and programmable endpoints: the DMA table walker
//!     forwards `N + 1` transmitted words per descriptor without interpreting
//!     the command byte, so vendor commands (e.g. NAOMI MIE command `0x86`)
//!     and multi-buffer replies (32-byte staging chunks) share the same host
//!     contract. Every written reply word is checked against `SB_MDAPRO`, and
//!     a pending or silent endpoint that passes the `SB_MSYS` deadline stores
//!     [`NO_RESPONSE`] (official host framing \[1]; MIE staging and command
//!     `0x86` single-source \[3]\[4], U-5860, U-5920).
//! 15. The timeout does not limit the length of a reply. Its field ends at
//!     1.31 ms (official \[1] §8.4.1.2), and a block read from a Visual Memory
//!     takes 5.7 ms on the wire (hw-measured,
//!     `docs/research/dc/maple.md`). In this model it limits each silence: the
//!     one before the reply and the one before each later part. Whether the
//!     host watches the pauses inside a reply is not known. (choice, U-5271)
//!
//! ## Known unknowns
//!
//! - U-5271: duration of exchanges and undefined patterns.
//! - U-5273: replies outside `SB_MDAPRO` and bytes written past a reply.
//! - U-5860: NAOMI 315-6146 MIE instruction timing, buffer transitions and
//!   reply deadlines.
//! - U-5920: Atomiswave JAMMA Maple bridge timing and identification details.
//!
//! The bit order of `SB_MMSEL`, the state fields of `SB_MST` and the test
//! registers are not modelled.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, 2 September 1999: §5.1 "Peripherals", §8.4.1.2
//!    "Maple peripheral interface", §8.5.2 "List of interrupt sources".
//! 2. Marcus Comstedt, *Dreamcast Programming*, "Maple bus".
//!    <https://mc.pp.se/dc/maplebus.html>
//! 3. MAME contributors, `src/mame/sega/mie.cpp:8–73,129–179,264–295,332–381`
//!    at commit `163c0f30944484b8689670514e2d4e06ffbf1f40` (single-source).
//! 4. Flycast contributors, `core/hw/maple/maple_jvs.cpp:1865–2069` at commit
//!    `fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc` (single-source).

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
/// Maximum number of 32-bit words in one Maple frame (1 header + 255 payload
/// words = 1024 bytes).
pub const MAX_FRAME_WORDS: usize = 256;
const MAX_FRAME_WORDS_U16: u16 = 256;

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

    /// Longest wait for a reply in nanoseconds (`timeout() * TIMEOUT_UNIT_NS`).
    #[must_use]
    pub const fn timeout_ns(&self) -> u64 {
        widen_u32(self.timeout()) * widen_u32(TIMEOUT_UNIT_NS)
    }

    /// Wait before a transfer that vertical blanking started, in units of
    /// [`DELAY_UNIT_NS`].
    #[must_use]
    pub const fn delay(&self) -> u32 {
        self.system & 0xF
    }

    /// Wait before a vertical-blanking transfer in nanoseconds
    /// (`delay() * DELAY_UNIT_NS`).
    #[must_use]
    pub const fn delay_ns(&self) -> u64 {
        widen_u32(self.delay()) * widen_u32(DELAY_UNIT_NS)
    }

    /// Whether `address` lies inside the range permitted by `SB_MDAPRO`
    /// (side-effect-free).
    #[must_use]
    pub const fn permits_address(&self, address: u32) -> bool {
        self.permits(address)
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

/// Raw 32-bit Maple frame header, keeping the command byte uninterpreted so
/// vendor commands (such as NAOMI MIE command `0x86`) pass through unmodified.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct RawHeader {
    /// Raw command byte (standard console code or vendor command).
    #[id(1)]
    pub command: u8,
    /// Recipient address byte (bits `7:6` port, bit 5 main, bits `4:0` sockets).
    #[id(2)]
    pub recipient: u8,
    /// Sender address byte.
    #[id(3)]
    pub sender: u8,
    /// Declared additional payload words (`0..=255`), independent of the DMA
    /// descriptor's transmitted word count.
    #[id(4)]
    pub payload_words: u8,
}

impl RawHeader {
    /// Decodes a little-endian header word as stored in guest RAM.
    #[must_use]
    pub const fn from_word(word: u32) -> Self {
        let [command, recipient, sender, payload_words] = word.to_le_bytes();
        Self {
            command,
            recipient,
            sender,
            payload_words,
        }
    }

    /// Encodes this header into its little-endian word representation.
    #[must_use]
    pub const fn to_word(self) -> u32 {
        u32::from_le_bytes([
            self.command,
            self.recipient,
            self.sender,
            self.payload_words,
        ])
    }

    /// Port index (`0..=3`) encoded in bits `7:6` of [`Self::recipient`].
    #[must_use]
    pub const fn port(self) -> u8 {
        self.recipient >> 6
    }

    /// Builds a reply header with `sender` and `recipient` swapped.
    #[must_use]
    pub const fn reply(self, command: u8, payload_words: u8) -> Self {
        Self {
            command,
            recipient: self.sender,
            sender: self.recipient,
            payload_words,
        }
    }
}

/// Computes the Maple wire XOR check byte over all header and payload words.
///
/// Because XOR is commutative and associative, folding little-endian RAM bytes
/// gives the exact same check byte as folding reversed wire byte order.
#[must_use]
pub fn xor_checksum(words: &[u32]) -> u8 {
    let mut check = 0u8;
    for &word in words {
        for byte in word.to_le_bytes() {
            check ^= byte;
        }
    }
    check
}

/// Result of polling a [`MapleEndpoint`] for the next reply chunk of an
/// in-flight frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapleReplyPoll {
    /// The endpoint is still running or preparing its next staging buffer.
    /// Re-poll no earlier than `retry_at` unless the `SB_MSYS` timeout expires
    /// first.
    Pending { retry_at: Option<u64> },
    /// The endpoint wrote `words` reply words into the caller's slice. When
    /// `is_final` is `false`, continuation remains active for subsequent
    /// buffer chunks, and the `SB_MSYS` timeout starts again; when `true`, the
    /// frame finishes.
    Chunk { words: usize, is_final: bool },
    /// The endpoint will not answer this frame (disconnected port or ignored
    /// command). Wait until the `SB_MSYS` timeout expires, then store
    /// [`NO_RESPONSE`].
    Silent,
    /// Wire reply failed XOR/parity verification; store [`PARITY_ERROR`] and
    /// finish the entry.
    ParityError,
}

/// Programmable or synchronous Maple bus endpoint (e.g. NAOMI 315-6146 MIE or
/// Atomiswave JAMMA Maple I/O).
pub trait MapleEndpoint {
    /// Delivers the raw transmitted frame words (`1..=256`, matching the DMA
    /// descriptor length) sent to `port` at tick `now`.
    fn submit_frame(&mut self, port: u8, words: &[u32], now: u64);

    /// Polls `port` at tick `now` for the next reply chunk, writing produced
    /// words into `out` (up to `out.len()` words).
    fn poll_reply(&mut self, port: u8, now: u64, out: &mut [u32]) -> MapleReplyPoll;

    /// Handles a non-frame line pattern (`Reset`, `LightGun`, `LightGunReturn`,
    /// `Nop`) on `port` at tick `now`.
    fn line_pattern(&mut self, _port: u8, _pattern: Pattern, _now: u64) {}

    /// Notifies `port` that the host timed out waiting for a reply at `now`.
    fn on_timeout(&mut self, _port: u8, _now: u64) {}
}

/// Memory port used by [`MapleContinuation`] to read DMA table words/frames
/// and write replies.
pub trait MapleMemory {
    /// Reads one 32-bit little-endian word from physical `address`.
    fn read_word(&mut self, address: u32) -> u32;

    /// Writes one 32-bit little-endian word to physical `address`.
    fn write_word(&mut self, address: u32, value: u32);
}

/// Timing context for one [`MapleContinuation::step`] call in the board's
/// local tick domain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MapleClock {
    /// Current emulated tick.
    pub now: u64,
    /// Timeout duration converted from [`MapleHost::timeout`] into the board's
    /// tick domain.
    pub timeout_ticks: u64,
}

/// Phase of [`MapleContinuation`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum ContinuationPhase {
    /// No frame is currently in flight.
    #[default]
    Idle = 0,
    /// A raw frame was submitted and the host is waiting for initial or
    /// subsequent reply chunks across staging buffer boundaries.
    AwaitingReply = 1,
    /// The endpoint declared silence and the host is waiting for the
    /// `SB_MSYS` timeout deadline before storing [`NO_RESPONSE`].
    WaitingSilence = 2,
}

/// Result of one [`MapleContinuation::step`] call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapleStepOutcome {
    /// No Maple DMA transfer is active.
    Idle,
    /// A `VBlank`-triggered transfer is waiting for [`MapleHost::delay_over`].
    WaitingDelay,
    /// An in-flight frame is still waiting for a reply chunk or silence
    /// timeout.
    Pending {
        port: u8,
        retry_at: Option<u64>,
        deadline: u64,
    },
    /// A non-final reply chunk was stored; continuation remains active for
    /// further chunks across buffer boundaries.
    ChunkReceived {
        port: u8,
        chunk_words: u16,
        total_words: u16,
        deadline: u64,
    },
    /// The final reply chunk committed and [`MapleHost::done`] was called.
    Completed { port: u8, total_words: u16 },
    /// The reply timed out; [`NO_RESPONSE`] was stored (if permitted by
    /// `SB_MDAPRO`) and [`MapleHost::done`] was called.
    TimedOut { port: u8 },
    /// A parity error occurred; [`PARITY_ERROR`] was stored (if permitted by
    /// `SB_MDAPRO`) and [`MapleHost::done`] was called.
    ParityError { port: u8 },
    /// A line pattern entry executed and [`MapleHost::done`] was called.
    LinePattern { port: u8, pattern: Pattern },
}

#[derive(Clone, Copy)]
struct FrameStart {
    port: u8,
    address: u32,
    words: u32,
    reply: Option<u32>,
}

#[derive(Clone, Copy)]
struct ChunkReply<'a> {
    clock: MapleClock,
    words: &'a [u32],
    is_final: bool,
}

/// Resumable host-side continuation state for raw Maple frame exchanges.
///
/// Kept as a companion [`Pod`] block to [`MapleHost`] so arcade boards can
/// persist multi-buffer vendor replies and pending deadlines without altering
/// Dreamcast's saved-state layout for [`MapleHost`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct MapleContinuation {
    #[id(1)]
    phase: ContinuationPhase,
    #[id(2)]
    port: u8,
    #[id(3)]
    has_reply_addr: bool,
    #[id(4)]
    reply_addr: u32,
    #[id(5)]
    received_words: u16,
    #[id(6)]
    deadline: u64,
    #[id(7)]
    retry_at: Option<u64>,
}

impl Default for MapleContinuation {
    fn default() -> Self {
        Self::blank()
    }
}

impl MapleContinuation {
    const fn blank() -> Self {
        Self {
            phase: ContinuationPhase::Idle,
            port: 0,
            has_reply_addr: false,
            reply_addr: 0,
            received_words: 0,
            deadline: 0,
            retry_at: None,
        }
    }

    /// Validates a restored continuation state.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.received_words <= MAX_FRAME_WORDS_U16
            && self.port <= 3
            && (!matches!(self.phase, ContinuationPhase::Idle) || self.received_words == 0)
    }

    /// Current continuation phase (side-effect-free).
    #[must_use]
    pub const fn phase(&self) -> ContinuationPhase {
        self.phase
    }

    /// Port of the in-flight frame when active (side-effect-free).
    #[must_use]
    pub const fn port(&self) -> u8 {
        self.port
    }

    /// Reply words received so far for the current frame (side-effect-free).
    #[must_use]
    pub const fn received_words(&self) -> u16 {
        self.received_words
    }

    /// Timeout deadline of the current frame (side-effect-free).
    #[must_use]
    pub const fn deadline(&self) -> u64 {
        self.deadline
    }

    /// Earliest tick at which the scheduler should re-poll this continuation,
    /// bounded by [`Self::deadline`]. `None` when idle.
    #[must_use]
    pub const fn next_poll_at(&self) -> Option<u64> {
        match self.phase {
            ContinuationPhase::Idle => None,
            ContinuationPhase::WaitingSilence => Some(self.deadline),
            ContinuationPhase::AwaitingReply => match self.retry_at {
                Some(retry) if retry < self.deadline => Some(retry),
                _ => Some(self.deadline),
            },
        }
    }

    /// Clears any in-flight exchange state.
    pub const fn reset(&mut self) {
        *self = Self::blank();
    }

    /// Advances the Maple table walk or polls an in-flight raw frame exchange.
    pub fn step<E: MapleEndpoint, M: MapleMemory>(
        &mut self,
        host: &mut MapleHost,
        endpoint: &mut E,
        memory: &mut M,
        irq: &mut Interrupts,
        clock: MapleClock,
    ) -> MapleStepOutcome {
        if self.phase != ContinuationPhase::Idle {
            if !matches!(host.step(), Some(Step::Frame { .. })) {
                self.reset();
            } else if self.phase == ContinuationPhase::WaitingSilence {
                return self.step_silence(host, endpoint, memory, irq, clock.now);
            } else {
                return self.poll_active_reply(host, endpoint, memory, irq, clock);
            }
        }
        loop {
            match host.step() {
                None => {
                    return if host.busy() {
                        MapleStepOutcome::WaitingDelay
                    } else {
                        MapleStepOutcome::Idle
                    };
                }
                Some(Step::Word { address }) => {
                    let word = memory.read_word(address);
                    host.word(word, irq);
                }
                Some(Step::Line { port, pattern }) => {
                    endpoint.line_pattern(port, pattern, clock.now);
                    host.done(irq);
                    return MapleStepOutcome::LinePattern { port, pattern };
                }
                Some(Step::Frame {
                    port,
                    address,
                    words,
                    reply,
                }) => {
                    return self.begin_frame(
                        host,
                        endpoint,
                        memory,
                        irq,
                        clock,
                        FrameStart {
                            port,
                            address,
                            words,
                            reply,
                        },
                    );
                }
            }
        }
    }

    fn step_silence<E: MapleEndpoint, M: MapleMemory>(
        &mut self,
        host: &mut MapleHost,
        endpoint: &mut E,
        memory: &mut M,
        irq: &mut Interrupts,
        now: u64,
    ) -> MapleStepOutcome {
        let port = self.port;
        if now >= self.deadline {
            endpoint.on_timeout(port, now);
            self.finish_status_word(host, memory, irq, NO_RESPONSE);
            MapleStepOutcome::TimedOut { port }
        } else {
            MapleStepOutcome::Pending {
                port,
                retry_at: Some(self.deadline),
                deadline: self.deadline,
            }
        }
    }

    fn begin_frame<E: MapleEndpoint, M: MapleMemory>(
        &mut self,
        host: &mut MapleHost,
        endpoint: &mut E,
        memory: &mut M,
        irq: &mut Interrupts,
        clock: MapleClock,
        frame: FrameStart,
    ) -> MapleStepOutcome {
        let mut tx = [0u32; MAX_FRAME_WORDS];
        let count = usize::try_from(frame.words)
            .unwrap_or(MAX_FRAME_WORDS)
            .min(MAX_FRAME_WORDS);
        for (index, slot) in tx.iter_mut().take(count).enumerate() {
            let offset = u32::try_from(index).unwrap_or(0).wrapping_mul(4);
            *slot = memory.read_word(frame.address.wrapping_add(offset));
        }
        self.phase = ContinuationPhase::AwaitingReply;
        self.port = frame.port;
        self.has_reply_addr = frame.reply.is_some();
        self.reply_addr = frame.reply.unwrap_or(0);
        self.received_words = 0;
        self.deadline = clock.now.saturating_add(clock.timeout_ticks);
        self.retry_at = None;
        endpoint.submit_frame(frame.port, &tx[..count], clock.now);
        self.poll_active_reply(host, endpoint, memory, irq, clock)
    }

    fn poll_active_reply<E: MapleEndpoint, M: MapleMemory>(
        &mut self,
        host: &mut MapleHost,
        endpoint: &mut E,
        memory: &mut M,
        irq: &mut Interrupts,
        clock: MapleClock,
    ) -> MapleStepOutcome {
        let now = clock.now;
        let port = self.port;
        if now >= self.deadline {
            endpoint.on_timeout(port, now);
            self.finish_status_word(host, memory, irq, NO_RESPONSE);
            return MapleStepOutcome::TimedOut { port };
        }
        if self.retry_at.is_some_and(|retry| now < retry) {
            return MapleStepOutcome::Pending {
                port,
                retry_at: self.retry_at,
                deadline: self.deadline,
            };
        }
        let mut rx = [0u32; MAX_FRAME_WORDS];
        match endpoint.poll_reply(port, now, &mut rx) {
            MapleReplyPoll::Pending { retry_at } => {
                self.handle_pending(host, endpoint, memory, irq, now, retry_at)
            }
            MapleReplyPoll::Silent => self.handle_silent(host, endpoint, memory, irq, now),
            MapleReplyPoll::ParityError => {
                self.finish_status_word(host, memory, irq, PARITY_ERROR);
                MapleStepOutcome::ParityError { port }
            }
            MapleReplyPoll::Chunk { words, is_final } => {
                let count = words.min(rx.len());
                self.handle_chunk(
                    host,
                    endpoint,
                    memory,
                    irq,
                    ChunkReply {
                        clock,
                        words: &rx[..count],
                        is_final,
                    },
                )
            }
        }
    }

    fn handle_pending<E: MapleEndpoint, M: MapleMemory>(
        &mut self,
        host: &mut MapleHost,
        endpoint: &mut E,
        memory: &mut M,
        irq: &mut Interrupts,
        now: u64,
        retry_at: Option<u64>,
    ) -> MapleStepOutcome {
        let port = self.port;
        if now >= self.deadline {
            endpoint.on_timeout(port, now);
            self.finish_status_word(host, memory, irq, NO_RESPONSE);
            MapleStepOutcome::TimedOut { port }
        } else {
            self.retry_at = retry_at;
            MapleStepOutcome::Pending {
                port,
                retry_at,
                deadline: self.deadline,
            }
        }
    }

    fn handle_silent<E: MapleEndpoint, M: MapleMemory>(
        &mut self,
        host: &mut MapleHost,
        endpoint: &mut E,
        memory: &mut M,
        irq: &mut Interrupts,
        now: u64,
    ) -> MapleStepOutcome {
        let port = self.port;
        if now >= self.deadline {
            endpoint.on_timeout(port, now);
            self.finish_status_word(host, memory, irq, NO_RESPONSE);
            MapleStepOutcome::TimedOut { port }
        } else {
            self.phase = ContinuationPhase::WaitingSilence;
            self.retry_at = Some(self.deadline);
            MapleStepOutcome::Pending {
                port,
                retry_at: Some(self.deadline),
                deadline: self.deadline,
            }
        }
    }

    fn handle_chunk<E: MapleEndpoint, M: MapleMemory>(
        &mut self,
        host: &mut MapleHost,
        endpoint: &mut E,
        memory: &mut M,
        irq: &mut Interrupts,
        reply: ChunkReply<'_>,
    ) -> MapleStepOutcome {
        let port = self.port;
        let now = reply.clock.now;
        if now >= self.deadline {
            endpoint.on_timeout(port, now);
            self.finish_status_word(host, memory, irq, NO_RESPONSE);
            return MapleStepOutcome::TimedOut { port };
        }
        if reply.words.is_empty() && !reply.is_final {
            return self.handle_pending(host, endpoint, memory, irq, now, None);
        }
        if reply.words.is_empty() && self.received_words == 0 {
            return self.handle_silent(host, endpoint, memory, irq, now);
        }
        let mut written = 0u16;
        for &word in reply.words {
            if self.received_words >= MAX_FRAME_WORDS_U16 {
                break;
            }
            let byte_offset = u32::from(self.received_words).wrapping_mul(4);
            let word_addr = self.reply_addr.wrapping_add(byte_offset);
            if self.has_reply_addr && host.permits_address(word_addr) {
                memory.write_word(word_addr, word);
            }
            self.received_words += 1;
            written += 1;
        }
        if reply.is_final {
            let total_words = self.received_words;
            self.reset();
            host.done(irq);
            MapleStepOutcome::Completed { port, total_words }
        } else {
            self.deadline = now.saturating_add(reply.clock.timeout_ticks);
            self.retry_at = Some(now);
            MapleStepOutcome::ChunkReceived {
                port,
                chunk_words: written,
                total_words: self.received_words,
                deadline: self.deadline,
            }
        }
    }

    fn finish_status_word<M: MapleMemory>(
        &mut self,
        host: &mut MapleHost,
        memory: &mut M,
        irq: &mut Interrupts,
        word: u32,
    ) {
        if self.has_reply_addr && host.permits_address(self.reply_addr) {
            memory.write_word(self.reply_addr, word);
        }
        self.reset();
        host.done(irq);
    }
}

const fn widen_u32(value: u32) -> u64 {
    let [b0, b1, b2, b3] = value.to_le_bytes();
    u64::from_le_bytes([b0, b1, b2, b3, 0, 0, 0, 0])
}
