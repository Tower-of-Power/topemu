// SPDX-License-Identifier: MPL-2.0
//! Sega `315-6146` MIE (Maple Interface Engine) hardware controller model,
//! Z80-bus memory/I/O register map, UART/JVS FIFOs, GPIO (`93C46` ×8 EEPROM,
//! `SW1` straps, active-low Test/Service, JVS sense), 7-level IM 2 interrupt
//! controller, Maple host-buffer transfer engine across 32-byte staging
//! boundaries, and executable `top-z80` controller unit (`README.md` §§2, 3, 6;
//! `plan.md` §§2.4, 5 M2; `U-5860`).
//!
//! # Register / memory map (Z80 view)
//!
//! ```text
//! Space   Range / Port   Access   Function
//! Mem     0000..=07FF    R        2 KiB internal program ROM (read-only)
//! Mem     7000           R/W      Maple transfer control / status
//! Mem     7001           R/W      Staging chunk word length minus one (0..=7)
//! Mem     7002           R        Total Maple host request words minus one
//! Mem     7003           R        Current Maple host request chunk index
//! Mem     7004..=7023    R/W      32-byte (8 × u32 LE) Maple staging window
//! Mem     7800..=7FFF    R/W      2 KiB internal controller SRAM
//! Mem     8000..=FFFF    R/W      Optional 32 KiB external RAM (open-bus 0xFF if absent)
//!
//! I/O     00..=07        R/W      GPIO 0..=7 (GPIO 3 bits 4..=6 = 93C46 ×8 CS/SK/DI;
//!                                 GPIO 5 bit 0 = SW1:1, bits 1..=3 = SW1:2..=4,
//!                                 bit 5 = /TEST, bit 6 = /SERVICE, bit 7 = 93C46 DO)
//! I/O     08             R/W      GPIO direction register
//! I/O     0F             R/W      ADC channel select (W) / 8-bit sample (R)
//! I/O     10             R/W      JVS UART RX FIFO pop (R) / TX FIFO push (W)
//! I/O     12             R/W      Serial destination / control latch
//! I/O     13             R/W      Serial line control (bit 7 = flush FIFOs)
//! I/O     15             R        Serial line status (bit 0 readable, 5 writable, 6 sent)
//! I/O     30             R/W      7-bit interrupt enable mask (0x7F)
//! I/O     50             R/W      Maple interrupt priority level (0..=6)
//! I/O     70             R/W      Interrupt pending (R) / write-1-to-clear ack (W)
//! I/O     90             R/W      JVS transmit control (DE / commit / FIFO clear)
//! I/O     91             R/W      JVS sense input (2.5V / 0V / 5V open) & output bit 7
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **7-level IM 2 priority and even vector sequence.** Interrupt enables
//!    (`0x30`) and pending latches (`0x70`) cover seven priority levels
//!    (`0..=6`). On Z80 `IACK`, the lowest enabled pending index `n` supplies
//!    vector byte `0xF2 + 2 * n` (`0xF2..=0xFE`). Pending bits clear only on
//!    explicit write-1-to-clear to port `0x70` or controller reset
//!    (`single-source`, `[I 129-179, 264-295]`).
//! 2. **32-byte Maple staging window continuation.** Requests or replies longer
//!    than 8 words (`32` bytes) stream through `0x7004..=0x7023` in chunks.
//!    Writing `XFER_CTRL_RX_NEXT` advances the host request into the staging
//!    window; writing `XFER_CTRL_TX_START` without `XFER_CTRL_TX_FINAL` sends
//!    a partial buffer and re-raises the Maple interrupt after the provisional
//!    `20 µs` wire delay (`10,584,000` Arcade ticks; `U-5860`).
//! 3. **Two serial timescales.** MIE internal RAM, GPIO, EEPROM shifters and
//!    interrupts remain live while a JVS reply is shifting on the 115,200 bit/s
//!    wire (`README.md` §9 quirk 6).
//! 4. **Side-effect-free inspection.** [`MieBus::peek_mem`] and
//!    [`MieBus::peek_io`] never pop UART FIFOs, never toggle EEPROM pins and
//!    never clear pending latches.
//!
//! # Known unknowns
//!
//! - `U-5860` — Exact `315-6146` Z80-equivalent clock rate (`12.76-13.50 MHz`
//!   vs. `16 MHz` boot-compatibility comparison), instruction timings and
//!   Maple transfer deadlines.
//! - `U-5861` — JVS address sense propagation and serial turnaround timing.
//!
//! # References
//!
//! - `docs/research/naomi/README.md` §§2, 3, 6 (`MIE processor view`).
//! - `docs/research/naomi/plan.md` §§2.4, 5 M2.
//! - MAME `163c0f30944484b8689670514e2d4e06ffbf1f40`:
//!   `src/mame/sega/mie.cpp:29-73,108-179,243-295,317-381`,
//!   `src/mame/sega/naomi.cpp:1590-1614,3033-3054` (`single-source`).

use crate::{
    io::{
        ANALOG_CENTER, CABINET_SERVICE, CABINET_TEST, GRID_HZ, MIE_GPIO5_MONITOR_31KHZ_BIT,
        MIE_GPIO5_SERVICE_N_BIT, MIE_GPIO5_TEST_N_BIT, NaomiEeproms, NaomiEepromsState,
    },
    jvs::{JVS_DEFAULT_TIMEOUT_TICKS, JvsBus, JvsBusExchange, JvsBusState, JvsSenseLevel},
    memory::SW1_VALID_MASK,
};
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU32;
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, RecordPhase,
    SampleAt, Stop, Timing, Transaction,
};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful};
use top_time::DomainId;
use top_z80::{Registers, Silicon, Z80, Z80Config, Z80Inputs, Z80State};

