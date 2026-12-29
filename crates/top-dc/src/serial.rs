// SPDX-License-Identifier: MPL-2.0
//! # Sega Dreamcast SCIF serial connection point (`BRD-09`)
//!
//! **Used in:** Sega Dreamcast retail consoles (`HKT-3000`, `HKT-3020`,
//! `HKT-3030`; board revisions `VA0`, `VA1`, `VA2`).
//!
//! ## Overview
//!
//! The rear serial connector on the Dreamcast exposes the `SH7091` on-chip
//! serial interface with FIFOs (`SCIF`) at 3.3 V CMOS levels. This module
//! defines the board-level connection point between the processor's `SCIF`
//! pins and an external serial peer (Coder's Cable, console-to-console link
//! cable, or the Neo Geo Pocket handheld link cable) without introducing a
//! dependency from `top-dc` on `top-sh7750`. Consensus \[2]\[3].
//!
//! `top-machine-dc` owns both `top-sh7750::Scif` and `Board` and connects
//! them through [`SerialEndpoint`] and the non-breaking helpers on
//! [`crate::Board`]. Leaving the endpoint as [`EmptySerial`] preserves the
//! exact default idle state (`CTS2` low, `RxD2` high, transmitted bytes
//! dropped, no incoming data) with zero change to `Board`'s state layout.
//!
//! ## Signal and register map
//!
//! The connector carries four `SCIF` signals; the processor registers live in
//! internal area 7 (not on the board bus). Official \[1] ch. 16, secondary
//! \[2]\[3].
//!
//! | Signal / Register | Address / Pin | Direction (from DC) | Meaning |
//! |---|---|---|---|
//! | `TxD2` | Rear serial pin | Output | Serial transmit data; low between frames is break |
//! | `RxD2` | Rear serial pin | Input | Serial receive data; high is idle |
//! | `RTS2` | Rear serial pin | Output | Active-low request to send (low allows peer to transmit) |
//! | `CTS2` | Rear serial pin | Input | Active-low clear to send (low allows host to transmit) |
//! | `SCSMR2` | `FFE8_0000` | R/W | Frame format (7/8 bit, parity, stop) and prescaler |
//! | `SCBRR2` | `FFE8_0004` | R/W | Bit-rate divider |
//! | `SCSCR2` | `FFE8_0008` | R/W | Interrupt enables, `TE`, `RE`, `CKE1` |
//! | `SCFTDR2` | `FFE8_000C` | W | 16-byte transmit FIFO |
//! | `SCFSR2` | `FFE8_0010` | R/W | Status flags (`ER`, `TEND`, `TDFE`, `BRK`, `RDF`, `DR`) |
//! | `SCFRDR2` | `FFE8_0014` | R | 16-byte receive FIFO |
//! | `SCFCR2` | `FFE8_0018` | R/W | FIFO triggers, `MCE`, FIFO resets, `LOOP` |
//! | `SCFDR2` | `FFE8_001C` | R | Transmit and receive FIFO byte counts |
//! | `SCSPTR2` | `FFE8_0020` | R/W | Direct pin control / observation (`RTS2`, `CTS2`, `TxD2`, `RxD2`) |
//! | `SCLSR2` | `FFE8_0024` | R/W | Overrun error (`ORER`) |
//!
//! ## Behaviour and quirks
//!
//! 1. **Logic polarity.** `RTS2` and `CTS2` are active-low: `false` (low)
//!    permits transmission and `true` (high) pauses the sender. `TxD2` and
//!    `RxD2` idle high (`true`); holding `TxD2` low signals a break. Official
//!    \[1] §16.3, matching `top-sh7750::scif` \[4].
//! 2. **Unattached port.** [`EmptySerial`] reports `CTS2` low (`false`) and
//!    `RxD2` high (`true`) so an unattached board matches the power-on pin
//!    state of `top-sh7750::scif::Scif::new` \[4] exactly (choice pending
//!    hardware measurement of the open rear connector, `U-1320`).
//! 3. **Loopback plug.** [`LoopbackSerial`] wires `TxD2` back to `RxD2` and
//!    `RTS2` back to `CTS2` like an external loopback jumper, with a bounded
//!    FIFO queue (default 64 bytes) and deterministic drop counting.
//! 4. **Side-effect-free inspection.** [`SerialEndpoint::peek_receive`] and
//!    [`SerialEndpoint::peek_break`] inspect queued incoming state without
//!    popping bytes or clearing flags.
//! 5. **Determinism.** Byte transfer and [`SerialEndpoint::advance`] operate
//!    strictly on caller-supplied emulated time (nanoseconds) and ordered
//!    queues; no wall clock, randomness, or host I/O enters `top-dc`.
//! 6. **SH-4 variant nuance.** That the `SH7091` `SCIF` matches the original
//!    `SH7750` (rather than `SH7750S`) transmit triggers and `RTS2` trigger
//!    is medium confidence (`U-5203`).
//! 7. **Link-cable framing.** The board does not interpret link payloads
//!    (such as `0xFF`-delimited Neo Geo Pocket frames); the guest owns every
//!    byte. Consensus \[3].
//!
//! ## Known unknowns
//!
//! - `U-1320`: handheld/cable line-driver polarity, pinout, and pull state on
//!   an unconnected serial jack.
//! - `U-5203`: `SH7091` `SCIF` differences relative to the `SH7750` manual.
//! - `U-5204`: observable `SH-4` peripheral timing relative to bus clocks.
//! - `U-5291`: exact bit-level rise/fall skew on the rear 3.3 V connector and
//!   whether retail titles require hardware `CTS2`/`RTS2` pacing beyond byte
//!   ordering.
//!
//! ## References
//!
//! 1. Renesas, *`SH7750`, `SH7750S`, `SH7750R` Group User's Manual: Hardware*,
//!    `R01UH0456EJ0702` rev. 7.02, chapter 16 (`SCIF`).
//! 2. Marcus Comstedt, "Dreamcast Programming — PC Serial Adaptor",
//!    <https://mc.pp.se/dc/serifc.html>.
//! 3. `docs/research/ngp-dreamcast-link.md` (lines 1–152) and
//!    `docs/research/dc/plan.md` decision `D19`.
//! 4. `crates/top-sh7750/src/scif.rs` (lines 1–626): `Scif::new`, `cts`,
//!    `rts`, `txd`, `receive`, and `receive_break` contracts.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// Default queue capacity of [`LoopbackSerial`], in bytes.
pub const DEFAULT_LOOPBACK_CAPACITY: usize = 64;

