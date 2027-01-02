// SPDX-License-Identifier: MPL-2.0
//! Sega `315-6146` MIE (Maple Interface Engine): the Z80 view of its memory and
//! I/O registers, the Maple transfer engine and its 32-byte buffer, the JVS
//! UART, GPIO (`93C46` ×8 EEPROM, `SW1` straps, Test and Service), the 7-level
//! IM 2 interrupt controller, and the controller unit that runs a program on
//! `top-z80` (`README.md` §§2, 3, 6; `plan.md` §§2.4, 5 M2).
//!
//! # Register / memory map (Z80 view)
//!
//! ```text
//! Space   Range / Port   Access   Function
//! Mem     0000..=07FF    R        2 KiB internal program ROM
//! Mem     0800..=6FFF    R        Reads FF
//! Mem     7000..=7002    R/W      Maple control / status, one 24-bit LE word
//! Mem     7003           R/W      Words left in the transfer, minus one
//! Mem     7004..=7023    R/W      32-byte (8 × u32 LE) Maple buffer
//! Mem     7024..=703F    R        Reads 00
//! Mem     7040..=77FF    -        Images of 7000..=703F
//! Mem     7800..=7FFF    R/W      2 KiB internal SRAM
//! Mem     8000..=FFFF    R/W      Optional 32 KiB external RAM (FF if absent)
//!
//! I/O     00..=07        R/W      GPIO ports 0..=7
//!                                 Port 3 out: bit 4 = 93C46 DI, 5 = CS, 6 = SK
//!                                 Port 5 in:  bit 0 = SW1:1, 1..=3 = SW1:2..=4,
//!                                             4 = /TEST, 5 = /SERVICE,
//!                                             6 = second /SERVICE, 7 = 93C46 DO
//! I/O     08             R/W      GPIO direction, one bit per port (1 = input)
//! I/O     0F             R/W      ADC channel select (W) / 8-bit sample (R)
//! I/O     10             R/W      UART receive (R) / transmit (W) data
//! I/O     12             R/W      Serial destination latch
//! I/O     13             R/W      UART line control (bit 7 = divisor access)
//! I/O     15             R        UART line status (0 readable, 5 writable, 6 sent)
//! I/O     30             R/W      Interrupt enable (bits 0..=6)
//! I/O     50             R/W      Interrupt level of the Maple engine
//! I/O     70             R/W      Interrupt pending
//! I/O     90             R/W      RS-485 driver enable (bit 0)
//! I/O     91             R        JVS cable sense (0 = no device, 1 = addressed)
//! ```
//!
//! Bits of the word at `7000`:
//!
//! ```text
//! 000001 TXB    start a reply            001000 RXB   receiving
//! 000002 CTXB   continue a reply         002000 RFB   receive done
//! 000004 ENDP   end pattern: last part   004000 TFB   transmit done
//! 000100 EMP    transmit buffer empty    008000 HRES  reset pattern received
//! 000200 PERR   parity error             000800 BFOV  buffer overflow
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Interrupt acknowledge.** The lowest enabled pending level `n` supplies
//!    the IM 2 vector byte `F2 + 2 * n`, and the acknowledge cycle clears its
//!    pending bit. A write to `70` stores the byte: it is not a
//!    write-1-to-clear register (`single-source`, `[I 264-295]`).
//! 2. **Only the Maple engine requests an interrupt.** It raises the level in
//!    `50` when a receive or a reset pattern completes. The end of a transmit
//!    sets status bits and requests nothing. Reset leaves `FF` in `50`, which
//!    selects no level. No reference names a source for the other levels, so
//!    none is connected (`single-source`, `[I 129-179]`, `U-5863`).
//! 3. **A reply longer than the buffer.** Software writes the whole length to
//!    `7003`, fills the buffer and sets `TXB`. Each part takes at most eight
//!    words and leaves `7003` lower by that amount. A part sent without `ENDP`
//!    drops `CTXB` and sets `EMP`; the next rising edge of `CTXB` sends the
//!    next one. Only a rising edge of `TXB` or `CTXB` starts a part
//!    (`single-source`, `[I 129-179]`). Every part, receive and reset takes a
//!    provisional `20 µs` (`10,584,000` Arcade ticks, `U-5860`). The host has
//!    each part when it has crossed the wire, before the program sends the next
//!    one. This matters for its timeout: the program of `virnba` needs about
//!    `390 µs` for the 23 words of an I/O board name, and the game waits
//!    `300 µs` for an answer (`observed`).
//! 4. **The buffer holds eight words of a request.** What the part does with a
//!    longer one is not known. This model keeps the first eight and sets `BFOV`
//!    (`U-5863`).
//! 5. **A reply always runs to its end.** The deadline belongs to the host: the
//!    MIE has no register that reports a Maple timeout. So a request or a reset
//!    pattern can arrive while `TXB` is set. The Sega program waits for `EMP`
//!    and `TFB` with no time limit (`02F5`, `0317`, `0327`, `037B`, `040B`), so
//!    the part must still set them (`observed`). In this model it finishes the
//!    reply, all parts included, and the reply reaches no one. The wire carries
//!    one frame at a time, so the part misses the request and the host sends it
//!    again. A reset pattern sets `HRES` at once and requests its interrupt when
//!    the reply ends. `TFB` stays set until the next reply starts (`choice`,
//!    `U-5863`).
//! 6. **Direction covers a whole GPIO port.** A port set to output shows its
//!    latch to the Z80 and drives the pins. The latch also reaches the pins at
//!    the moment the port changes to output. Reset makes every port an input,
//!    and a port with nothing connected reads `FF` (`single-source`,
//!    `[I 183-215]`).
//! 7. **Driver enable frames the JVS packet.** The falling edge of `90` bit 0
//!    ends the request. While `13` bit 7 is set, port `10` is the divisor
//!    latch: it reads `00` and moves no JVS data (`single-source`,
//!    `[I 332-381]`).
//! 8. **Each serial byte takes its time.** The line runs at 115,200 bit/s, so a
//!    byte takes `86.8 µs` in both directions. Status bit 5 is set when the last
//!    byte written has gone to the shift register, and bit 6 when it has left.
//!    Software waits for bit 6 before it drops the driver. A received byte is
//!    readable when it has arrived, before the rest of the packet. A program
//!    that a game uploads (`virnba`) gives up if the first byte of an answer
//!    does not come in about `1.6 ms`, and the name of an I/O board takes more
//!    than `5 ms` to arrive whole (`observed`). The answer starts after the
//!    last byte of the request or the falling edge, whichever is later
//!    (`choice`, `U-5861`). MAME has no time on this line (`[I 332-381]`).
//! 9. **Side-effect-free inspection.** [`MieBus::peek_mem`] and
//!    [`MieBus::peek_io`] never pop the UART, move an EEPROM pin or acknowledge
//!    an interrupt.
//! 10. **External RAM belongs to the board.** The NAOMI motherboard has two
//!     `62256` parts: the battery SRAM of the SH-4 and one for this part. The
//!     Sega program (SHA-1 `864d14d58732dd4e2ee538ccc71fa8df7013ba06`) needs the
//!     second one. It tests `8000-FFFF` and writes the result to `F000`. Its
//!     stack starts at `FFFF`. The host can upload a program, which starts at
//!     `8010`. Without the RAM the upload is lost, and the Z80 executes `FF`
//!     (`RST 38h`) and never answers (`single-source` for the population,
//!     `[I 29-73]`, `naomi.cpp:41-74,118-150`. A run of the program shows the
//!     rest).
//!
//! # Known unknowns
//!
//! - `U-5860` — Z80-equivalent clock (`12.76-13.50 MHz` measured, `16 MHz` for
//!   boot compatibility), instruction timings and Maple transfer delays.
//! - `U-5861` — JVS address sense and serial turnaround timing.
//! - `U-5863` — Requests longer than the buffer, the other interrupt levels,
//!   what clears the reset flag, and what a request or a reset pattern does to
//!   the reply on the wire.
//!
//! # References
//!
//! - `docs/research/naomi/README.md` §§2, 3, 6 (`MIE processor view`).
//! - `docs/research/naomi/plan.md` §§2.4, 5 M2.
//! - `[I]` MAME `163c0f30944484b8689670514e2d4e06ffbf1f40`:
//!   `src/mame/sega/mie.cpp:29-73,108-179,183-215,243-295,317-381`,
//!   `src/mame/sega/mie.h:98-112`,
//!   `src/mame/sega/naomi.cpp:41-74,118-150,1590-1614,3033-3054`,
//!   `src/devices/machine/jvshost.cpp:106-114` (`single-source`). Flycast
//!   replaces the MIE with a high-level reply builder, so it confirms none of
//!   these registers or pins.