/// Internal MIE program ROM range (`2 KiB`, read-only).
pub const MIE_ROM_BASE: u16 = 0x0000;
pub const MIE_ROM_END: u16 = 0x07FF;
pub const MIE_ROM_BYTES: usize = 2048;

/// Maple host-buffer transfer register addresses (`0x7000..=0x7003`).
pub const MIE_XFER_CTRL_ADDR: u16 = 0x7000;
pub const MIE_XFER_LEN_M1_ADDR: u16 = 0x7001;
pub const MIE_XFER_TOTAL_M1_ADDR: u16 = 0x7002;
pub const MIE_XFER_CHUNK_IDX_ADDR: u16 = 0x7003;

/// 32-byte (`8 × u32` LE) Maple staging window (`0x7004..=0x7023`).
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

/// `0x7000` transfer control / status register bits.
pub const XFER_CTRL_TX_START: u8 = 0x01;
pub const XFER_CTRL_TX_FINAL: u8 = 0x02;
pub const XFER_CTRL_RX_READY: u8 = 0x04;
pub const XFER_CTRL_TX_BUSY: u8 = 0x08;
pub const XFER_CTRL_RX_CONT: u8 = 0x10;
pub const XFER_CTRL_RX_NEXT: u8 = 0x20;
pub const XFER_CTRL_TIMEOUT: u8 = 0x40;
pub const XFER_CTRL_RESET_ACK: u8 = 0x80;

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
pub const MIE_PORT_JVS_TX_CTRL: u8 = 0x90;
pub const MIE_PORT_JVS_SENSE: u8 = 0x91;

/// Serial line status (`0x15`) bits (`README.md` §6).
pub const UART_LSR_READABLE: u8 = 1 << 0;
pub const UART_LSR_WRITABLE: u8 = 1 << 5;
pub const UART_LSR_SENT: u8 = 1 << 6;
/// Serial line control (`0x13`) bit 7 flushes both UART FIFOs.
pub const UART_LCR_FIFO_FLUSH: u8 = 1 << 7;

/// JVS transmit control (`0x90`) bits.
pub const JVS_TX_ENABLE_BIT: u8 = 1 << 0;
pub const JVS_TX_COMMIT_BIT: u8 = 1 << 1;
pub const JVS_TX_FIFO_CLEAR_BIT: u8 = 1 << 2;

/// JVS sense register (`0x91`) bits.
pub const JVS_SENSE_2V5_BIT: u8 = 1 << 0;
pub const JVS_SENSE_0V_BIT: u8 = 1 << 1;
pub const JVS_SENSE_OPEN_BIT: u8 = 1 << 2;
pub const JVS_SENSE_OUT_BIT: u8 = 1 << 7;

/// Seven interrupt priority levels (`0..=6`) with IM 2 even vectors `0xF2..=0xFE`.
pub const MIE_IRQ_LEVELS: u8 = 7;
pub const MIE_IRQ_MASK: u8 = 0x7F;
pub const MIE_IRQ_VECTOR_BASE: u8 = 0xF2;
pub const MIE_IRQ_MAPLE_DEFAULT: u8 = 0;
pub const MIE_IRQ_UART_RX: u8 = 1;
pub const MIE_IRQ_UART_TX: u8 = 2;
pub const MIE_IRQ_TIMER: u8 = 3;
pub const MIE_IRQ_JVS_SENSE: u8 = 4;
pub const MIE_IRQ_MAPLE_RESET: u8 = 5;
pub const MIE_IRQ_MAPLE_TIMEOUT: u8 = 6;

/// Provisional `16 MHz` MIE Z80-equivalent clock rate (`README.md` §6, `U-5860`).
pub const MIE_Z80_CLOCK_HZ: u64 = 16_000_000;
/// Exact Arcade ticks per `16 MHz` MIE Z80 T-state (`529,200,000,000 / 16,000,000`).
pub const MIE_Z80_TICKS_PER_T: u64 = 33_075;
/// Provisional `20 µs` Maple transfer delay per staging chunk (`README.md` §6, `U-5860`).
pub const MIE_MAPLE_XFER_TICKS: u64 = 20 * 529_200;
/// Provisional `2 ms` Maple host reply timeout (`U-5860`).
pub const MIE_MAPLE_DEFAULT_TIMEOUT_TICKS: u64 = 2_000 * 529_200;

const _: () = {
    assert!(GRID_HZ == MIE_Z80_CLOCK_HZ * MIE_Z80_TICKS_PER_T);
};

/// UART FIFO and Maple frame buffer capacities.
///
/// `520` bytes holds the worst-case escaped JVS wire frame (`1` sync, `2` node,
/// `2` length, `254 × 2` escaped payload, and `2` escaped checksum = `515` B)
/// without dropping bytes.
pub const MIE_FIFO_CAP: usize = 520;
const MIE_FIFO_CAP_U16: u16 = 520;
pub const MIE_MAX_MAPLE_WORDS: usize = 64;