const LINE_RTS: u8 = 1 << 0;
const LINE_CTS: u8 = 1 << 1;
const LINE_TXD: u8 = 1 << 2;
const LINE_RXD: u8 = 1 << 3;

/// Line-level errors attached to a single received serial frame.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SerialErrors {
    /// Stop bit sampled low.
    pub framing: bool,
    /// Parity bit did not match the configured parity mode.
    pub parity: bool,
}

impl SerialErrors {
    /// No framing or parity error.
    pub const NONE: Self = Self {
        framing: false,
        parity: false,
    };

    /// Whether either framing or parity failed.
    #[must_use]
    pub const fn any(self) -> bool {
        self.framing || self.parity
    }
}

/// One byte carried across the serial connection point with its frame errors.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SerialByte {
    /// Data byte (7 or 8 significant bits per `SCSMR2`).
    pub byte: u8,
    /// Framing and parity status sampled at the stop bit.
    pub errors: SerialErrors,
}

impl SerialByte {
    /// Constructs a clean byte with no framing or parity error.
    #[must_use]
    pub const fn ok(byte: u8) -> Self {
        Self {
            byte,
            errors: SerialErrors::NONE,
        }
    }

    /// Constructs a byte with explicit framing/parity error flags.
    #[must_use]
    pub const fn with_errors(byte: u8, errors: SerialErrors) -> Self {
        Self { byte, errors }
    }
}

/// Snapshot of the four hardware serial control/data lines.
///
/// `RTS2` and `CTS2` are active-low (`false` allows transmission).
/// `TxD2` and `RxD2` idle high (`true`). Packed into one byte so callers
/// observe all four pins atomically without boolean-field clutter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SerialLines(u8);