use crate::{
    io::{
        ANALOG_CENTER, BoardEeprom, CABINET_SERVICE, CABINET_TEST, GRID_HZ,
        MIE_GPIO5_MONITOR_31KHZ_BIT, MIE_GPIO5_SERVICE_N_BIT, MIE_GPIO5_SERVICE2_N_BIT,
        MIE_GPIO5_TEST_N_BIT,
    },
    jvs::{
        JVS_DEFAULT_TIMEOUT_TICKS, JVS_TICKS_PER_BYTE, JvsBus, JvsBusExchange, JvsBusState,
        JvsSenseLevel,
    },
    memory::SW1_VALID_MASK,
};
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU32;
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, RecordPhase,
    SampleAt, Stop, Timing, Transaction,
};
use top_eeprom_93c46::{Eeprom93c46, Organization, State as Eeprom93c46State};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};
use top_time::DomainId;
pub use top_z80::Z80State;
use top_z80::{Registers, Silicon, Z80, Z80Config, Z80Inputs};

/// Internal MIE program ROM range (`2 KiB`, read-only).
pub const MIE_ROM_BASE: u16 = 0x0000;
pub const MIE_ROM_END: u16 = 0x07FF;
pub const MIE_ROM_BYTES: usize = 2048;

/// Maple engine block (`0x7000..=0x703F`) and its images up to `0x77FF`.
pub const MIE_MAPLE_BASE: u16 = 0x7000;
pub const MIE_MAPLE_END: u16 = 0x77FF;
const MIE_MAPLE_BLOCK_MASK: u16 = 0x003F;
/// First byte of the 24-bit little-endian control / status word.
pub const MIE_MAPLE_CONTROL_ADDR: u16 = 0x7000;
/// Words left in the transfer, minus one.
pub const MIE_MAPLE_LENGTH_ADDR: u16 = 0x7003;

/// 32-byte (`8 × u32` LE) Maple buffer (`0x7004..=0x7023`).
pub const MIE_STAGING_BASE: u16 = 0x7004;
pub const MIE_STAGING_END: u16 = 0x7023;
pub const MIE_STAGING_BYTES: usize = 32;
pub const MIE_STAGING_WORDS: usize = 8;

/// Internal 2 KiB SRAM (`0x7800..=0x7FFF`) and optional 32 KiB external RAM (`0x8000..=0xFFFF`).
pub const MIE_IRAM_BASE: u16 = 0x7800;
pub const MIE_IRAM_END: u16 = 0x7FFF;
pub const MIE_IRAM_BYTES: usize = 2048;
pub const MIE_ERAM_BASE: u16 = 0x8000;
pub const MIE_ERAM_END: u16 = 0xFFFF;
pub const MIE_ERAM_BYTES: usize = 32_768;

/// Canonical `top-state` memory block IDs for MIE volatile SRAM (`plan.md` §4 `[8, 0, 3, 0]`).
pub const MIE_IRAM_MEM_ID: MemId = MemId {
    path: [8, 0, 3, 0],
    key: 1,
};
pub const MIE_ERAM_MEM_ID: MemId = MemId {
    path: [8, 0, 3, 0],
    key: 2,
};

/// Start a reply (rising edge).
pub const MAPLE_CTRL_TXB: u32 = 0x00_0001;
/// Continue a reply sent in parts (rising edge).
pub const MAPLE_CTRL_CTXB: u32 = 0x00_0002;
/// Add the end pattern: this part is the last one.
pub const MAPLE_CTRL_ENDP: u32 = 0x00_0004;
/// The transmit buffer is empty.
pub const MAPLE_CTRL_EMP: u32 = 0x00_0100;
/// Parity error. This model has no parity error to report.
pub const MAPLE_CTRL_PERR: u32 = 0x00_0200;
/// The buffer overflowed.
pub const MAPLE_CTRL_BFOV: u32 = 0x00_0800;
/// The flags that a new request and a reset pattern both clear: they describe
/// the receive that came before.
const MAPLE_CTRL_LAST_RECEIVE: u32 = MAPLE_CTRL_RFB | MAPLE_CTRL_BFOV;
/// A receive is in progress.
pub const MAPLE_CTRL_RXB: u32 = 0x00_1000;
/// The receive is done.
pub const MAPLE_CTRL_RFB: u32 = 0x00_2000;
/// The transmit is done.
pub const MAPLE_CTRL_TFB: u32 = 0x00_4000;
/// The host sent the reset pattern.
pub const MAPLE_CTRL_HRES: u32 = 0x00_8000;
const MAPLE_CTRL_WORD_MASK: u32 = 0xFF_FFFF;

/// MIE Z80 I/O port addresses (`README.md` §6).
pub const MIE_PORT_GPIO_BASE: u8 = 0x00;
pub const MIE_PORT_GPIO_EEPROM: u8 = 0x03;
pub const MIE_PORT_GPIO_STATUS: u8 = 0x05;
pub const MIE_PORT_GPIO_END: u8 = 0x07;
pub const MIE_PORT_GPIO_DIR: u8 = 0x08;
pub const MIE_PORT_ADC: u8 = 0x0F;
pub const MIE_PORT_UART_DATA: u8 = 0x10;
pub const MIE_PORT_UART_DEST: u8 = 0x12;
pub const MIE_PORT_UART_LCR: u8 = 0x13;
pub const MIE_PORT_UART_LSR: u8 = 0x15;
pub const MIE_PORT_IRQ_ENABLE: u8 = 0x30;
pub const MIE_PORT_MAPLE_LEVEL: u8 = 0x50;
pub const MIE_PORT_IRQ_PENDING: u8 = 0x70;
pub const MIE_PORT_JVS_DRIVER: u8 = 0x90;
pub const MIE_PORT_JVS_SENSE: u8 = 0x91;

/// UART line status (`0x15`) bits (`README.md` §6).
pub const UART_LSR_READABLE: u8 = 1 << 0;
pub const UART_LSR_WRITABLE: u8 = 1 << 5;
pub const UART_LSR_SENT: u8 = 1 << 6;
/// UART line control (`0x13`) bit 7 turns the data port into the divisor latch.
pub const UART_LCR_DIVISOR_ACCESS: u8 = 1 << 7;

/// RS-485 driver enable (`0x90` bit 0). Its falling edge ends the request.
pub const JVS_DRIVER_ENABLE_BIT: u8 = 1 << 0;

/// JVS sense register (`0x91`): no device on the cable.
pub const JVS_SENSE_ABSENT_BIT: u8 = 1 << 0;
/// JVS sense register (`0x91`): every device on the cable has an address.
pub const JVS_SENSE_ADDRESSED_BIT: u8 = 1 << 1;
/// JVS sense register (`0x91`) bits that read as one.
pub const JVS_SENSE_FIXED_BITS: u8 = 0x8C;

/// Seven interrupt levels (`0..=6`) with IM 2 even vectors `0xF2..=0xFE`.
pub const MIE_IRQ_LEVELS: u8 = 7;
pub const MIE_IRQ_MASK: u8 = 0x7F;
pub const MIE_IRQ_VECTOR_BASE: u8 = 0xF2;
/// Reset value of the Maple level register, which selects no level.
pub const MIE_IRQ_MAPLE_NONE: u8 = 0xFF;