/// Internal flag bits inside [`MieHardwareState::maple_flags`].
const MAPLE_FLAG_TX_FINAL: u8 = 0x01;
const MAPLE_FLAG_OUT_READY: u8 = 0x02;
const MAPLE_FLAG_TIMED_OUT: u8 = 0x04;
const MAPLE_FLAG_RESET_OBSERVED: u8 = 0x08;
const MAPLE_FLAG_TX_SENT: u8 = 0x10;
const MAPLE_FLAG_VALID_MASK: u8 = 0x1F;

/// Configuration of the `315-6146` MIE hardware board wiring.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct MieConfig {
    /// Filter-board `SW1` switches (`bits 0..=3`, bit 0 = `31 kHz` monitor strap).
    #[id(1)]
    pub sw1_bits: u8,
    /// Whether external `32 KiB` RAM (`0x8000..=0xFFFF`) is populated (`README.md` §6).
    #[id(2)]
    pub external_ram: bool,
    /// Host Maple reply timeout budget in Arcade ticks.
    #[id(3)]
    pub maple_timeout_ticks: u64,
    /// JVS serial node response timeout budget in Arcade ticks.
    #[id(4)]
    pub jvs_timeout_ticks: u64,
}

impl MieConfig {
    #[must_use]
    pub const fn standard(sw1_bits: u8) -> Self {
        Self {
            sw1_bits,
            external_ram: false,
            maple_timeout_ticks: MIE_MAPLE_DEFAULT_TIMEOUT_TICKS,
            jvs_timeout_ticks: JVS_DEFAULT_TIMEOUT_TICKS,
        }
    }

    #[must_use]
    pub const fn with_external_ram(mut self, populated: bool) -> Self {
        self.external_ram = populated;
        self
    }