impl SerialLines {
    /// Default idle snapshot: `RTS2` low, `CTS2` low, `TxD2` high, `RxD2` high.
    pub const IDLE: Self = Self(LINE_TXD | LINE_RXD);

    /// Creates a snapshot from a raw four-bit pin mask.
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & (LINE_RTS | LINE_CTS | LINE_TXD | LINE_RXD))
    }

    /// Returns a copy with `RTS2` set to `high`.
    #[must_use]
    pub const fn with_rts(self, high: bool) -> Self {
        self.with_pin(LINE_RTS, high)
    }

    /// Returns a copy with `CTS2` set to `high`.
    #[must_use]
    pub const fn with_cts(self, high: bool) -> Self {
        self.with_pin(LINE_CTS, high)
    }

    /// Returns a copy with `TxD2` set to `high`.
    #[must_use]
    pub const fn with_txd(self, high: bool) -> Self {
        self.with_pin(LINE_TXD, high)
    }

    /// Returns a copy with `RxD2` set to `high`.
    #[must_use]
    pub const fn with_rxd(self, high: bool) -> Self {
        self.with_pin(LINE_RXD, high)
    }

    const fn with_pin(self, mask: u8, high: bool) -> Self {
        if high {
            Self(self.0 | mask)
        } else {
            Self(self.0 & !mask)
        }
    }

    /// Host `RTS2` output level (`false` = low = peer may send).
    #[must_use]
    pub const fn rts(self) -> bool {
        self.0 & LINE_RTS != 0
    }

    /// Peer `CTS2` input level (`false` = low = host may send).
    #[must_use]
    pub const fn cts(self) -> bool {
        self.0 & LINE_CTS != 0
    }

    /// Host `TxD2` output level (`false` = low = break).
    #[must_use]
    pub const fn txd(self) -> bool {
        self.0 & LINE_TXD != 0
    }

    /// Peer `RxD2` input level (`true` = high = idle).
    #[must_use]
    pub const fn rxd(self) -> bool {
        self.0 & LINE_RXD != 0
    }

    /// Returns the raw four-bit pin mask.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }
}

impl Default for SerialLines {
    fn default() -> Self {
        Self::IDLE
    }
}

/// Deterministic peer attached to the Dreamcast's rear `SCIF` connector.
///
/// Implementations must be deterministic and free of wall-clock calls,
/// randomness, or thread timing inside the emulation core.
pub trait SerialEndpoint {
    /// Delivers one byte shifted out by the host `SCIF` on `TxD2`.
    fn transmit(&mut self, byte: u8);

    /// Removes and returns the next incoming byte on `RxD2`, if ready.
    fn poll_receive(&mut self) -> Option<SerialByte>;

    /// Side-effect-free inspection of the next incoming byte on `RxD2`.
    fn peek_receive(&self) -> Option<SerialByte>;

    /// Current `CTS2` input level presented by the peer (`false` = low = clear).
    fn cts(&self) -> bool {
        false
    }

    /// Current `RxD2` line level presented by the peer (`true` = high = idle).
    fn rxd(&self) -> bool {
        true
    }

    /// Observes the host `RTS2` output level (`false` = low = ready to receive).
    fn set_rts(&mut self, _high: bool) {}

    /// Observes the host `TxD2` line level (`false` = low = break).
    fn set_txd(&mut self, _high: bool) {}

    /// Notifies the peer that the host held `TxD2` low for a break condition.
    fn receive_break(&mut self) {}

    /// Removes and returns whether the peer asserted a break condition.
    fn poll_break(&mut self) -> bool {
        false
    }

    /// Side-effect-free inspection of whether a break condition is pending.
    fn peek_break(&self) -> bool {
        false
    }

    /// Advances the peer by `nanoseconds` of emulated time.
    fn advance(&mut self, _nanoseconds: u64) {}

    /// Resets endpoint buffers and transient line state on console reset.
    fn reset(&mut self) {}
}

/// Default unattached serial port.
///
/// Drops transmitted bytes, yields no received data, and keeps `CTS2` low and
/// `RxD2` high to match `top-sh7750::scif::Scif::new` power-on defaults (quirk
/// 2, `U-1320`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EmptySerial;

impl SerialEndpoint for EmptySerial {
    fn transmit(&mut self, _byte: u8) {}