/// Provisional `16 MHz` MIE Z80-equivalent clock rate (`README.md` §6, `U-5860`).
pub const MIE_Z80_CLOCK_HZ: u64 = 16_000_000;
/// Exact Arcade ticks per `16 MHz` MIE Z80 T-state (`529,200,000,000 / 16,000,000`).
pub const MIE_Z80_TICKS_PER_T: u64 = 33_075;
/// Provisional `20 µs` delay of each Maple receive, reset and reply part
/// (`README.md` §6, `U-5860`).
pub const MIE_MAPLE_XFER_TICKS: u64 = 20 * 529_200;

const _: () = {
    assert!(GRID_HZ == MIE_Z80_CLOCK_HZ * MIE_Z80_TICKS_PER_T);
};

/// UART FIFO capacity.
///
/// `520` bytes holds the worst-case escaped JVS wire frame (`1` sync, `2` node,
/// `2` length, `254 × 2` escaped payload, and `2` escaped checksum = `515` B)
/// without dropping bytes.
pub const MIE_FIFO_CAP: usize = 520;
const MIE_FIFO_CAP_U16: u16 = 520;
/// Longest Maple frame: one header word and 255 payload words.
pub const MIE_MAX_MAPLE_WORDS: usize = 256;
const MIE_MAX_MAPLE_WORDS_U16: u16 = 256;

/// Values of [`MieHardwareState::transfer`].
const TRANSFER_IDLE: u8 = 0;
const TRANSFER_RECEIVE: u8 = 1;
const TRANSFER_TRANSMIT: u8 = 2;
const TRANSFER_RESET: u8 = 3;

/// Configuration of the `315-6146` MIE hardware board wiring.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct MieConfig {
    /// Filter-board `SW1` switches (`bits 0..=3`, bit 0 = `31 kHz` monitor strap).
    #[id(1)]
    pub sw1_bits: u8,
    /// Whether external `32 KiB` RAM (`0x8000..=0xFFFF`) is populated (`README.md` §6).
    #[id(2)]
    pub external_ram: bool,
    /// JVS serial node response timeout budget in Arcade ticks.
    #[id(3)]
    pub jvs_timeout_ticks: u64,
}

impl MieConfig {
    #[must_use]
    pub const fn standard(sw1_bits: u8) -> Self {
        Self {
            sw1_bits,
            external_ram: false,
            jvs_timeout_ticks: JVS_DEFAULT_TIMEOUT_TICKS,
        }
    }

    #[must_use]
    pub const fn with_external_ram(mut self, populated: bool) -> Self {
        self.external_ram = populated;
        self
    }

    /// Validate board straps and the timeout bound.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if undefined `SW1` bits are set or
    /// the timeout budget is zero.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.sw1_bits & !SW1_VALID_MASK != 0 || self.jvs_timeout_ticks == 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Errors produced when constructing or driving [`MieHardware`] / [`MieController`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MieError {
    /// Program ROM length exceeds `2 KiB` (`MIE_ROM_BYTES`).
    RomTooLarge,
    /// Invalid [`MieConfig`] parameters.
    InvalidConfig,
    /// Maple frame is empty or exceeds [`MIE_MAX_MAPLE_WORDS`].
    InvalidMapleLength,
}

/// Status of the current Maple transaction as the host end of the wire sees it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MieMapleStatus {
    Idle,
    Pending,
    ReplyReady { words: usize },
}

/// Fixed-capacity byte FIFO used for MIE UART RX/TX and JVS reply staging.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct ByteFifo {
    #[id(1)]
    data: [u8; MIE_FIFO_CAP],
    #[id(2)]
    head: u16,
    #[id(3)]
    len: u16,
    #[id(4)]
    overflow_count: u32,
}

impl ByteFifo {
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            data: [0; MIE_FIFO_CAP],
            head: 0,
            len: 0,
            overflow_count: 0,
        }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[must_use]
    pub const fn is_full(&self) -> bool {
        self.len >= MIE_FIFO_CAP_U16
    }

    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    #[must_use]
    pub const fn overflow_count(&self) -> u32 {
        self.overflow_count
    }

    pub fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    pub fn push(&mut self, byte: u8) -> bool {
        if self.is_full() {
            self.overflow_count = self.overflow_count.saturating_add(1);
            return false;
        }
        let tail = (usize::from(self.head) + usize::from(self.len)) % MIE_FIFO_CAP;
        self.data[tail] = byte;
        self.len += 1;
        true
    }

    pub fn pop(&mut self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        let byte = self.data[usize::from(self.head)];
        self.head = u16::try_from((usize::from(self.head) + 1) % MIE_FIFO_CAP).unwrap_or(0);
        self.len -= 1;
        Some(byte)
    }

    #[must_use]
    pub fn peek(&self) -> Option<u8> {
        if self.len == 0 {
            None
        } else {
            Some(self.data[usize::from(self.head)])
        }
    }

    pub fn drain_to_vec(&mut self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.len());
        while let Some(byte) = self.pop() {
            out.push(byte);
        }
        out
    }

    /// Validate ring indices before state restore.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `head >= MIE_FIFO_CAP` or
    /// `len > MIE_FIFO_CAP`.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.head >= MIE_FIFO_CAP_U16 || self.len > MIE_FIFO_CAP_U16 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Pure bus interface exposed by the `315-6146` MIE hardware to its Z80 core
/// (or to synthetic register/bus verification harnesses).
pub trait MieBus {
    fn read_mem(&mut self, addr: u16) -> u8;
    fn write_mem(&mut self, addr: u16, value: u8);
    fn read_io(&mut self, port: u8) -> u8;
    fn write_io(&mut self, port: u8, value: u8);
    fn irq_asserted(&self) -> bool;
    fn ack_irq_vector(&mut self) -> u8;
    fn peek_mem(&self, addr: u16) -> u8;
    fn peek_io(&self, port: u8) -> u8;
}

/// Serializable POD state of the `315-6146` MIE hardware registers, FIFOs,
/// Maple transfer buffers, `93C46` EEPROM and attached [`JvsBus`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct MieHardwareState {
    #[id(1)]
    pub config: MieConfig,
    #[id(2)]
    pub now: u64,
    /// Control / status word at `0x7000..=0x7002`.
    #[id(3)]
    pub control: u32,
    /// Length register at `0x7003`.
    #[id(4)]
    pub length_m1: u8,
    #[id(5)]
    pub staging: [u8; MIE_STAGING_BYTES],
    /// Operation of the Maple engine that ends at `transfer_done_at`.
    #[id(6)]
    pub transfer: u8,
    #[id(7)]
    pub transfer_done_at: Option<u64>,
    /// Words of the reply part on the wire.
    #[id(8)]
    pub part_words: u8,
    /// Whether that part carries the end pattern.
    #[id(9)]
    pub part_is_last: bool,
    /// The host waits for the reply to a request that the MIE has received or
    /// is receiving.
    #[id(10)]
    pub request_open: bool,
    #[id(11)]
    pub reply_words: [u32; MIE_MAX_MAPLE_WORDS],
    #[id(12)]
    pub reply_len: u16,
    #[id(13)]
    pub reply_ready: bool,
    #[id(14)]
    pub gpio_out: [u8; 8],
    #[id(15)]
    pub gpio_in: [u8; 8],
    #[id(16)]
    pub gpio_dir: u8,
    #[id(17)]
    pub adc_channel: u8,
    #[id(18)]
    pub adc_values: [u16; 8],
    #[id(19)]
    pub cabinet_switches: u8,
    #[id(20)]
    pub uart_in: ByteFifo,
    #[id(21)]
    pub uart_out: ByteFifo,
    #[id(22)]
    pub uart_dest: u8,
    #[id(23)]
    pub uart_lcr: u8,
    #[id(24)]
    pub jvs_driver: u8,
    /// Bytes of the answer that have not arrived yet.
    #[id(25)]
    pub jvs_pending_reply: ByteFifo,
    /// Arrival of the next of them.
    #[id(26)]
    pub jvs_reply_at: Option<u64>,
    #[id(27)]
    pub irq_enable: u8,
    #[id(28)]
    pub maple_irq_level: u8,
    #[id(29)]
    pub irq_pending: u8,
    #[id(30)]
    pub eeprom: Eeprom93c46State,
    #[id(31)]
    pub jvs_bus: JvsBusState,
    /// When the last byte written to the transmitter has left it.
    #[id(32)]
    pub uart_sent_at: u64,
}