    /// Validate board straps and timeout bounds.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if undefined `SW1` bits are set or
    /// either timeout budget is zero.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.sw1_bits & !SW1_VALID_MASK != 0
            || self.maple_timeout_ticks == 0
            || self.jvs_timeout_ticks == 0
        {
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

/// Host-visible status of the current Maple transaction on the MIE bridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MieMapleStatus {
    Idle,
    Pending,
    ReplyReady { words: usize },
    TimedOut,
    ResetObserved,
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
/// Maple transfer buffers, dual `93C46` EEPROMs and attached [`JvsBus`].
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct MieHardwareState {
    #[id(1)]
    pub config: MieConfig,
    #[id(2)]
    pub now: u64,
    #[id(3)]
    pub xfer_ctrl: u8,
    #[id(4)]
    pub xfer_len_m1: u8,
    #[id(5)]
    pub xfer_total_m1: u8,
    #[id(6)]
    pub xfer_chunk_idx: u8,
    #[id(7)]
    pub staging: [u8; MIE_STAGING_BYTES],
    #[id(8)]
    pub maple_in_words: [u32; MIE_MAX_MAPLE_WORDS],
    #[id(9)]
    pub maple_in_len: u8,
    #[id(10)]
    pub maple_in_cursor: u8,
    #[id(11)]
    pub maple_out_words: [u32; MIE_MAX_MAPLE_WORDS],
    #[id(12)]
    pub maple_out_len: u8,
    #[id(13)]
    pub maple_flags: u8,
    #[id(14)]
    pub tx_complete_at: Option<u64>,
    #[id(15)]
    pub maple_timeout_at: Option<u64>,
    #[id(16)]
    pub maple_reset_count: u32,
    #[id(17)]
    pub gpio_out: [u8; 8],
    #[id(18)]
    pub gpio_in: [u8; 8],
    #[id(19)]
    pub gpio_dir: u8,
    #[id(20)]
    pub adc_channel: u8,
    #[id(21)]
    pub adc_values: [u16; 8],
    #[id(22)]
    pub cabinet_switches: u8,
    #[id(23)]
    pub uart_in: ByteFifo,
    #[id(24)]
    pub uart_out: ByteFifo,
    #[id(25)]
    pub uart_dest: u8,
    #[id(26)]
    pub uart_lcr: u8,
    #[id(27)]
    pub jvs_tx_ctrl: u8,
    #[id(28)]
    pub jvs_sense_out: bool,
    #[id(29)]
    pub jvs_pending_reply: ByteFifo,
    #[id(30)]
    pub jvs_reply_at: Option<u64>,
    #[id(31)]
    pub irq_enable: u8,
    #[id(32)]
    pub maple_irq_level: u8,
    #[id(33)]
    pub irq_pending: u8,
    #[id(34)]
    pub eeproms: NaomiEepromsState,
    #[id(35)]
    pub jvs_bus: JvsBusState,
}

impl MieHardwareState {
    #[must_use]
    pub const fn reset_state(config: MieConfig, jvs_bus: JvsBusState) -> Self {
        Self {
            config,
            now: 0,
            xfer_ctrl: 0,
            xfer_len_m1: 0,
            xfer_total_m1: 0,
            xfer_chunk_idx: 0,
            staging: [0; MIE_STAGING_BYTES],
            maple_in_words: [0; MIE_MAX_MAPLE_WORDS],
            maple_in_len: 0,
            maple_in_cursor: 0,
            maple_out_words: [0; MIE_MAX_MAPLE_WORDS],
            maple_out_len: 0,
            maple_flags: MAPLE_FLAG_TX_SENT,
            tx_complete_at: None,
            maple_timeout_at: None,
            maple_reset_count: 0,
            gpio_out: [0; 8],
            gpio_in: [0; 8],
            gpio_dir: 0x70,
            adc_channel: 0,
            adc_values: [ANALOG_CENTER; 8],
            cabinet_switches: 0,
            uart_in: ByteFifo::empty(),
            uart_out: ByteFifo::empty(),
            uart_dest: 0,
            uart_lcr: 0,
            jvs_tx_ctrl: 0,
            jvs_sense_out: false,
            jvs_pending_reply: ByteFifo::empty(),
            jvs_reply_at: None,
            irq_enable: 0,
            maple_irq_level: MIE_IRQ_MAPLE_DEFAULT,
            irq_pending: 0,
            eeproms: NaomiEepromsState::reset_state(),
            jvs_bus,
        }
    }

    /// Validate all MIE hardware register, FIFO, EEPROM and JVS bus invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any register or sub-device state
    /// violates hardware bounds.
    pub fn validate(&self) -> Result<(), StateError> {
        self.config.validate()?;
        if usize::from(self.maple_in_len) > MIE_MAX_MAPLE_WORDS
            || self.maple_in_cursor > self.maple_in_len
            || usize::from(self.maple_out_len) > MIE_MAX_MAPLE_WORDS
            || self.maple_flags & !MAPLE_FLAG_VALID_MASK != 0
            || self.adc_channel >= 8
            || self.irq_enable & !MIE_IRQ_MASK != 0
            || self.irq_pending & !MIE_IRQ_MASK != 0
            || self.maple_irq_level >= MIE_IRQ_LEVELS
        {
            return Err(StateError::InvalidScalar);
        }
        self.uart_in.validate()?;
        self.uart_out.validate()?;
        self.jvs_pending_reply.validate()?;
        self.eeproms.validate()?;
        self.jvs_bus.validate()
    }
}

/// Complete Sega `315-6146` MIE hardware register, memory, FIFO, GPIO/EEPROM,
/// IRQ and Maple-to-JVS bridge model.
pub struct MieHardware {
    rom: Box<[u8]>,
    internal_ram: MemBlock,
    external_ram: Option<MemBlock>,
    eeproms: NaomiEeproms,
    jvs_bus: JvsBus,
    state: MieHardwareState,
    last_jvs_exchange: Option<JvsBusExchange>,
}

impl MieHardware {
    /// Construct a `315-6146` MIE hardware unit from an original `<= 2 KiB`
    /// controller program, dual `93C46` EEPROMs and attached [`JvsBus`].
    ///
    /// Unused bytes in the 2 KiB internal ROM window are filled with `0xFF`.
    ///
    /// # Errors
    /// Returns [`MieError::InvalidConfig`] if `config` fails validation, or
    /// [`MieError::RomTooLarge`] if `program_rom.len() > MIE_ROM_BYTES`.
    pub fn new(
        config: MieConfig,
        program_rom: &[u8],
        eeproms: NaomiEeproms,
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
        state.eeproms = eeproms.save_state();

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
            eeproms,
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
    pub const fn eeproms(&self) -> &NaomiEeproms {
        &self.eeproms
    }

    pub const fn eeproms_mut(&mut self) -> &mut NaomiEeproms {
        &mut self.eeproms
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

    #[must_use]
    pub const fn pending_jvs_delivery_at(&self) -> Option<u64> {
        self.state.jvs_reply_at
    }

    #[must_use]
    pub const fn maple_reset_count(&self) -> u32 {
        self.state.maple_reset_count
    }

    /// Update cabinet Test/Service switch levels sampled on MIE GPIO 5 bits 5/6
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
    /// while preserving ROM, dual EEPROM contents and JVS node topology.
    pub fn reset_controller(&mut self) {
        let now = self.state.now;
        let cfg = self.state.config;
        let switches = self.state.cabinet_switches;
        let adc = self.state.adc_values;
        self.jvs_bus.reset_all_links();
        let mut next = MieHardwareState::reset_state(cfg, self.jvs_bus.save_state());
        next.now = now;
        next.cabinet_switches = switches;
        next.adc_values = adc;
        next.eeproms = self.eeproms.save_state();
        self.state = next;
        self.last_jvs_exchange = None;
    }

    /// Host submits a Maple request frame (up to [`MIE_MAX_MAPLE_WORDS`]) at `now`.
    ///
    /// Loads the first `<= 8` words (`32` bytes) into the staging window
    /// (`0x7004..=0x7023`), sets `XFER_CTRL_RX_READY` (and `XFER_CTRL_RX_CONT`
    /// when spanning multiple 32-byte staging chunks), arms the Maple timeout
    /// deadline and raises the configured Maple IRQ level.
    ///
    /// # Errors
    /// Returns [`MieError::InvalidMapleLength`] if `words` is empty or exceeds
    /// [`MIE_MAX_MAPLE_WORDS`].
    pub fn host_submit_maple(&mut self, now: u64, words: &[u32]) -> Result<(), MieError> {
        if words.is_empty() || words.len() > MIE_MAX_MAPLE_WORDS {
            return Err(MieError::InvalidMapleLength);
        }
        self.advance(now);

        let count = words.len();
        self.state.maple_in_words[..count].copy_from_slice(words);
        self.state.maple_in_len = u8::try_from(count).unwrap_or(0);
        self.state.maple_in_cursor = 0;

        self.state.maple_out_len = 0;
        self.state.maple_flags &= !(MAPLE_FLAG_TX_FINAL
            | MAPLE_FLAG_OUT_READY
            | MAPLE_FLAG_TIMED_OUT
            | MAPLE_FLAG_RESET_OBSERVED);
        self.state.tx_complete_at = None;
        self.state.xfer_total_m1 = u8::try_from(count - 1).unwrap_or(0);
        self.state.xfer_chunk_idx = 0;

        self.load_staging_rx_chunk();
        self.state.xfer_ctrl &= !(XFER_CTRL_TX_BUSY | XFER_CTRL_TIMEOUT | XFER_CTRL_RESET_ACK);
        self.state.maple_timeout_at = Some(
            self.state
                .now
                .saturating_add(self.state.config.maple_timeout_ticks),
        );
        self.raise_irq(self.state.maple_irq_level);
        Ok(())
    }

    /// Host asserts the Maple line reset pattern at `now`, aborting any active
    /// transfer and raising both `MIE_IRQ_MAPLE_RESET` and the Maple IRQ level.
    pub fn host_maple_reset(&mut self, now: u64) {
        self.advance(now);
        self.state.maple_in_len = 0;
        self.state.maple_in_cursor = 0;
        self.state.maple_out_len = 0;
        self.state.tx_complete_at = None;
        self.state.maple_timeout_at = None;
        self.state.xfer_ctrl &=
            !(XFER_CTRL_RX_READY | XFER_CTRL_RX_CONT | XFER_CTRL_TX_BUSY | XFER_CTRL_TIMEOUT);
        self.state.xfer_ctrl |= XFER_CTRL_RESET_ACK;
        self.state.maple_flags &=
            !(MAPLE_FLAG_TX_FINAL | MAPLE_FLAG_OUT_READY | MAPLE_FLAG_TIMED_OUT);
        self.state.maple_flags |= MAPLE_FLAG_RESET_OBSERVED;
        self.state.maple_reset_count = self.state.maple_reset_count.saturating_add(1);
        self.raise_irq(MIE_IRQ_MAPLE_RESET);
        self.raise_irq(self.state.maple_irq_level);
    }

    /// Query host-side status of the active Maple transaction.
    #[must_use]
    pub fn host_maple_status(&self) -> MieMapleStatus {
        if self.state.maple_flags & MAPLE_FLAG_OUT_READY != 0 {
            MieMapleStatus::ReplyReady {
                words: usize::from(self.state.maple_out_len),
            }
        } else if self.state.maple_flags & MAPLE_FLAG_TIMED_OUT != 0 {
            MieMapleStatus::TimedOut
        } else if self.state.maple_flags & MAPLE_FLAG_RESET_OBSERVED != 0 {
            MieMapleStatus::ResetObserved
        } else if self.state.maple_timeout_at.is_some()
            || (self.state.xfer_ctrl & (XFER_CTRL_RX_READY | XFER_CTRL_TX_BUSY) != 0)
        {
            MieMapleStatus::Pending
        } else {
            MieMapleStatus::Idle
        }
    }

    /// Consume the completed Maple reply accumulated across one or more 32-byte
    /// staging chunks.
    pub fn take_host_maple_reply(&mut self) -> Option<Vec<u32>> {
        if self.state.maple_flags & MAPLE_FLAG_OUT_READY == 0 {
            return None;
        }
        let count = usize::from(self.state.maple_out_len);
        let reply = self.state.maple_out_words[..count].to_vec();
        self.state.maple_out_len = 0;
        self.state.maple_flags &= !MAPLE_FLAG_OUT_READY;
        Some(reply)
    }

    /// Advance all deterministic hardware deadlines (93C46 programming timers,
    /// scheduled JVS serial replies, Maple TX chunk completion and host timeout)
    /// to `now`.
    pub fn advance(&mut self, now: u64) {
        if now > self.state.now {
            self.state.now = now;
        }
        let current = self.state.now;

        self.eeproms.advance(current);

        if self
            .state
            .jvs_reply_at
            .is_some_and(|reply_at| current >= reply_at)
        {
            self.state.jvs_reply_at = None;
            if self.pump_jvs_reply_into_uart() {
                self.raise_irq(MIE_IRQ_UART_RX);
            }
        }

        let timeout_first = match (self.state.maple_timeout_at, self.state.tx_complete_at) {
            (Some(deadline), Some(tx_done)) => current >= deadline && deadline < tx_done,
            (Some(deadline), None) => current >= deadline,
            _ => false,
        };
        if timeout_first {
            self.trigger_maple_timeout();
        } else {
            if self
                .state
                .tx_complete_at
                .is_some_and(|tx_done| current >= tx_done)
            {
                self.complete_maple_tx_chunk();
            }
            if self
                .state
                .maple_timeout_at
                .is_some_and(|deadline| current >= deadline)
                && (self.state.maple_flags & MAPLE_FLAG_OUT_READY == 0)
            {
                self.trigger_maple_timeout();
            }
        }
    }

    fn pump_jvs_reply_into_uart(&mut self) -> bool {
        let mut pushed_any = false;
        while !self.state.uart_in.is_full() {
            let Some(byte) = self.state.jvs_pending_reply.pop() else {
                break;
            };
            let _ = self.state.uart_in.push(byte);
            pushed_any = true;
        }
        pushed_any
    }

    fn complete_maple_tx_chunk(&mut self) {
        self.state.tx_complete_at = None;
        self.state.xfer_ctrl &= !XFER_CTRL_TX_BUSY;
        if self.state.maple_flags & MAPLE_FLAG_TX_FINAL != 0 {
            self.state.xfer_ctrl &= !(XFER_CTRL_RX_READY | XFER_CTRL_RX_CONT);
            self.state.maple_in_len = 0;
            self.state.maple_in_cursor = 0;
            self.state.maple_flags &= !MAPLE_FLAG_TX_FINAL;
            self.state.maple_flags |= MAPLE_FLAG_OUT_READY;
            self.state.maple_timeout_at = None;
        } else {
            self.raise_irq(self.state.maple_irq_level);
        }
    }

    fn trigger_maple_timeout(&mut self) {
        self.state.maple_timeout_at = None;
        self.state.tx_complete_at = None;
        self.state.xfer_ctrl &= !(XFER_CTRL_RX_READY | XFER_CTRL_RX_CONT | XFER_CTRL_TX_BUSY);
        self.state.xfer_ctrl |= XFER_CTRL_TIMEOUT;
        self.state.maple_flags &= !MAPLE_FLAG_TX_FINAL;
        self.state.maple_flags |= MAPLE_FLAG_TIMED_OUT;
        self.raise_irq(MIE_IRQ_MAPLE_TIMEOUT);
    }

    /// Visit all durable (EEPROM) and volatile (internal + optional external RAM)
    /// `MemBlock`s in strictly increasing canonical `MemId` order.
    pub fn visit_blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        self.eeproms.visit_blocks(&mut visit);
        visit(&self.internal_ram);
        if let Some(ext) = &self.external_ram {
            visit(ext);
        }
    }

    /// Mutably visit all `MemBlock`s in canonical `MemId` order.
    pub fn visit_blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        self.eeproms.visit_blocks_mut(&mut visit);
        visit(&mut self.internal_ram);
        if let Some(ext) = &mut self.external_ram {
            visit(ext);
        }
    }

    #[must_use]
    pub fn save_state(&self) -> MieHardwareState {
        let mut snap = self.state;
        snap.eeproms = self.eeproms.save_state();
        snap.jvs_bus = self.jvs_bus.save_state();
        snap
    }

    /// Validate and restore hardware scalar state without mutating on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` fails validation or
    /// its external-RAM population mismatches this instance.
    pub fn load_state(&mut self, state: &MieHardwareState) -> Result<(), StateError> {
        state.validate()?;
        if state.config.external_ram != self.external_ram.is_some() {
            return Err(StateError::InvalidScalar);
        }
        self.eeproms.load_state(state.eeproms)?;
        self.jvs_bus.load_state(state.jvs_bus)?;
        self.state = *state;
        self.last_jvs_exchange = None;
        Ok(())
    }

    fn load_staging_rx_chunk(&mut self) {
        let cursor = usize::from(self.state.maple_in_cursor);
        let total = usize::from(self.state.maple_in_len);
        let remaining = total.saturating_sub(cursor);
        let take = remaining.min(MIE_STAGING_WORDS);
        self.state.staging = [0; MIE_STAGING_BYTES];
        for idx in 0..take {
            let bytes = self.state.maple_in_words[cursor + idx].to_le_bytes();
            let base = idx * 4;
            self.state.staging[base..base + 4].copy_from_slice(&bytes);
        }
        self.state.xfer_len_m1 = u8::try_from(take.saturating_sub(1)).unwrap_or(0);
        if take > 0 {
            self.state.xfer_ctrl |= XFER_CTRL_RX_READY;
        } else {
            self.state.xfer_ctrl &= !XFER_CTRL_RX_READY;
        }
        if cursor + take < total {
            self.state.xfer_ctrl |= XFER_CTRL_RX_CONT;
        } else {
            self.state.xfer_ctrl &= !XFER_CTRL_RX_CONT;
        }
    }

    fn write_xfer_ctrl(&mut self, value: u8) {
        if value & XFER_CTRL_RX_READY != 0 {
            self.state.xfer_ctrl &= !XFER_CTRL_RX_READY;
        }
        if value & XFER_CTRL_TIMEOUT != 0 {
            self.state.xfer_ctrl &= !XFER_CTRL_TIMEOUT;
            self.state.maple_flags &= !MAPLE_FLAG_TIMED_OUT;
        }
        if value & XFER_CTRL_RESET_ACK != 0 {
            self.state.xfer_ctrl &= !XFER_CTRL_RESET_ACK;
            self.state.maple_flags &= !MAPLE_FLAG_RESET_OBSERVED;
        }
        if value & XFER_CTRL_RX_NEXT != 0 {
            let next_cursor = usize::from(self.state.maple_in_cursor)
                .saturating_add(MIE_STAGING_WORDS)
                .min(usize::from(self.state.maple_in_len));
            self.state.maple_in_cursor = u8::try_from(next_cursor).unwrap_or(0);
            self.state.xfer_chunk_idx = self.state.xfer_chunk_idx.wrapping_add(1);
            self.load_staging_rx_chunk();
        }
        if value & XFER_CTRL_TX_START != 0 {
            self.start_maple_tx_chunk((value & XFER_CTRL_TX_FINAL) != 0);
        }
    }

    fn start_maple_tx_chunk(&mut self, is_final: bool) {
        let words = usize::from(self.state.xfer_len_m1 & 0x07) + 1;
        let base_out = usize::from(self.state.maple_out_len);
        let space = MIE_MAX_MAPLE_WORDS.saturating_sub(base_out);
        let take = words.min(space);
        for idx in 0..take {
            let off = idx * 4;
            let word = u32::from_le_bytes([
                self.state.staging[off],
                self.state.staging[off + 1],
                self.state.staging[off + 2],
                self.state.staging[off + 3],
            ]);
            self.state.maple_out_words[base_out + idx] = word;
        }
        self.state.maple_out_len = u8::try_from(base_out + take).unwrap_or(0);
        if is_final {
            self.state.maple_flags |= MAPLE_FLAG_TX_FINAL;
        } else {
            self.state.maple_flags &= !MAPLE_FLAG_TX_FINAL;
        }
        self.state.xfer_ctrl |= XFER_CTRL_TX_BUSY;
        self.state.tx_complete_at = Some(self.state.now.saturating_add(MIE_MAPLE_XFER_TICKS));
    }

    fn dispatch_uart_jvs_tx(&mut self) {
        if self.state.uart_out.is_empty() {
            return;
        }
        let wire = self.state.uart_out.drain_to_vec();
        let exchange =
            self.jvs_bus
                .transact_timed(self.state.now, &wire, self.state.config.jvs_timeout_ticks);
        self.state.maple_flags |= MAPLE_FLAG_TX_SENT;
        self.raise_irq(MIE_IRQ_UART_TX);

        if let JvsBusExchange::Reply {
            ref reply_wire,
            complete_at,
            ..
        } = exchange
        {
            self.state.jvs_pending_reply.clear();
            for &byte in reply_wire {
                let _ = self.state.jvs_pending_reply.push(byte);
            }
            if complete_at <= self.state.now {
                self.state.jvs_reply_at = None;
                if self.pump_jvs_reply_into_uart() {
                    self.raise_irq(MIE_IRQ_UART_RX);
                }
            } else {
                self.state.jvs_reply_at = Some(complete_at);
            }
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
        let eeprom_do = self.eeproms.read_mie_gpio5_do();
        let sw1_monitor = if monitor_and_sw1 & 0x01 != 0 {
            MIE_GPIO5_MONITOR_31KHZ_BIT
        } else {
            0
        };
        (monitor_and_sw1 & 0x0E) | sw1_monitor | test_inactive | service_inactive | eeprom_do
    }

    fn compose_uart_lsr(&self) -> u8 {
        let mut lsr = 0u8;
        if !self.state.uart_in.is_empty() {
            lsr |= UART_LSR_READABLE;
        }
        if !self.state.uart_out.is_full() {
            lsr |= UART_LSR_WRITABLE;
        }
        if self.state.uart_out.is_empty() && (self.state.maple_flags & MAPLE_FLAG_TX_SENT != 0) {
            lsr |= UART_LSR_SENT;
        }
        lsr
    }

    fn compose_jvs_sense(&self) -> u8 {
        let sense_bits = match self.jvs_bus.sense_level() {
            JvsSenseLevel::Open5V => JVS_SENSE_OPEN_BIT,
            JvsSenseLevel::Unaddressed2V5 => JVS_SENSE_2V5_BIT,
            JvsSenseLevel::Addressed0V => JVS_SENSE_0V_BIT,
        };
        if self.state.jvs_sense_out {
            sense_bits | JVS_SENSE_OUT_BIT
        } else {
            sense_bits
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
            MIE_XFER_CTRL_ADDR => self.write_xfer_ctrl(value),
            MIE_XFER_LEN_M1_ADDR => self.state.xfer_len_m1 = value & 0x07,
            MIE_STAGING_BASE..=MIE_STAGING_END => {
                self.state.staging[usize::from(addr - MIE_STAGING_BASE)] = value;
            }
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
            MIE_PORT_UART_DATA => {
                let byte = self.state.uart_in.pop().unwrap_or(0x00);
                if self.state.jvs_reply_at.is_none() && !self.state.jvs_pending_reply.is_empty() {
                    let _ = self.pump_jvs_reply_into_uart();
                }
                byte
            }
            _ => self.peek_io(port),
        }
    }

    fn write_io(&mut self, port: u8, value: u8) {
        match port {
            MIE_PORT_GPIO_BASE..=MIE_PORT_GPIO_END => {
                let idx = usize::from(port);
                self.state.gpio_out[idx] = value;
                if port == MIE_PORT_GPIO_EEPROM {
                    self.eeproms.write_mie_gpio3(self.state.now, value);
                }
            }
            MIE_PORT_GPIO_DIR => self.state.gpio_dir = value,
            MIE_PORT_ADC => self.state.adc_channel = value & 0x07,
            MIE_PORT_UART_DATA => {
                let _ = self.state.uart_out.push(value);
                self.state.maple_flags &= !MAPLE_FLAG_TX_SENT;
            }
            MIE_PORT_UART_DEST => self.state.uart_dest = value,
            MIE_PORT_UART_LCR => {
                self.state.uart_lcr = value & !UART_LCR_FIFO_FLUSH;
                if value & UART_LCR_FIFO_FLUSH != 0 {
                    self.state.uart_in.clear();
                    self.state.uart_out.clear();
                    self.state.jvs_pending_reply.clear();
                    self.state.jvs_reply_at = None;
                    self.state.maple_flags |= MAPLE_FLAG_TX_SENT;
                }
            }
            MIE_PORT_IRQ_ENABLE => self.state.irq_enable = value & MIE_IRQ_MASK,
            MIE_PORT_MAPLE_LEVEL => {
                let level = value & 0x07;
                if level < MIE_IRQ_LEVELS {
                    self.state.maple_irq_level = level;
                }
            }
            MIE_PORT_IRQ_PENDING => {
                // Write-1-to-clear interrupt acknowledgement latch.
                self.state.irq_pending &= !(value & MIE_IRQ_MASK);
            }
            MIE_PORT_JVS_TX_CTRL => {
                let prev_enable = self.state.jvs_tx_ctrl & JVS_TX_ENABLE_BIT != 0;
                self.state.jvs_tx_ctrl = value & JVS_TX_ENABLE_BIT;
                if value & JVS_TX_FIFO_CLEAR_BIT != 0 {
                    self.state.uart_in.clear();
                    self.state.uart_out.clear();
                    self.state.jvs_pending_reply.clear();
                    self.state.jvs_reply_at = None;
                    self.state.maple_flags |= MAPLE_FLAG_TX_SENT;
                } else if (value & JVS_TX_COMMIT_BIT != 0)
                    || (prev_enable && (value & JVS_TX_ENABLE_BIT == 0))
                {
                    self.dispatch_uart_jvs_tx();
                }
            }
            MIE_PORT_JVS_SENSE => {
                self.state.jvs_sense_out = (value & JVS_SENSE_OUT_BIT) != 0;
            }
            _ => {}
        }
    }

    fn irq_asserted(&self) -> bool {
        self.highest_enabled_irq().is_some()
    }

    fn ack_irq_vector(&mut self) -> u8 {
        if let Some(level) = self.highest_enabled_irq() {
            MIE_IRQ_VECTOR_BASE.wrapping_add(level.wrapping_mul(2))
        } else {
            0xFF
        }
    }

    fn peek_mem(&self, addr: u16) -> u8 {
        match addr {
            MIE_ROM_BASE..=MIE_ROM_END => self.rom[usize::from(addr)],
            MIE_XFER_CTRL_ADDR => self.state.xfer_ctrl,
            MIE_XFER_LEN_M1_ADDR => self.state.xfer_len_m1,
            MIE_XFER_TOTAL_M1_ADDR => self.state.xfer_total_m1,
            MIE_XFER_CHUNK_IDX_ADDR => self.state.xfer_chunk_idx,
            MIE_STAGING_BASE..=MIE_STAGING_END => {
                self.state.staging[usize::from(addr - MIE_STAGING_BASE)]
            }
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
            MIE_PORT_GPIO_STATUS => self.compose_gpio5(),
            MIE_PORT_GPIO_BASE..=MIE_PORT_GPIO_END => {
                let idx = usize::from(port);
                (self.state.gpio_out[idx] & self.state.gpio_dir)
                    | (self.state.gpio_in[idx] & !self.state.gpio_dir)
            }
            MIE_PORT_GPIO_DIR => self.state.gpio_dir,
            MIE_PORT_ADC => {
                let sample = self.state.adc_values[usize::from(self.state.adc_channel & 0x07)];
                sample.to_be_bytes()[0]
            }
            MIE_PORT_UART_DATA => self.state.uart_in.peek().unwrap_or(0x00),
            MIE_PORT_UART_DEST => self.state.uart_dest,
            MIE_PORT_UART_LCR => self.state.uart_lcr,
            MIE_PORT_UART_LSR => self.compose_uart_lsr(),
            MIE_PORT_IRQ_ENABLE => self.state.irq_enable,
            MIE_PORT_MAPLE_LEVEL => self.state.maple_irq_level,
            MIE_PORT_IRQ_PENDING => self.state.irq_pending,
            MIE_PORT_JVS_TX_CTRL => self.state.jvs_tx_ctrl,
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

/// Serializable POD state of [`MieController`] (Z80 core + local bus + hardware).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct MieControllerState {
    #[id(1)]
    pub z80_clock: u64,
    #[id(2)]
    pub pending: Transaction,
    #[id(3)]
    pub cpu: Z80State,
    #[id(4)]
    pub hardware: MieHardwareState,
}

impl MieControllerState {
    /// Validate Z80 continuation, local transaction receipt and MIE hardware state.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any CPU, transaction or hardware
    /// invariant fails.
    pub fn validate(&self) -> Result<(), StateError> {
        self.hardware.validate()?;
        Z80::validate(&self.cpu, &MIE_Z80_CONFIG)?;
        let next = Z80::validate_transaction(&self.cpu, &self.pending, 0)?;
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
        eeproms: NaomiEeproms,
        jvs_bus: JvsBus,
    ) -> Result<Self, MieError> {
        let hw = MieHardware::new(config, program_rom, eeproms, jvs_bus)?;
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

    /// Advance the MIE Z80 controller until `arcade_now() >= target_now`.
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
        let mut cpu_state = *self.cpu.state();
        self.cpu.save_scalars(&mut cpu_state);
        MieControllerState {
            z80_clock: self.z80_clock,
            pending: self.pending,
            cpu: cpu_state,
            hardware: self.hw.save_state(),
        }
    }

    /// Validate and restore complete controller scalar state without mutating
    /// live state on error.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `state` fails validation.
    pub fn load_state(&mut self, state: &MieControllerState) -> Result<(), StateError> {
        state.validate()?;
        self.hw.load_state(&state.hardware)?;
        self.cpu.load_scalars(&state.cpu);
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