    fn poll_receive(&mut self) -> Option<SerialByte> {
        None
    }

    fn peek_receive(&self) -> Option<SerialByte> {
        None
    }
}

/// Deterministic loopback plug tying `TxD2` to `RxD2` and `RTS2` to `CTS2`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoopbackSerial {
    queue: VecDeque<SerialByte>,
    capacity: usize,
    dropped: u64,
    rts_to_cts: bool,
    txd_level: bool,
    pending_break: bool,
}

impl Default for LoopbackSerial {
    fn default() -> Self {
        Self::new()
    }
}

impl LoopbackSerial {
    /// Creates a loopback plug with [`DEFAULT_LOOPBACK_CAPACITY`] bytes of queue.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_LOOPBACK_CAPACITY)
    }

    /// Creates a loopback plug with an explicit bounded queue capacity.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            queue: VecDeque::with_capacity(capacity),
            capacity,
            dropped: 0,
            rts_to_cts: false,
            txd_level: true,
            pending_break: false,
        }
    }

    /// Number of bytes waiting to be received by the host.
    #[must_use]
    pub fn pending_len(&self) -> usize {
        self.queue.len()
    }

    /// Whether the loopback queue is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Number of transmitted bytes dropped because the queue was full.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Current observed pin levels (`CTS2` mirrors `RTS2`, `RxD2` mirrors `TxD2`).
    #[must_use]
    pub const fn lines(&self) -> SerialLines {
        SerialLines::IDLE
            .with_rts(self.rts_to_cts)
            .with_cts(self.rts_to_cts)
            .with_txd(self.txd_level)
            .with_rxd(self.txd_level)
    }

    /// Clears queued bytes, pending break, and drop count.
    pub fn clear(&mut self) {
        self.queue.clear();
        self.dropped = 0;
        self.pending_break = false;
    }

    /// Injects a clean byte directly into the receive side.
    pub fn inject(&mut self, byte: u8) -> bool {
        self.inject_with_errors(byte, SerialErrors::NONE)
    }

    /// Injects a byte with explicit framing/parity error flags.
    pub fn inject_with_errors(&mut self, byte: u8, errors: SerialErrors) -> bool {
        if self.capacity == 0 || self.queue.len() >= self.capacity {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        self.queue.push_back(SerialByte::with_errors(byte, errors));
        true
    }
}

impl SerialEndpoint for LoopbackSerial {
    fn transmit(&mut self, byte: u8) {
        let _ = self.inject(byte);
    }

    fn poll_receive(&mut self) -> Option<SerialByte> {
        self.queue.pop_front()
    }

    fn peek_receive(&self) -> Option<SerialByte> {
        self.queue.front().copied()
    }

    fn cts(&self) -> bool {
        self.rts_to_cts
    }

    fn rxd(&self) -> bool {
        self.txd_level
    }

    fn set_rts(&mut self, high: bool) {
        self.rts_to_cts = high;
    }

    fn set_txd(&mut self, high: bool) {
        self.txd_level = high;
    }

    fn receive_break(&mut self) {
        self.pending_break = true;
    }

    fn poll_break(&mut self) -> bool {
        core::mem::take(&mut self.pending_break)
    }

    fn peek_break(&self) -> bool {
        self.pending_break
    }