impl MieHardwareState {
    #[must_use]
    pub const fn reset_state(config: MieConfig, jvs_bus: JvsBusState) -> Self {
        Self {
            config,
            now: 0,
            control: 0,
            length_m1: 0,
            staging: [0; MIE_STAGING_BYTES],
            transfer: TRANSFER_IDLE,
            transfer_done_at: None,
            part_words: 0,
            part_is_last: false,
            request_open: false,
            reply_words: [0; MIE_MAX_MAPLE_WORDS],
            reply_len: 0,
            reply_ready: false,
            gpio_out: [0; 8],
            gpio_in: [0xFF; 8],
            gpio_dir: 0xFF,
            adc_channel: 0,
            adc_values: [ANALOG_CENTER; 8],
            cabinet_switches: 0,
            uart_in: ByteFifo::empty(),
            uart_out: ByteFifo::empty(),
            uart_dest: 0,
            uart_lcr: 0,
            jvs_driver: 0,
            jvs_pending_reply: ByteFifo::empty(),
            jvs_reply_at: None,
            irq_enable: 0,
            maple_irq_level: MIE_IRQ_MAPLE_NONE,
            irq_pending: 0,
            eeprom: Eeprom93c46State::reset(Organization::X8),
            jvs_bus,
            uart_sent_at: 0,
        }
    }

    /// Validate all MIE hardware register, FIFO, EEPROM and JVS bus invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any register or sub-device state
    /// violates hardware bounds.
    pub fn validate(&self) -> Result<(), StateError> {
        self.config.validate()?;
        if self.control & !MAPLE_CTRL_WORD_MASK != 0
            || self.transfer > TRANSFER_RESET
            || (self.transfer == TRANSFER_IDLE) != self.transfer_done_at.is_none()
            || usize::from(self.part_words) > MIE_STAGING_WORDS
            || self.reply_len > MIE_MAX_MAPLE_WORDS_U16
            || (self.reply_ready && self.reply_len == 0)
            || self.adc_channel >= 8
            || self.jvs_reply_at.is_none() != self.jvs_pending_reply.is_empty()
        {
            return Err(StateError::InvalidScalar);
        }
        self.uart_in.validate()?;
        self.uart_out.validate()?;
        self.jvs_pending_reply.validate()?;
        Eeprom93c46::validate(&self.eeprom, &Organization::X8)?;
        self.jvs_bus.validate()
    }
}

/// Time of `bytes` on the JVS line.
fn line_ticks(bytes: usize) -> u64 {
    u64::try_from(bytes)
        .unwrap_or(u64::MAX)
        .saturating_mul(JVS_TICKS_PER_BYTE)
}

/// Complete Sega `315-6146` MIE hardware register, memory, FIFO, GPIO/EEPROM,
/// IRQ and Maple-to-JVS bridge model.
pub struct MieHardware {
    rom: Box<[u8]>,
    internal_ram: MemBlock,
    external_ram: Option<MemBlock>,
    eeprom: BoardEeprom,
    jvs_bus: JvsBus,
    state: MieHardwareState,
    last_jvs_exchange: Option<JvsBusExchange>,
}

impl MieHardware {
    /// Construct a `315-6146` MIE hardware unit from an original `<= 2 KiB`
    /// controller program, `93C46` EEPROM and attached [`JvsBus`].
    ///
    /// Unused bytes in the 2 KiB internal ROM window are filled with `0xFF`.
    ///
    /// # Errors
    /// Returns [`MieError::InvalidConfig`] if `config` fails validation, or
    /// [`MieError::RomTooLarge`] if `program_rom.len() > MIE_ROM_BYTES`.
    pub fn new(
        config: MieConfig,
        program_rom: &[u8],
        eeprom: BoardEeprom,
        jvs_bus: JvsBus,
    ) -> Result<Self, MieError> {
        if config.validate().is_err() {
            return Err(MieError::InvalidConfig);
        }
        if program_rom.len() > MIE_ROM_BYTES {
            return Err(MieError::RomTooLarge);
        }
        let mut rom = vec![0xFFu8; MIE_ROM_BYTES].into_boxed_slice();
        rom[..program_rom.len()].copy_from_slice(program_rom);

        let mut state = MieHardwareState::reset_state(config, jvs_bus.save_state());
        state.eeprom = eeprom.save_state();

        let internal_ram = MemBlock::new(MIE_IRAM_MEM_ID, MemClass::Volatile, MIE_IRAM_BYTES);
        let external_ram = if config.external_ram {
            Some(MemBlock::new(
                MIE_ERAM_MEM_ID,
                MemClass::Volatile,
                MIE_ERAM_BYTES,
            ))
        } else {
            None
        };

        Ok(Self {
            rom,
            internal_ram,
            external_ram,
            eeprom,
            jvs_bus,
            state,
            last_jvs_exchange: None,
        })
    }

    #[must_use]
    pub const fn config(&self) -> MieConfig {
        self.state.config
    }

    #[must_use]
    pub const fn now(&self) -> u64 {
        self.state.now
    }

    #[must_use]
    pub const fn eeprom(&self) -> &BoardEeprom {
        &self.eeprom
    }

    #[must_use]
    pub const fn jvs_bus(&self) -> &JvsBus {
        &self.jvs_bus
    }

    pub const fn jvs_bus_mut(&mut self) -> &mut JvsBus {
        &mut self.jvs_bus
    }

    #[must_use]
    pub fn internal_ram(&self) -> &[u8] {
        self.internal_ram.bytes()
    }

    #[must_use]
    pub fn external_ram(&self) -> Option<&[u8]> {
        self.external_ram.as_ref().map(MemBlock::bytes)
    }

    #[must_use]
    pub const fn last_jvs_exchange(&self) -> Option<&JvsBusExchange> {
        self.last_jvs_exchange.as_ref()
    }

    /// Arrival of the next byte of a JVS answer.
    #[must_use]
    pub const fn pending_jvs_delivery_at(&self) -> Option<u64> {
        self.state.jvs_reply_at
    }

    /// Update cabinet Test/Service switch levels sampled on MIE GPIO 5 bits 4/5
    /// and optional 8-channel ADC analog inputs sampled on port `0x0F`.
    pub fn set_cabinet_signals(&mut self, cabinet_switches: u8, adc_values: [u16; 8]) {
        self.state.cabinet_switches = cabinet_switches;
        self.state.adc_values = adc_values;
    }

    /// Update external GPIO input pin levels for ports `0..=7`.
    pub fn set_gpio_input(&mut self, port: usize, value: u8) {
        if port < 8 {
            self.state.gpio_in[port] = value;
        }
    }

    /// Raise one of the seven MIE hardware interrupt sources (`0..=6`).
    pub fn raise_irq(&mut self, level: u8) {
        if level < MIE_IRQ_LEVELS {
            self.state.irq_pending |= 1u8 << level;
        }
    }

    /// Reset controller register latches, FIFOs and in-flight Maple transfers
    /// while preserving ROM, EEPROM contents and JVS node topology.
    pub fn reset_controller(&mut self) {
        let now = self.state.now;
        let cfg = self.state.config;
        let switches = self.state.cabinet_switches;
        let adc = self.state.adc_values;
        let gpio_in = self.state.gpio_in;
        self.jvs_bus.reset_all_links();
        let mut next = MieHardwareState::reset_state(cfg, self.jvs_bus.save_state());
        next.now = now;
        next.cabinet_switches = switches;
        next.adc_values = adc;
        next.gpio_in = gpio_in;
        next.eeprom = self.eeprom.save_state();
        self.state = next;
        self.last_jvs_exchange = None;
    }

    /// The host puts a request frame on the Maple wire at `now`.
    ///
    /// The first eight words reach the buffer and the receive completes
    /// [`MIE_MAPLE_XFER_TICKS`] later. While a reply is on the wire the part
    /// misses the request, and the host does not get that reply.
    ///
    /// # Errors
    /// Returns [`MieError::InvalidMapleLength`] if `words` is empty or exceeds
    /// [`MIE_MAX_MAPLE_WORDS`].
    pub fn host_submit_maple(&mut self, now: u64, words: &[u32]) -> Result<(), MieError> {
        if words.is_empty() || words.len() > MIE_MAX_MAPLE_WORDS {
            return Err(MieError::InvalidMapleLength);
        }
        self.advance(now);
        if self.reply_on_the_wire() {
            self.state.request_open = false;
            return Ok(());
        }

        for (slot, word) in self.state.staging.chunks_exact_mut(4).zip(words) {
            slot.copy_from_slice(&word.to_le_bytes());
        }
        self.state.length_m1 = u8::try_from(words.len() - 1).unwrap_or(u8::MAX);
        self.state.control &= !(MAPLE_CTRL_HRES | MAPLE_CTRL_LAST_RECEIVE);
        self.state.control |= MAPLE_CTRL_RXB;
        if words.len() > MIE_STAGING_WORDS {
            self.state.control |= MAPLE_CTRL_BFOV;
        }
        self.drop_reply();
        self.state.request_open = true;
        self.start_transfer(TRANSFER_RECEIVE);
        Ok(())
    }

    /// The host puts the reset pattern on the Maple wire at `now`. It abandons
    /// a receive in progress. A reply on the wire runs to its end first, and
    /// does not reach the host.
    pub fn host_maple_reset(&mut self, now: u64) {
        self.advance(now);
        self.state.control |= MAPLE_CTRL_HRES;
        self.state.request_open = false;
        if self.reply_on_the_wire() {
            return;
        }
        self.state.control &= !(MAPLE_CTRL_RXB | MAPLE_CTRL_LAST_RECEIVE);
        self.drop_reply();
        self.start_transfer(TRANSFER_RESET);
    }

    /// Whether a reply has started and its last part has not ended. `TXB` stays
    /// set between the parts.
    const fn reply_on_the_wire(&self) -> bool {
        self.state.control & MAPLE_CTRL_TXB != 0 || self.state.transfer == TRANSFER_TRANSMIT
    }

    /// Status of the active Maple transaction at the host end of the wire.
    #[must_use]
    pub fn host_maple_status(&self) -> MieMapleStatus {
        if self.state.reply_ready {
            MieMapleStatus::ReplyReady {
                words: usize::from(self.state.reply_len),
            }
        } else if self.state.request_open {
            MieMapleStatus::Pending
        } else {
            MieMapleStatus::Idle
        }
    }

    /// Earliest tick at which the host can have another part of the reply.
    ///
    /// It is a lower bound that is safe to wait for. A part on the wire ends at
    /// its own deadline. In every other case the software still has to start a
    /// part, and that part takes [`MIE_MAPLE_XFER_TICKS`].
    #[must_use]
    pub fn earliest_reply_at(&self) -> u64 {
        match self.state.transfer_done_at {
            Some(done_at) if self.state.transfer == TRANSFER_TRANSMIT => done_at,
            _ => self.state.now.saturating_add(MIE_MAPLE_XFER_TICKS),
        }
    }

    /// Consume the complete reply, all its parts joined.
    pub fn take_host_maple_reply(&mut self) -> Option<Vec<u32>> {
        if !self.state.reply_ready {
            return None;
        }
        let count = usize::from(self.state.reply_len);
        let reply = self.state.reply_words[..count].to_vec();
        self.drop_reply();
        Some(reply)
    }

    /// Consume the words of the reply that have reached the host, and say
    /// whether they end it. `None` if no part has arrived since the last call.
    pub fn take_host_maple_part(&mut self) -> Option<(Vec<u32>, bool)> {
        if let Some(rest) = self.take_host_maple_reply() {
            return Some((rest, true));
        }
        let arrived = usize::from(self.state.reply_len);
        if !self.state.request_open || arrived == 0 {
            return None;
        }
        let part = self.state.reply_words[..arrived].to_vec();
        // The words of a part on the wire follow the ones that have arrived.
        if self.state.transfer == TRANSFER_TRANSMIT {
            let end = (arrived + usize::from(self.state.part_words)).min(MIE_MAX_MAPLE_WORDS);
            self.state.reply_words.copy_within(arrived..end, 0);
        }
        self.state.reply_len = 0;
        Some((part, false))
    }

    /// Advance all deterministic hardware deadlines (93C46 programming timers,
    /// the bytes of a JVS answer and the Maple transfer) to `now`.
    pub fn advance(&mut self, now: u64) {
        if now > self.state.now {
            self.state.now = now;
        }
        let current = self.state.now;

        self.eeprom.advance(current);

        while let Some(arrival) = self.state.jvs_reply_at.filter(|&at| current >= at) {
            if let Some(byte) = self.state.jvs_pending_reply.pop() {
                let _ = self.state.uart_in.push(byte);
            }
            self.state.jvs_reply_at = (!self.state.jvs_pending_reply.is_empty())
                .then(|| arrival.saturating_add(JVS_TICKS_PER_BYTE));
        }

        if self
            .state
            .transfer_done_at
            .is_some_and(|done_at| current >= done_at)
        {
            self.finish_transfer();
        }
    }

    fn drop_reply(&mut self) {
        self.state.reply_len = 0;
        self.state.reply_ready = false;
    }

    fn start_transfer(&mut self, transfer: u8) {
        self.state.transfer = transfer;
        self.state.transfer_done_at = Some(self.state.now.saturating_add(MIE_MAPLE_XFER_TICKS));
    }

    fn finish_transfer(&mut self) {
        self.state.transfer_done_at = None;
        match core::mem::replace(&mut self.state.transfer, TRANSFER_IDLE) {
            TRANSFER_RECEIVE => {
                self.state.control &= !MAPLE_CTRL_RXB;
                self.state.control |= MAPLE_CTRL_RFB;
                self.raise_irq(self.state.maple_irq_level);
            }
            TRANSFER_TRANSMIT => self.finish_reply_part(),
            TRANSFER_RESET => self.raise_irq(self.state.maple_irq_level),
            _ => {}
        }
    }

    fn finish_reply_part(&mut self) {
        let words = self.state.part_words;
        self.state.length_m1 = self.state.length_m1.wrapping_sub(words);
        self.state.reply_len =
            (self.state.reply_len + u16::from(words)).min(MIE_MAX_MAPLE_WORDS_U16);
        self.state.control |= MAPLE_CTRL_EMP;
        if self.state.part_is_last {
            self.state.control &= !(MAPLE_CTRL_TXB | MAPLE_CTRL_CTXB);
            self.state.control |= MAPLE_CTRL_TFB;
            self.state.reply_ready = self.state.request_open;
            self.state.request_open = false;
            if !self.state.reply_ready {
                self.drop_reply();
            }
            if self.state.control & MAPLE_CTRL_HRES != 0 {
                self.raise_irq(self.state.maple_irq_level);
            }
        } else {
            self.state.control &= !MAPLE_CTRL_CTXB;
        }
    }