    fn reset(&mut self) {
        self.clear();
        self.rts_to_cts = false;
        self.txd_level = true;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RxEvent {
    Byte(SerialByte),
    Break,
}

/// Scripted capture/replay serial endpoint for console harnesses and tests.
///
/// Captures every transmitted byte into a log and serves preloaded incoming
/// bytes and optional error/break events in strict FIFO order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BufferSerial {
    tx: Vec<u8>,
    rx: VecDeque<RxEvent>,
    lines: SerialLines,
    tx_breaks: u64,
}

impl Default for BufferSerial {
    fn default() -> Self {
        Self::new()
    }
}

impl BufferSerial {
    /// Creates an empty endpoint with `CTS2` low (ready) and `RxD2` high (idle).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            tx: Vec::new(),
            rx: VecDeque::new(),
            lines: SerialLines::IDLE,
            tx_breaks: 0,
        }
    }

    /// Creates an endpoint preloaded with incoming bytes for the host `SCIF`.
    #[must_use]
    pub fn from_rx(bytes: &[u8]) -> Self {
        let mut endpoint = Self::new();
        endpoint.push_rx_bytes(bytes);
        endpoint
    }

    /// Queues one clean incoming byte for the host `SCIF`.
    pub fn push_rx(&mut self, byte: u8) {
        self.rx.push_back(RxEvent::Byte(SerialByte::ok(byte)));
    }

    /// Queues a slice of clean incoming bytes in order.
    pub fn push_rx_bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.push_rx(byte);
        }
    }

    /// Queues an incoming byte with explicit framing/parity flags.
    pub fn push_rx_with_errors(&mut self, byte: u8, errors: SerialErrors) {
        self.rx
            .push_back(RxEvent::Byte(SerialByte::with_errors(byte, errors)));
    }

    /// Queues a break condition in FIFO order with incoming bytes.
    pub fn push_break(&mut self) {
        self.rx.push_back(RxEvent::Break);
    }

    /// Drives the peer's `CTS2` output toward the host (`false` = clear to send).
    pub const fn set_cts(&mut self, high: bool) {
        self.lines = self.lines.with_cts(high);
    }

    /// Drives the peer's `RxD2` line level toward the host (`true` = idle).
    pub const fn set_rxd(&mut self, high: bool) {
        self.lines = self.lines.with_rxd(high);
    }

    /// Borrowed view of all bytes transmitted by the host so far.
    #[must_use]
    pub fn tx_bytes(&self) -> &[u8] {
        &self.tx
    }

    /// Drains and returns all bytes transmitted by the host so far.
    pub fn take_tx(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.tx)
    }

    /// Number of queued incoming events (bytes and breaks) waiting to be polled.
    #[must_use]
    pub fn rx_len(&self) -> usize {
        self.rx.len()
    }

    /// Whether no incoming events are queued.
    #[must_use]
    pub fn rx_is_empty(&self) -> bool {
        self.rx.is_empty()
    }

    /// Number of break notifications received from the host `SCIF`.
    #[must_use]
    pub const fn tx_breaks(&self) -> u64 {
        self.tx_breaks
    }

    /// Snapshot of all four serial lines as observed by this endpoint.
    #[must_use]
    pub const fn lines(&self) -> SerialLines {
        self.lines
    }

    /// Clears captured TX bytes, queued RX events, and break counters.
    pub fn clear(&mut self) {
        self.tx.clear();
        self.rx.clear();
        self.tx_breaks = 0;
    }
}

impl SerialEndpoint for BufferSerial {
    fn transmit(&mut self, byte: u8) {
        self.tx.push(byte);
    }

    fn poll_receive(&mut self) -> Option<SerialByte> {
        if !matches!(self.rx.front(), Some(RxEvent::Byte(_))) {
            return None;
        }
        match self.rx.pop_front() {
            Some(RxEvent::Byte(frame)) => Some(frame),
            Some(RxEvent::Break) | None => None,
        }
    }

    fn peek_receive(&self) -> Option<SerialByte> {
        match self.rx.front() {
            Some(RxEvent::Byte(frame)) => Some(*frame),
            Some(RxEvent::Break) | None => None,
        }
    }

    fn cts(&self) -> bool {
        self.lines.cts()
    }

    fn rxd(&self) -> bool {
        self.lines.rxd()
    }

    fn set_rts(&mut self, high: bool) {
        self.lines = self.lines.with_rts(high);
    }

    fn set_txd(&mut self, high: bool) {
        self.lines = self.lines.with_txd(high);
    }

    fn receive_break(&mut self) {
        self.tx_breaks = self.tx_breaks.saturating_add(1);
    }

    fn poll_break(&mut self) -> bool {
        if !matches!(self.rx.front(), Some(RxEvent::Break)) {
            return false;
        }
        let _ = self.rx.pop_front();
        true
    }

    fn peek_break(&self) -> bool {
        matches!(self.rx.front(), Some(RxEvent::Break))
    }

    fn reset(&mut self) {
        self.clear();
        self.lines = SerialLines::IDLE;
    }
}