    /// Visit all durable (EEPROM) and volatile (internal + optional external RAM)
    /// `MemBlock`s in strictly increasing canonical `MemId` order.
    pub fn visit_blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        self.eeprom.visit_blocks(&mut visit);
        visit(&self.internal_ram);
        if let Some(ext) = &self.external_ram {
            visit(ext);
        }
    }

    /// Mutably visit all `MemBlock`s in canonical `MemId` order.
    pub fn visit_blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        self.eeprom.visit_blocks_mut(&mut visit);
        visit(&mut self.internal_ram);
        if let Some(ext) = &mut self.external_ram {
            visit(ext);
        }
    }

    #[must_use]
    pub fn save_state(&self) -> MieHardwareState {
        let mut snap = self.state;
        snap.eeprom = self.eeprom.save_state();
        snap.jvs_bus = self.jvs_bus.save_state();
        snap
    }

    /// Validate and restore hardware scalar state without mutating on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` fails validation or
    /// was taken with other straps or another RAM population.
    pub fn load_state(&mut self, state: &MieHardwareState) -> Result<(), StateError> {
        state.validate()?;
        if state.config != self.state.config {
            return Err(StateError::InvalidScalar);
        }
        self.eeprom.load_state(&state.eeprom)?;
        self.jvs_bus.load_state(state.jvs_bus)?;
        self.state = *state;
        self.last_jvs_exchange = None;
        Ok(())
    }

    fn write_maple_block(&mut self, addr: u16, value: u8) {
        match MIE_MAPLE_BASE | (addr & MIE_MAPLE_BLOCK_MASK) {
            reg @ MIE_MAPLE_CONTROL_ADDR..MIE_MAPLE_LENGTH_ADDR => {
                self.write_maple_control(reg - MIE_MAPLE_CONTROL_ADDR, value);
            }
            MIE_MAPLE_LENGTH_ADDR => self.state.length_m1 = value,
            reg @ MIE_STAGING_BASE..=MIE_STAGING_END => {
                self.state.staging[usize::from(reg - MIE_STAGING_BASE)] = value;
            }
            _ => {}
        }
    }

    fn peek_maple_block(&self, addr: u16) -> u8 {
        match MIE_MAPLE_BASE | (addr & MIE_MAPLE_BLOCK_MASK) {
            reg @ MIE_MAPLE_CONTROL_ADDR..MIE_MAPLE_LENGTH_ADDR => {
                self.state.control.to_le_bytes()[usize::from(reg - MIE_MAPLE_CONTROL_ADDR)]
            }
            MIE_MAPLE_LENGTH_ADDR => self.state.length_m1,
            reg @ MIE_STAGING_BASE..=MIE_STAGING_END => {
                self.state.staging[usize::from(reg - MIE_STAGING_BASE)]
            }
            _ => 0x00,
        }
    }

    fn write_maple_control(&mut self, byte: u16, value: u8) {
        let shift = u32::from(byte) * 8;
        let before = self.state.control;
        let after = (before & !(0xFF << shift)) | (u32::from(value) << shift);
        self.state.control = after;
        if after & !before & (MAPLE_CTRL_TXB | MAPLE_CTRL_CTXB) != 0 {
            self.start_reply_part();
        }
    }

    fn start_reply_part(&mut self) {
        if self.state.reply_ready {
            self.drop_reply();
        }
        if self.state.transfer == TRANSFER_RECEIVE {
            // The reply meets the request on the wire, and both are lost.
            self.state.request_open = false;
        }
        let words = (usize::from(self.state.length_m1) + 1).min(MIE_STAGING_WORDS);
        let base = usize::from(self.state.reply_len);
        for (slot, bytes) in self.state.reply_words[base..]
            .iter_mut()
            .zip(self.state.staging.chunks_exact(4).take(words))
        {
            *slot = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        self.state.part_words = u8::try_from(words).unwrap_or(0);
        self.state.part_is_last = self.state.control & MAPLE_CTRL_ENDP != 0;
        self.state.control &=
            !(MAPLE_CTRL_TFB | MAPLE_CTRL_RXB | MAPLE_CTRL_RFB | MAPLE_CTRL_BFOV | MAPLE_CTRL_EMP);
        self.start_transfer(TRANSFER_TRANSMIT);
    }

    fn dispatch_uart_jvs_tx(&mut self) {
        if self.state.uart_out.is_empty() {
            return;
        }
        let wire = self.state.uart_out.drain_to_vec();
        let wire_end = self.state.uart_sent_at.max(self.state.now);
        let exchange = self.jvs_bus.transact_timed(
            wire_end.saturating_sub(line_ticks(wire.len())),
            &wire,
            self.state.config.jvs_timeout_ticks,
        );
        self.state.uart_in.clear();
        self.state.jvs_pending_reply.clear();
        self.state.jvs_reply_at = None;

        if let JvsBusExchange::Reply {
            ref reply_wire,
            complete_at,
            ..
        } = exchange
        {
            for &byte in reply_wire {
                let _ = self.state.jvs_pending_reply.push(byte);
            }
            self.state.jvs_reply_at = reply_wire
                .len()
                .checked_sub(1)
                .map(|rest| complete_at.saturating_sub(line_ticks(rest)));
        }
        self.last_jvs_exchange = Some(exchange);
    }

    fn compose_gpio5(&self) -> u8 {
        let monitor_and_sw1 = self.state.config.sw1_bits & SW1_VALID_MASK;
        let test_inactive = if self.state.cabinet_switches & CABINET_TEST == 0 {
            MIE_GPIO5_TEST_N_BIT
        } else {
            0
        };
        let service_inactive = if self.state.cabinet_switches & CABINET_SERVICE == 0 {
            MIE_GPIO5_SERVICE_N_BIT
        } else {
            0
        };
        let eeprom_do = self.eeprom.read_port();
        let sw1_monitor = if monitor_and_sw1 & 0x01 != 0 {
            MIE_GPIO5_MONITOR_31KHZ_BIT
        } else {
            0
        };
        (monitor_and_sw1 & 0x0E)
            | sw1_monitor
            | test_inactive
            | service_inactive
            | MIE_GPIO5_SERVICE2_N_BIT
            | eeprom_do
    }

    const fn gpio_is_input(&self, port: u8) -> bool {
        self.state.gpio_dir & (1u8 << port) != 0
    }

    /// Put the port 3 latch on the EEPROM pins while the port is an output.
    /// As an input it drives nothing and the pins keep their level.
    fn drive_eeprom_pins(&mut self) {
        if !self.gpio_is_input(MIE_PORT_GPIO_EEPROM) {
            let latch = self.state.gpio_out[usize::from(MIE_PORT_GPIO_EEPROM)];
            self.eeprom.write_port(self.state.now, latch);
        }
    }

    fn compose_uart_lsr(&self) -> u8 {
        let readable = if self.state.uart_in.is_empty() {
            0
        } else {
            UART_LSR_READABLE
        };
        let left = self.state.uart_sent_at.saturating_sub(self.state.now);
        let writable = if left <= JVS_TICKS_PER_BYTE {
            UART_LSR_WRITABLE
        } else {
            0
        };
        let sent = if left == 0 { UART_LSR_SENT } else { 0 };
        readable | writable | sent
    }

    const fn uart_divisor_access(&self) -> bool {
        self.state.uart_lcr & UART_LCR_DIVISOR_ACCESS != 0
    }

    fn compose_jvs_sense(&self) -> u8 {
        JVS_SENSE_FIXED_BITS
            | match self.jvs_bus.sense_level() {
                JvsSenseLevel::Open5V => JVS_SENSE_ABSENT_BIT,
                JvsSenseLevel::Unaddressed2V5 => 0,
                JvsSenseLevel::Addressed0V => JVS_SENSE_ADDRESSED_BIT,
            }
    }

    fn highest_enabled_irq(&self) -> Option<u8> {
        let active = self.state.irq_pending & self.state.irq_enable & MIE_IRQ_MASK;
        if active == 0 {
            None
        } else {
            u8::try_from(active.trailing_zeros()).ok()
        }
    }
}

impl MieBus for MieHardware {
    fn read_mem(&mut self, addr: u16) -> u8 {
        self.peek_mem(addr)
    }

    fn write_mem(&mut self, addr: u16, value: u8) {
        match addr {
            MIE_ROM_BASE..=MIE_ROM_END => {}
            MIE_MAPLE_BASE..=MIE_MAPLE_END => self.write_maple_block(addr, value),
            MIE_IRAM_BASE..=MIE_IRAM_END => {
                let written = self
                    .internal_ram
                    .set(usize::from(addr - MIE_IRAM_BASE), value);
                debug_assert!(written);
            }
            MIE_ERAM_BASE..=MIE_ERAM_END => {
                if let Some(ext) = &mut self.external_ram {
                    let written = ext.set(usize::from(addr - MIE_ERAM_BASE), value);
                    debug_assert!(written);
                }
            }
            _ => {}
        }
    }

    fn read_io(&mut self, port: u8) -> u8 {
        match port {
            MIE_PORT_UART_DATA if !self.uart_divisor_access() => {
                self.state.uart_in.pop().unwrap_or(0x00)
            }
            _ => self.peek_io(port),
        }
    }

    fn write_io(&mut self, port: u8, value: u8) {
        match port {
            MIE_PORT_GPIO_BASE..=MIE_PORT_GPIO_END => {
                self.state.gpio_out[usize::from(port)] = value;
                if port == MIE_PORT_GPIO_EEPROM {
                    self.drive_eeprom_pins();
                }
            }
            MIE_PORT_GPIO_DIR => {
                let was_input = self.gpio_is_input(MIE_PORT_GPIO_EEPROM);
                self.state.gpio_dir = value;
                if was_input {
                    self.drive_eeprom_pins();
                }
            }
            MIE_PORT_ADC => self.state.adc_channel = value & 0x07,
            MIE_PORT_UART_DATA => {
                if !self.uart_divisor_access() && self.state.uart_out.push(value) {
                    self.state.uart_sent_at = self
                        .state
                        .uart_sent_at
                        .max(self.state.now)
                        .saturating_add(JVS_TICKS_PER_BYTE);
                }
            }
            MIE_PORT_UART_DEST => self.state.uart_dest = value,
            MIE_PORT_UART_LCR => self.state.uart_lcr = value,
            MIE_PORT_IRQ_ENABLE => self.state.irq_enable = value,
            MIE_PORT_MAPLE_LEVEL => self.state.maple_irq_level = value,
            MIE_PORT_IRQ_PENDING => self.state.irq_pending = value,
            MIE_PORT_JVS_DRIVER => {
                let falling = self.state.jvs_driver & !value & JVS_DRIVER_ENABLE_BIT != 0;
                self.state.jvs_driver = value;
                if falling {
                    self.dispatch_uart_jvs_tx();
                }
            }
            _ => {}
        }
    }

    fn irq_asserted(&self) -> bool {
        self.highest_enabled_irq().is_some()
    }

    fn ack_irq_vector(&mut self) -> u8 {
        if let Some(level) = self.highest_enabled_irq() {
            self.state.irq_pending &= !(1u8 << level);
            MIE_IRQ_VECTOR_BASE.wrapping_add(level.wrapping_mul(2))
        } else {
            0xFF
        }
    }

    fn peek_mem(&self, addr: u16) -> u8 {
        match addr {
            MIE_ROM_BASE..=MIE_ROM_END => self.rom[usize::from(addr)],
            MIE_MAPLE_BASE..=MIE_MAPLE_END => self.peek_maple_block(addr),
            MIE_IRAM_BASE..=MIE_IRAM_END => {
                self.internal_ram.bytes()[usize::from(addr - MIE_IRAM_BASE)]
            }
            MIE_ERAM_BASE..=MIE_ERAM_END => self
                .external_ram
                .as_ref()
                .map_or(0xFF, |ext| ext.bytes()[usize::from(addr - MIE_ERAM_BASE)]),
            _ => 0xFF,
        }
    }

    fn peek_io(&self, port: u8) -> u8 {
        match port {
            MIE_PORT_GPIO_BASE..=MIE_PORT_GPIO_END => {
                let idx = usize::from(port);
                if !self.gpio_is_input(port) {
                    self.state.gpio_out[idx]
                } else if port == MIE_PORT_GPIO_STATUS {
                    self.compose_gpio5()
                } else {
                    self.state.gpio_in[idx]
                }
            }
            MIE_PORT_GPIO_DIR => self.state.gpio_dir,
            MIE_PORT_ADC => {
                let sample = self.state.adc_values[usize::from(self.state.adc_channel & 0x07)];
                sample.to_be_bytes()[0]
            }
            MIE_PORT_UART_DATA if self.uart_divisor_access() => 0x00,
            MIE_PORT_UART_DATA => self.state.uart_in.peek().unwrap_or(0x00),
            MIE_PORT_UART_DEST => self.state.uart_dest,
            MIE_PORT_UART_LCR => self.state.uart_lcr,
            MIE_PORT_UART_LSR => self.compose_uart_lsr(),
            MIE_PORT_IRQ_ENABLE => self.state.irq_enable,
            MIE_PORT_MAPLE_LEVEL => self.state.maple_irq_level,
            MIE_PORT_IRQ_PENDING => self.state.irq_pending,
            MIE_PORT_JVS_DRIVER => self.state.jvs_driver,
            MIE_PORT_JVS_SENSE => self.compose_jvs_sense(),
            _ => 0xFF,
        }
    }
}

// ---------------------------------------------------------------------------
// Executable 315-6146 MIE Z80 Controller (`top-z80` + local `top-bus`)
// ---------------------------------------------------------------------------

const MIE_Z80_CONFIG: Z80Config = Z80Config {
    master: 0,
    domain: DomainId::Arcade,
    period: NonZeroU32::MIN,
    silicon: Silicon::Cmos,
    private_ram_halt: false,
};

fn z80_cycle_timing(req: &CycleReq) -> (Timing, u32) {
    let (length, tail) = match req.kind {
        CycleKind::Fetch => (4, 2),
        CycleKind::Iack => (6, 2),
        CycleKind::IoRead | CycleKind::IoWrite => (4, 0),
        _ => (3, 0),
    };
    let cost = length + u32::from(req.extra_clocks);
    let grant = req.request.edge;
    let end = grant.saturating_add(u64::from(cost));
    (
        Timing {
            grant,
            sample: SampleAt::At(end - 1),
            effect: Some(end - tail),
            end: Some(end),
        },
        cost,
    )
}

fn valid_z80_transaction(record: &Transaction, clock: u64) -> bool {
    if record.phase() == RecordPhase::Idle {
        return *record == Transaction::default();
    }
    let req = record.req();
    let (schedule, cost) = z80_cycle_timing(req);
    let mut expected = Transaction::posted(*req);
    req.master == MIE_Z80_CONFIG.master
        && req.request.domain == DomainId::Arcade
        && req.request.edge < clock
        && record.pending_effect().is_some_and(|at| at >= clock)
        && expected.grant(0, schedule, cost)
        && *record == expected
}

struct MieLocalBus<'a> {
    pending: &'a mut Transaction,
    until: u64,
}

impl Bus for MieLocalBus<'_> {
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if req.kind == CycleKind::Pin {
            let edge = req.request.edge;
            return Access::Done(Cycle {
                grant: edge,
                effect: edge,
                end: edge,
                sample: SampleAt::None,
                data: req.data,
                status: CycleStatus::Ok,
            });
        }
        let (schedule, cost) = z80_cycle_timing(req);
        *self.pending = Transaction::posted(*req);
        let granted = self.pending.grant(0, schedule, cost);
        debug_assert!(granted);
        Access::Granted(schedule)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        if !self.pending.granted(master, seq) {
            return Finish::Pending;
        }
        self.pending.retire().map_or(Finish::Pending, Finish::Done)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.pending.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.pending.granted(master, seq)
    }

    fn until(&self) -> u64 {
        self.until
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
}

/// Tag and version of the Z80 state that [`MieController::save_cpu`] returns.
pub const MIE_CPU_CHUNK: [u8; 4] = Z80::CHUNK;
pub const MIE_CPU_VERSION: u16 = Z80::VERSION;

/// Serializable POD state of [`MieController`] without its Z80 core.
///
/// The core has a portable file form of its own, which a compound chunk
/// cannot hold. [`MieController::save_cpu`] returns it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct MieControllerState {
    #[id(1)]
    pub z80_clock: u64,
    #[id(2)]
    pub pending: Transaction,
    #[id(3)]
    pub hardware: MieHardwareState,
}

impl MieControllerState {
    /// Validate the hardware state, the Z80 continuation in `cpu` and the
    /// bus transaction that joins them.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any CPU, transaction or hardware
    /// invariant fails.
    pub fn validate(&self, cpu: &Z80State) -> Result<(), StateError> {
        self.hardware.validate()?;
        Z80::validate(cpu, &MIE_Z80_CONFIG)?;
        let next = Z80::validate_transaction(cpu, &self.pending, 0)?;
        let now = self.z80_clock.saturating_mul(MIE_Z80_TICKS_PER_T);
        let deadlines = [self.hardware.transfer_done_at, self.hardware.jvs_reply_at];
        if self.hardware.now != now || deadlines.into_iter().flatten().any(|at| at <= now) {
            return Err(StateError::InvalidScalar);
        }
        if !valid_z80_transaction(&self.pending, self.z80_clock)
            || next < self.z80_clock
            || next > self.z80_clock.saturating_add(u64::from(u8::MAX))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Complete executable `315-6146` MIE controller pairing [`top_z80::Z80`] with
/// [`MieHardware`] on the deterministic NAOMI Arcade tick grid.
pub struct MieController {
    cpu: Z80,
    z80_clock: u64,
    pending: Transaction,
    hw: MieHardware,
}

impl MieController {
    /// Construct a runnable `315-6146` MIE controller with an original Z80
    /// program loaded into internal ROM (`0x0000..=0x07FF`).
    ///
    /// # Errors
    /// Propagates [`MieError`] from [`MieHardware::new`].
    pub fn new(
        config: MieConfig,
        program_rom: &[u8],
        eeprom: BoardEeprom,
        jvs_bus: JvsBus,
    ) -> Result<Self, MieError> {
        let hw = MieHardware::new(config, program_rom, eeprom, jvs_bus)?;
        Ok(Self {
            cpu: Z80::new(MIE_Z80_CONFIG, Registers::power_on(), 0),
            z80_clock: 0,
            pending: Transaction::default(),
            hw,
        })
    }

    #[must_use]
    pub const fn cpu(&self) -> &Z80 {
        &self.cpu
    }

    #[must_use]
    pub const fn z80_clock(&self) -> u64 {
        self.z80_clock
    }

    /// Current deterministic Arcade tick (`z80_clock * MIE_Z80_TICKS_PER_T`).
    #[must_use]
    pub const fn arcade_now(&self) -> u64 {
        self.z80_clock.saturating_mul(MIE_Z80_TICKS_PER_T)
    }

    #[must_use]
    pub const fn hardware(&self) -> &MieHardware {
        &self.hw
    }

    pub const fn hardware_mut(&mut self) -> &mut MieHardware {
        &mut self.hw
    }

    /// Submit a host Maple request at the controller's current Arcade timestamp.
    ///
    /// # Errors
    /// Propagates [`MieError::InvalidMapleLength`] from [`MieHardware::host_submit_maple`].
    pub fn host_submit_maple(&mut self, words: &[u32]) -> Result<(), MieError> {
        let now = self.arcade_now();
        self.hw.host_submit_maple(now, words)
    }

    /// Assert a host Maple reset pattern at the controller's current Arcade timestamp.
    pub fn host_maple_reset(&mut self) {
        let now = self.arcade_now();
        self.hw.host_maple_reset(now);
    }

    #[must_use]
    pub fn host_maple_status(&self) -> MieMapleStatus {
        self.hw.host_maple_status()
    }

    pub fn take_host_maple_reply(&mut self) -> Option<Vec<u32>> {
        self.hw.take_host_maple_reply()
    }

    /// See [`MieHardware::take_host_maple_part`].
    pub fn take_host_maple_part(&mut self) -> Option<(Vec<u32>, bool)> {
        self.hw.take_host_maple_part()
    }

    /// See [`MieHardware::earliest_reply_at`].
    #[must_use]
    pub fn earliest_reply_at(&self) -> u64 {
        self.hw.earliest_reply_at()
    }

    /// Reset the Z80 CPU (`PC = 0`) and MIE controller registers while keeping
    /// EEPROM contents, internal ROM and attached JVS topology intact.
    pub fn reset(&mut self) {
        self.cpu = Z80::new(MIE_Z80_CONFIG, Registers::power_on(), self.z80_clock);
        self.pending = Transaction::default();
        self.hw.reset_controller();
    }

    /// Step the MIE Z80 and hardware by exactly one `16 MHz` T-state
    /// (`33,075` Arcade ticks).
    pub fn step_t_state(&mut self) {
        let edge = self.z80_clock;
        // Settle hardware deadlines due at the CPU's current sample edge before
        // applying bus effects or sampling interrupt lines.
        self.hw.advance(edge.saturating_mul(MIE_Z80_TICKS_PER_T));

        if self.pending.pending_effect() == Some(edge) {
            let value = self.execute_bus_access(*self.pending.req());
            self.pending.mark_sample_taken();
            let applied = self.pending.apply_effect(value, CycleStatus::Ok);
            debug_assert!(applied);
        }

        let until = edge.saturating_add(1);
        if self.cpu.now() <= edge {
            let mut pins = Z80Inputs::default();
            pins.int.level = u8::from(self.hw.irq_asserted());
            let mut local = MieLocalBus {
                pending: &mut self.pending,
                until,
            };
            if self.cpu.run(
                &mut local,
                &pins,
                Limit {
                    until,
                    steps: u32::MAX,
                },
            ) == Stop::Dormant
            {
                self.cpu.skip_to(until);
            }
        }

        self.z80_clock = until;
        self.hw.advance(self.arcade_now());
    }

    /// Advance the MIE Z80 controller by `t_states` T-states.
    pub fn run_t_states(&mut self, t_states: u64) {
        for _ in 0..t_states {
            self.step_t_state();
        }
    }

    /// Advance the MIE Z80 controller until `arcade_now() >= target_now`: every
    /// T-state that starts before `target_now` runs, and no other.
    pub fn run_until_arcade(&mut self, target_now: u64) {
        while self.arcade_now() < target_now {
            self.step_t_state();
        }
    }

    fn execute_bus_access(&mut self, req: CycleReq) -> u32 {
        let addr = u16::try_from(req.addr & 0xFFFF).unwrap_or(0);
        let data = req.data.to_le_bytes()[0];
        let port = addr.to_le_bytes()[0];
        match req.kind {
            CycleKind::Fetch | CycleKind::Read => u32::from(self.hw.read_mem(addr)),
            CycleKind::Write => {
                self.hw.write_mem(addr, data);
                req.data
            }
            CycleKind::IoRead => u32::from(self.hw.read_io(port)),
            CycleKind::IoWrite => {
                self.hw.write_io(port, data);
                req.data
            }
            CycleKind::Iack => u32::from(self.hw.ack_irq_vector()),
            _ => 0xFF,
        }
    }

    #[must_use]
    pub fn save_state(&self) -> MieControllerState {
        MieControllerState {
            z80_clock: self.z80_clock,
            pending: self.pending,
            hardware: self.hw.save_state(),
        }
    }

    /// The Z80 core at the same cut as [`Self::save_state`].
    #[must_use]
    pub fn save_cpu(&self) -> Z80State {
        let mut state = *self.cpu.state();
        self.cpu.save_scalars(&mut state);
        state
    }

    /// Validate and restore complete controller scalar state without mutating
    /// live state on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` and `cpu` fail
    /// validation.
    pub fn load_state(
        &mut self,
        state: &MieControllerState,
        cpu: &Z80State,
    ) -> Result<(), StateError> {
        state.validate(cpu)?;
        self.hw.load_state(&state.hardware)?;
        self.cpu.load_scalars(cpu);
        self.z80_clock = state.z80_clock;
        self.pending = state.pending;
        Ok(())
    }

    /// Visit all durable and volatile `MemBlock`s in canonical `MemId` order.
    pub fn visit_blocks<F: FnMut(&MemBlock)>(&self, visit: F) {
        self.hw.visit_blocks(visit);
    }

    /// Mutably visit all `MemBlock`s in canonical `MemId` order.
    pub fn visit_blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, visit: F) {
        self.hw.visit_blocks_mut(visit);
    }
}
