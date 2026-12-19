// SPDX-License-Identifier: MPL-2.0
//! Neo Geo Pocket / Pocket Color wired link cable (NEOP-10021) and TMP95C061 SIO0
//! wire-level serial endpoint.
//!
//! # Used in
//!
//! Neo Geo Pocket (K1GE) and Neo Geo Pocket Color (K2GE), connected over the
//! 5-pin external communication port (`Ext.`) by the SNK Neo Geo Pocket Link
//! Cable (collector catalog number NEOP-10021, `single-source` \[5]) or by an
//! external black-box serial peer on the same pins (#1194, \[5]).
//!
//! # Overview
//!
//! Each handheld exposes TMP95C061 serial channel 0 (`SIO0`) and two console
//! flow/sense lines on its 5-pin top connector:
//!
//! - `TXD0` (SIO0 transmit output) crosses to the peer's `RXD0` (SIO0 receive input).
//! - `RXD0` (SIO0 receive input) receives the peer's `TXD0`.
//! - `RTS` (console register `$B2` bit 0, active low: `0` permits the peer to
//!   transmit, `1` pauses the peer) crosses to the peer's `CTS0` (`SC0MOD.6`
//!   hardware flow-control input) \[2]\[3]\[4].
//! - `CTS0` (TMP95C061 `P8.2` / `SC0MOD.6` input) receives the peer's `RTS` \[1]\[2]\[4].
//! - Link sense (`$B1` bit 2) reads `1` with no peer and `0` with a connected
//!   peer (`single-source` \[3]\[4], U-1357).
//! - Ground (`GND`) completes the 5-pin connector \[6].
//!
//! SNK's 1998 *Serial Communication Reference Manual* specifies 19,200 bit/s,
//! 8 data bits, no parity, 1 stop bit (8N1) with RTS/CTS flow control,
//! accessed through BIOS calls `$10`–`$1A` (`VECT_COMINIT` through
//! `VECT_COMGETBUFDATA`), backed by a 64-byte software ring buffer (`official`
//! \[2]\[3]). Some retail games, including *King of Fighters R-2*, are reported
//! to drive `SIO0` registers directly from their own interrupt handlers rather
//! than through the BIOS wrappers (`single-source` \[5]). Because this module
//! models the pins and `SIO0` registers directly, both BIOS-driven and
//! direct-register titles traverse the same contract.
//!
//! # Register / port map
//!
//! Addresses are hex on the main TLCS-900/H low I/O page (`official` \[1] pp.
//! 124–145, 182; console extensions `consensus`/`single-source` \[3]\[4]):
//!
//! ```text
//! Addr  Access  Reset      Register and fields (bits high to low)
//! 50    R/W     xx         SC0BUF: read RX holding byte (clears INTRX0 pending),
//!                          write TX holding byte (starts TX when idle & permitted)
//! 51    R/RW    x0000000b  SC0CR: RB8:7 (R), EVEN:6, PE:5, OERR:4 (R),
//!                          PERR:3 (R), FERR:2 (R), SCLKS:1, IOC:0.
//!                          Reading clears OERR, PERR and FERR.
//! 52    RW      x0000000b  SC0MOD: TB8:7, CTSE:6, RXE:5, WU:4, SM1..0:3..2, SC1..0:1..0
//! 53    RW      00         BR0CR: BR0CK:5..4 (fc/4,16,64,256), BR0S:3..0 (2..15, 0=16, 1=res)
//! B1    R       —          Bit 2: link sense (1 = idle / no peer, 0 = peer connected)
//! B2    RW      00         Bit 0: RTS output (0 = VECT_COMONRTS, 1 = VECT_COMOFFRTS)
//! ```
//!
//! Stock Color BIOS `VECT_COMINIT` writes `SC0MOD = $49` (8-bit UART, baud
//! generator, `CTSE = 1`, `RXE = 0`), `SC0CR = $00` (no parity), and
//! `BR0CR = $05` (`fc / 4 / 5 / 16` = 320 master ticks = 640 scheduler ticks
//! per bit = 19,200 bit/s at `fc = 6.144 MHz`), then sets `SC0MOD.5` (`RXE`)
//! separately on `VECT_COMRECIVESTART` (`official` for Color BIOS \[4]).
//!
//! # Behaviour and quirks
//!
//! 1. **Deterministic propagation delay (revision 1).** Both consoles run on
//!    the shared 12,288,000 Hz Pocket grid ([`crate::TICKS_PER_SECOND`]).
//!    Outgoing `TXD0` and `RTS` changes committed during tick `t` are batched
//!    once after all tick-`t` effects on both seats and delivered to the peer
//!    at `t + LINK_DELAY_TICKS` (`LINK_DELAY_TICKS = 1`). Both seats sample
//!    the same delivered snapshot before any change at `t`, so traversal order
//!    (`A` before `B` vs `B` before `A`) cannot alter any read, interrupt or
//!    state hash (`unknown` hardware propagation, deterministic model choice,
//!    U-1358).
//! 2. **UART framing and TX interrupt timing.** Start bit low (`0`), 7, 8 or 9
//!    data bits LSB-first, optional even/odd parity bit (7/8-bit modes when
//!    `SC0CR.5 = 1`), and one high stop bit (`1`). `SC0BUF` is double-buffered
//!    for transmit: writing `SC0BUF` loads the holding slot; when the shifter
//!    is idle and flow control permits (`SC0MOD.6 = 0` or delivered `CTS0 = 0`),
//!    the holding byte starts shifting immediately. `INTTX0` is requested
//!    entering the final stop bit (`official` \[1] pp. 126–143, \[4] §11),
//!    allowing the ISR to load the next byte for zero-gap back-to-back frames.
//!    A high `CTS0` stalls only the start of the next frame, never one already
//!    shifting (`official` \[1] p. 126, \[4] §11).
//! 3. **UART reception and majority sampling.** When `RXE` (`SC0MOD.5 = 1`) is
//!    set and the receiver is idle, a delivered high-to-low transition on
//!    `RXD0` begins a frame at 16× oversampling (one sub-bit equals `bit_period / 16`,
//!    an exact integer for all three TMP95C061 UART clock sources: 1 T2 match,
//!    `2 × divider × divisor` scheduler ticks for the baud generator, or 4
//!    scheduler ticks for internal φ1). Each bit takes the majority of
//!    samples 7, 8 and 9 of 16 (`official` \[1] pp. 137–145, \[4] §11). A high
//!    start-bit majority aborts as a false start. At sample 9 of the stop bit
//!    the receiver checks stop (`FERR`), parity (`PERR`), 9-bit wake filter
//!    (`SC0MOD.4`), and overrun (`OERR`: an unread byte in `SC0BUF` survives
//!    overrun, `official` \[1] p. 142, \[4] §11), raises `INTRX0`, and returns
//!    to idle ready for the next start edge.
//! 4. **Clock-source and gear independence.** Following \[4] §§10, 16, the
//!    baud generator uses one `fc` period per master tick (2 scheduler ticks),
//!    gated by `TRUN.7` (prescaler run), independent of CPU clock gear. SNK's
//!    1998 manual states that communication speed depends on clock gear without
//!    publishing a table; this stays provisional under U-1320 and U-1358.
//! 5. **Synchronous mode.** `SC0MOD[3:2] = 00` retains local 8-bit TX timing
//!    when `SC0CR.0 = 0` (internal clock) and stalls when `SC0CR.0 = 1`
//!    (external clock). No 5-pin wired-cable retail title is known to use
//!    synchronous mode; peer `SCLK0` wiring is U-1358.
//! 6. **Link-capable games.** Public SNK indices, product pages and manuals
//!    documented in \[5] and \[6] establish wired two-console cable support
//!    (`official`) for *King of Fighters R-2*, *Fatal Fury: First Contact*,
//!    *Samurai Shodown! 2*, *Neo Pocket Pro Baseball*, *Dive Alert* (Barn and
//!    Rebecca editions), *SNK vs. Capcom: The Match of the Millennium* (VS mode
//!    and *Card Fighters' Clash* album transfer), *SNK vs. Capcom: Card
//!    Fighters' Clash*, and *SNK vs. Capcom: Card Fighters 2 Expand Edition*.
//!    Community captures report single-byte probe loops (`0x91` in *King of
//!    Fighters R-2*, `0x92` in *Match of the Millennium*) while waiting in VS
//!    menus (`single-source` \[5]). Per-title protocol details and mono/Color
//!    interoperability are tracked in U-1359.
//! 7. **Black-box peer seam (#1194).** [`ConsoleOut`], [`PeerIn`],
//!    [`UartEndpoint`] and [`SerialPeer`] separate the handheld `SIO0` engine
//!    from what sits on the other end of the connector. A two-console session
//!    uses [`LinkCable`]; a future single-console black-box endpoint (such as
//!    the Dreamcast link adapter of #1194) can implement [`SerialPeer`] over
//!    the same pins without altering `System<Ngp>` standalone state or adding
//!    foreign hardware to `top-core`.
//!
//! # Known unknowns
//!
//! - U-1320 — Power gating, spare ADC inputs, link sense, Dreamcast cable,
//!   wireless unit and serial clock gear coupling.
//! - U-1357 — Physical NEOP-10021 wiring, `$B1.2` link-sense vs `CTS0`/`P8.2`
//!   relation, open-drain `ODE` and powered-off/STOP peer behavior.
//! - U-1358 — SIO0 propagation, `INTTX0`/`INTRX0`/`FERR` tick boundaries,
//!   overrun/read ties, synchronous mode and gear-coupled baud rates.
//! - U-1359 — Retail link-game protocols, direct-SIO0 vs BIOS-call titles,
//!   latency tolerances and NGP monochrome ↔ NGPC cross-model linking.
//!
//! # References
//!
//! 1. Toshiba, *TMP95C061 CMOS 16-bit Microcontrollers*, 1996, pp. 124–145, 182
//!    (official MCU data sheet; cited via `crates/top-core/src/ngp/mcu.rs`).
//! 2. SNK, *Serial Communication Reference Manual*, rel 1.0, 1998-12-09
//!    (official BIOS communication contract; cited via `crates/top-core/src/ngp/mod.rs`
//!    and `docs/research/ngp-dreamcast-link.md`).
//! 3. `TopEmu`, NGP system specification, `crates/top-core/src/ngp/mod.rs`
//!    (`//!` §§5, 8, 12).
//! 4. `TopEmu`, TMP95C061 MCU specification, `crates/top-core/src/ngp/mcu.rs`
//!    (`//!` §§10–11, 16, 19 and console wiring table).
//! 5. `TopEmu`, *NGPC to Dreamcast link cable* research note,
//!    `docs/research/ngp-dreamcast-link.md` (citations `[M1]`, `[S2]`, `[J1]`,
//!    `[L1]`, `[P1]`).
//! 6. `TopEmu`, *NGP wireless unit (NEOP21020)* research note,
//!    `docs/research/ngp-wireless-adapter.md` (SNK software indices 1999-10-26
//!    and 2000-01-21, citations `[2]`, `[5]`, `[8]`, `[9]`, `[10]`).

use top_state::Pod;

/// Revision of the deterministic wired link-cable and SIO0 wire model,
/// sealed into pair session identity and File manifests.
pub const LINK_MODEL_REVISION: u16 = 1;

/// Propagation delay across the wired link cable in NGP scheduler ticks
/// (12,288,000 Hz grid). Revision 1 uses one tick so simultaneous events on
/// seats A and B are strictly order-independent (U-1358).
pub const LINK_DELAY_TICKS: u64 = 1;

/// Maximum baud-rate generator sub-bit period: `2 * 256 * 16 = 8,192` ticks.
const MAX_SUB_BIT_TICKS: u32 = 8_192;
/// Maximum baud-rate generator full UART bit period: `16 * 8,192 = 131,072` ticks.
const MAX_BIT_TICKS: u32 = 16 * MAX_SUB_BIT_TICKS;
/// T2 matches per UART bit (one sub-bit equals one T2 match).
const T2_MATCHES_PER_BIT: u32 = 16;
/// Scheduler ticks per internal φ1 UART bit (16 × 4 = 64 ticks).
const PHI1_SUB_BIT_TICKS: u32 = 4;

/// Outgoing signals driven by one Pocket console onto its 5-pin `Ext.` port.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct ConsoleOut {
    /// SIO0 `TXD0` line level (`true` = high / idle, `false` = low / start or 0-bit).
    #[id(1)]
    pub tx: bool,
    /// Console `$B2.0` `RTS` output (`false` = low / peer may send, `true` = high / pause peer).
    #[id(2)]
    pub rts: bool,
}

impl ConsoleOut {
    /// Idle powered console output: `TXD0` high, `$B2.0` reset low.
    pub const IDLE: Self = Self {
        tx: true,
        rts: false,
    };
}

impl Default for ConsoleOut {
    fn default() -> Self {
        Self::IDLE
    }
}

/// Incoming signals delivered by the cable or a black-box peer to one console.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct PeerIn {
    /// SIO0 `RXD0` line level (`true` = high / idle).
    #[id(1)]
    pub rx: bool,
    /// SIO0 `CTS0` line level (`true` = high / stalls next TX when `SC0MOD.6 = 1`).
    #[id(2)]
    pub cts: bool,
    /// Console `$B1.2` link-sense input (`true` = high / no peer, `false` = low / peer present).
    #[id(3)]
    pub sense: bool,
}

impl PeerIn {
    /// Disconnected `Ext.` port: `RXD0` idle high, `CTS0` high (stalls
    /// flow-controlled TX), and `$B1.2` link sense high (U-1320, U-1357).
    pub const DISCONNECTED: Self = Self {
        rx: true,
        cts: true,
        sense: true,
    };

    /// Cold-boot connected peer: `RXD0` idle high, peer `RTS` low (`CTS0 = 0`),
    /// and `$B1.2` link sense low (peer present, U-1357).
    pub const CONNECTED_IDLE: Self = Self {
        rx: true,
        cts: false,
        sense: false,
    };
}

impl Default for PeerIn {
    fn default() -> Self {
        Self::DISCONNECTED
    }
}

/// Interrupt requests raised by [`UartEndpoint::elapse`] on a single step.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UartEvents {
    /// Request `INTTX0` (start of UART stop bit, or end of synchronous byte).
    pub tx_irq: bool,
    /// Request `INTRX0` (completed UART RX frame passing wake filter).
    pub rx_irq: bool,
}

/// Deterministic serial peer attached to one console's `SIO0` pins on the
/// 12,288,000 Hz NGP grid.
///
/// Two-console sessions (#310) wire two [`UartEndpoint`]s through [`LinkCable`].
/// A single-console black-box serial endpoint (#1194, e.g. a Dreamcast bridge
/// or scripted test peer) can implement this trait directly over the same pins.
pub trait SerialPeer {
    /// Next strictly future tick at which the peer itself changes an incoming pin.
    fn next_deadline(&self) -> Option<u64>;
    /// Deliver any peer pin transitions due at `at`, returning the settled pins
    /// visible to the console during tick `at`.
    fn deliver(&mut self, at: u64) -> PeerIn;
    /// Observe the console's settled outgoing pins after all changes at `at`,
    /// scheduling any peer reaction strictly after `at`.
    fn observe(&mut self, at: u64, out: ConsoleOut);
}

/// Clock source latched when a TX or RX frame starts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct ClockSource {
    /// `true` when stepped by T2 match pulses (`SC0MOD[1:0] == 0`).
    #[id(1)]
    pub timer: bool,
    /// `true` when driven by the baud-rate generator (`SC0MOD[1:0] == 1`, gated by `TRUN.7`).
    #[id(2)]
    pub generator: bool,
    /// Duration of one bit (TX) or one 1/16 sub-bit (RX), in scheduler ticks or T2 matches.
    #[id(3)]
    pub step: u32,
}

impl ClockSource {
    #[must_use]
    const fn valid(self, max_step: u32) -> bool {
        !(self.timer && self.generator)
            && self.step >= 1
            && self.step <= max_step
            && (!self.timer || self.step <= T2_MATCHES_PER_BIT)
    }

    #[must_use]
    const fn clocked(self, prescaler: bool) -> bool {
        !self.generator || prescaler
    }
}

/// An in-flight `SIO0` transmit frame.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct TxFrame {
    /// Packed frame bits LSB-first: start (`0`), data, optional parity, stop (`1`).
    #[id(1)]
    pub bits: u16,
    /// Total bit slots in the frame (`8` for sync, `9..=12` for UART).
    #[id(2)]
    pub total_bits: u8,
    /// Index of the bit currently driven onto `TXD0` (`0..total_bits`).
    #[id(3)]
    pub bit_index: u8,
    /// `true` for UART (requests `INTTX0` entering the stop bit), `false` for synchronous.
    #[id(4)]
    pub uart: bool,
    /// Remaining ticks (or T2 matches) in the current bit slot (`1..=clock.step`).
    #[id(5)]
    pub remaining: u32,
    /// Clock source latched when the frame began.
    #[id(6)]
    pub clock: ClockSource,
}

impl TxFrame {
    #[must_use]
    const fn valid(self) -> bool {
        self.clock.valid(MAX_BIT_TICKS)
            && self.remaining >= 1
            && self.remaining <= self.clock.step
            && self.bit_index < self.total_bits
            && if self.uart {
                self.total_bits >= 9 && self.total_bits <= 12
            } else {
                self.total_bits == 8
            }
    }

    #[must_use]
    const fn level(self) -> bool {
        (self.bits >> self.bit_index) & 1 != 0
    }
}

/// An in-flight `SIO0` UART receive frame (16× oversampling, majority of 7/8/9).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct RxFrame {
    /// Accumulated payload bits LSB-first (data bits, followed by optional parity).
    #[id(1)]
    pub bits: u16,
    /// Payload width (`7`, `8`, or `9`).
    #[id(2)]
    pub data_bits: u8,
    /// Parity bit enabled (`7`/`8`-bit mode with `SC0CR.5 = 1`).
    #[id(3)]
    pub parity_enabled: bool,
    /// Even parity (`SC0CR.6 = 1`) vs odd (`0`).
    #[id(4)]
    pub parity_even: bool,
    /// Bit index: `0` = start, `1..=data_bits` = data, optional parity, last = stop.
    #[id(5)]
    pub bit_index: u8,
    /// Sub-bit tick within the current bit (`0..16`). Samples at `7, 8, 9`.
    #[id(6)]
    pub sub_bit: u8,
    /// Count of high samples among sub-bit ticks 7, 8 and 9 (`0..=3`).
    #[id(7)]
    pub ones: u8,
    /// Remaining ticks (or T2 matches) until the next sub-bit boundary (`1..=clock.step`).
    #[id(8)]
    pub remaining: u32,
    /// Clock source latched on the start-bit falling edge (1/16 of one bit).
    #[id(9)]
    pub clock: ClockSource,
}

impl RxFrame {
    #[must_use]
    const fn stop_index(self) -> u8 {
        1 + self.data_bits + self.parity_enabled as u8
    }

    #[must_use]
    const fn valid(self) -> bool {
        self.clock.valid(MAX_SUB_BIT_TICKS)
            && self.remaining >= 1
            && self.remaining <= self.clock.step
            && matches!(self.data_bits, 7..=9)
            && !(self.data_bits == 9 && self.parity_enabled)
            && self.bit_index <= self.stop_index()
            && self.sub_bit < 16
            && self.ones <= 3
    }
}

/// One byte waiting in the `SC0BUF` transmit holding register.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct TxHolding {
    #[id(1)]
    pub byte: u8,
    /// Latched `SC0MOD.7` (`TB8`) for 9-bit UART frames.
    #[id(2)]
    pub tb8: bool,
}

/// Complete `SIO0` wire-level serial engine for one Pocket console.
///
/// Owns `SC0BUF` (`$50`), `SC0CR` (`$51`), `SC0MOD` (`$52`), `BR0CR` (`$53`),
/// the double-buffered TX shifter, and the 16× oversampled RX shifter.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct UartEndpoint {
    /// `SC0CR` (`$51`): `RB8`, `EVEN`, `PE`, `OERR`, `PERR`, `FERR`, `SCLKS`, `IOC`.
    #[id(1)]
    control: u8,
    /// `SC0MOD` (`$52`): `TB8`, `CTSE`, `RXE`, `WU`, `SM1..0`, `SC1..0`.
    #[id(2)]
    mode: u8,
    /// `BR0CR` (`$53`): `BR0CK` (`bits 5..4`) and `BR0S` (`bits 3..0`).
    #[id(3)]
    baud: u8,
    /// Transmit holding slot (`SC0BUF` write while shifter is busy or CTS stalled).
    #[id(4)]
    tx_holding: Option<TxHolding>,
    /// Active transmit shifter.
    #[id(5)]
    tx: Option<TxFrame>,
    /// Active receive shifter.
    #[id(6)]
    rx: Option<RxFrame>,
    /// Last received byte (`SC0BUF` readback).
    #[id(7)]
    rx_data: u8,
    /// `true` once a received byte is waiting in `rx_data` until CPU reads `SC0BUF`.
    #[id(8)]
    rx_unread: bool,
    /// Last delivered `RXD0` level, for falling-edge start-bit detection.
    #[id(9)]
    last_rx: bool,
}

impl Default for UartEndpoint {
    fn default() -> Self {
        Self::new()
    }
}

impl UartEndpoint {
    /// Cold power-on state: registers clear, TX idle high, RX idle waiting for
    /// a falling edge from high.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            control: 0,
            mode: 0,
            baud: 0,
            tx_holding: None,
            tx: None,
            rx: None,
            rx_data: 0,
            rx_unread: false,
            last_rx: true,
        }
    }

    /// Reset `SIO0` registers and shifters while preserving the live incoming
    /// `RXD0` wire level so a static low line does not spuriously trigger.
    pub const fn reset(&mut self, rx_level: bool) {
        *self = Self::new();
        self.last_rx = rx_level;
    }

    /// Validate all scalar invariants for savestate load checking.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.baud <= 63
            && match self.tx {
                Some(frame) => frame.valid(),
                None => true,
            }
            && match self.rx {
                Some(frame) => frame.valid() && (self.mode & 0x20 != 0),
                None => true,
            }
    }

    /// Current `TXD0` wire level driven by this console (`true` = high / idle).
    #[must_use]
    pub const fn tx_level(&self) -> bool {
        match self.tx {
            Some(frame) => frame.level(),
            None => true,
        }
    }

    /// Current outgoing connector pins given the console's `$B2.0` RTS latch.
    #[must_use]
    pub const fn output(&self, rts: bool) -> ConsoleOut {
        ConsoleOut {
            tx: self.tx_level(),
            rts,
        }
    }

    /// Side-effect-free register read for `$50..=$53`.
    #[must_use]
    pub const fn read(&self, addr: u8) -> u8 {
        match addr & 3 {
            0 => self.rx_data,
            1 => self.control,
            2 => self.mode,
            _ => self.baud,
        }
    }

    /// Commit read side effects for `$50..=$53`. Returns `true` when `INTRX0`
    /// pending should be cleared (reading `SC0BUF`).
    pub const fn commit_read(&mut self, addr: u8) -> bool {
        match addr & 3 {
            0 => {
                self.rx_unread = false;
                true
            }
            1 => {
                self.control &= !0x1c;
                false
            }
            _ => false,
        }
    }

    /// Commit a register write to `$50..=$53` given the currently delivered
    /// `CTS0` input level.
    pub fn write(&mut self, addr: u8, value: u8, cts: bool) {
        match addr & 3 {
            0 => {
                self.tx_holding = Some(TxHolding {
                    byte: value,
                    tb8: self.mode & 0x80 != 0,
                });
            }
            1 => self.control = (self.control & 0x9c) | (value & 0x63),
            2 => {
                self.mode = value;
                if value & 0x20 == 0 {
                    // Clearing RXE aborts any in-progress reception.
                    self.rx = None;
                }
            }
            _ => self.baud = value & 63,
        }
        self.try_start_tx(cts);
    }

    /// React to delivered peer pin levels at the current tick (after advancing
    /// timers/shifters to this tick and while the MCU clocks are not gated).
    pub fn on_pins(&mut self, pins: PeerIn) {
        let falling = self.last_rx && !pins.rx;
        self.last_rx = pins.rx;
        if falling && self.mode & 0x20 != 0 && self.rx.is_none() {
            self.start_rx();
        }
        self.try_start_tx(pins.cts);
    }

    /// Next scheduler-tick delta until a clocked TX or RX sub-step expires,
    /// or `u64::MAX` when idle or waiting solely on T2 matches / paused prescaler.
    #[must_use]
    pub fn next(&self, prescaler: bool) -> u64 {
        let tx = match self.tx {
            Some(frame) if !frame.clock.timer && frame.clock.clocked(prescaler) => {
                u64::from(frame.remaining)
            }
            _ => u64::MAX,
        };
        let rx = match self.rx {
            Some(frame) if !frame.clock.timer && frame.clock.clocked(prescaler) => {
                u64::from(frame.remaining)
            }
            _ => u64::MAX,
        };
        tx.min(rx)
    }

    /// Advance active TX and RX shifters by `delta` scheduler ticks (and one
    /// optional T2 match pulse), sampling `delivered` for any RX sample edge
    /// and checking `delivered.cts` if a TX frame finishes with a byte queued.
    pub fn elapse(
        &mut self,
        delta: u64,
        prescaler: bool,
        t2: bool,
        delivered: PeerIn,
    ) -> UartEvents {
        let mut events = UartEvents::default();
        if let Some(mut frame) = self.tx {
            if frame.clock.clocked(prescaler) {
                let step = if frame.clock.timer {
                    u32::from(t2)
                } else {
                    u32::try_from(delta).expect("serial TX deadline fits u32")
                };
                debug_assert!(step <= frame.remaining);
                frame.remaining -= step;
                if frame.remaining == 0 {
                    frame.bit_index += 1;
                    if frame.bit_index == frame.total_bits {
                        if !frame.uart {
                            events.tx_irq = true;
                        }
                        self.tx = None;
                        self.try_start_tx(delivered.cts);
                    } else {
                        if frame.uart && frame.bit_index == frame.total_bits - 1 {
                            // UART raises INTTX0 entering the stop bit.
                            events.tx_irq = true;
                        }
                        frame.remaining = frame.clock.step;
                        self.tx = Some(frame);
                    }
                } else {
                    self.tx = Some(frame);
                }
            }
        }
        if let Some(mut frame) = self.rx {
            if frame.clock.clocked(prescaler) {
                let step = if frame.clock.timer {
                    u32::from(t2)
                } else {
                    u32::try_from(delta).expect("serial RX deadline fits u32")
                };
                debug_assert!(step <= frame.remaining);
                frame.remaining -= step;
                if frame.remaining == 0 {
                    frame.sub_bit += 1;
                    if matches!(frame.sub_bit, 7..=9) && delivered.rx {
                        frame.ones += 1;
                    }
                    if frame.sub_bit == 9 {
                        let majority = frame.ones >= 2;
                        let stop_index = frame.stop_index();
                        if frame.bit_index == 0 {
                            if majority {
                                // False start bit: return to idle.
                                self.rx = None;
                                return events;
                            }
                        } else if frame.bit_index <= frame.data_bits {
                            if majority {
                                frame.bits |= 1 << (frame.bit_index - 1);
                            }
                        } else if frame.parity_enabled && frame.bit_index == frame.data_bits + 1 {
                            if majority {
                                frame.bits |= 1 << frame.data_bits;
                            }
                        } else if frame.bit_index == stop_index {
                            events.rx_irq |= self.finish_rx(frame, majority);
                            self.rx = None;
                            return events;
                        }
                    }
                    if frame.sub_bit == 16 {
                        frame.sub_bit = 0;
                        frame.ones = 0;
                        frame.bit_index += 1;
                    }
                    frame.remaining = frame.clock.step;
                    self.rx = Some(frame);
                } else {
                    self.rx = Some(frame);
                }
            }
        }
        events
    }

    fn finish_rx(&mut self, frame: RxFrame, stop_high: bool) -> bool {
        let ferr = !stop_high;
        let perr = if frame.parity_enabled {
            let mask = (1_u16 << frame.data_bits) - 1;
            let data_odd = (frame.bits & mask).count_ones() & 1 != 0;
            let rx_parity = (frame.bits >> frame.data_bits) & 1 != 0;
            let expected = if frame.parity_even {
                data_odd
            } else {
                !data_odd
            };
            rx_parity != expected
        } else {
            false
        };
        let rb8 = if frame.data_bits == 9 {
            (frame.bits >> 8) & 1 != 0
        } else if frame.parity_enabled {
            (frame.bits >> frame.data_bits) & 1 != 0
        } else {
            stop_high
        };
        // 9-bit wake-up filter (SC0MOD.4): discard frames with RB8 = 0.
        if frame.data_bits == 9 && self.mode & 0x10 != 0 && !rb8 {
            return false;
        }
        if self.rx_unread {
            // Unread byte survives overrun (TMP95C061 p. 142, MCU §11).
            self.control |= 0x10;
            return true;
        }
        let mask = if frame.data_bits == 7 { 0x7f } else { 0xff };
        self.rx_data = (frame.bits & mask) as u8;
        self.rx_unread = true;
        self.control = (self.control & 0x7f) | (u8::from(rb8) << 7);
        if perr {
            self.control |= 0x08;
        }
        if ferr {
            self.control |= 0x04;
        }
        true
    }

    fn baud_sub_bit(&self) -> Option<u32> {
        let divisor = match self.baud & 15 {
            0 => 16,
            1 => return None, // reserved
            n => u32::from(n),
        };
        let divider = 4_u32 << (2 * (self.baud >> 4));
        Some(2 * divider * divisor)
    }

    fn uart_clock(&self, sub_bit: bool) -> Option<ClockSource> {
        match self.mode & 3 {
            0 => Some(ClockSource {
                timer: true,
                generator: false,
                step: if sub_bit { 1 } else { T2_MATCHES_PER_BIT },
            }),
            1 => {
                let unit = self.baud_sub_bit()?;
                Some(ClockSource {
                    timer: false,
                    generator: true,
                    step: if sub_bit { unit } else { unit * 16 },
                })
            }
            2 => Some(ClockSource {
                timer: false,
                generator: false,
                step: if sub_bit {
                    PHI1_SUB_BIT_TICKS
                } else {
                    PHI1_SUB_BIT_TICKS * 16
                },
            }),
            _ => None,
        }
    }

    fn try_start_tx(&mut self, cts: bool) {
        if self.tx.is_some() || (self.mode & 0x40 != 0 && cts) {
            return;
        }
        let Some(holding) = self.tx_holding else {
            return;
        };
        let format = (self.mode >> 2) & 3;
        if format == 0 {
            // Synchronous 8-bit mode.
            if self.control & 1 != 0 {
                // External synchronous clock: no peer clock wired on the UART cable (U-1358).
                return;
            }
            let Some(unit) = self.baud_sub_bit() else {
                return;
            };
            let step = unit * 2;
            self.tx_holding = None;
            self.tx = Some(TxFrame {
                bits: u16::from(holding.byte),
                total_bits: 8,
                bit_index: 0,
                uart: false,
                remaining: step,
                clock: ClockSource {
                    timer: false,
                    generator: true,
                    step,
                },
            });
            return;
        }
        let Some(clock) = self.uart_clock(false) else {
            return;
        };
        self.tx_holding = None;
        let data_bits = 6 + format; // 7, 8, or 9
        let parity_enabled = format != 3 && self.control & 0x20 != 0;
        let parity_even = self.control & 0x40 != 0;
        let payload: u16 = match format {
            1 => u16::from(holding.byte & 0x7f),
            2 => u16::from(holding.byte),
            _ => u16::from(holding.byte) | (u16::from(holding.tb8) << 8),
        };
        // Bit 0 is the start bit (0), bits 1..=data_bits carry the payload.
        let mut bits = payload << 1;
        let mut cursor = 1 + data_bits;
        if parity_enabled {
            let odd = payload.count_ones() & 1 != 0;
            let parity = if parity_even { odd } else { !odd };
            bits |= u16::from(parity) << cursor;
            cursor += 1;
        }
        // Final stop bit (1).
        bits |= 1 << cursor;
        let total_bits = cursor + 1;
        self.tx = Some(TxFrame {
            bits,
            total_bits,
            bit_index: 0,
            uart: true,
            remaining: clock.step,
            clock,
        });
    }

    fn start_rx(&mut self) {
        let format = (self.mode >> 2) & 3;
        if format == 0 {
            return;
        }
        let Some(clock) = self.uart_clock(true) else {
            return;
        };
        let data_bits = 6 + format;
        let parity_enabled = format != 3 && self.control & 0x20 != 0;
        let parity_even = self.control & 0x40 != 0;
        self.rx = Some(RxFrame {
            bits: 0,
            data_bits,
            parity_enabled,
            parity_even,
            bit_index: 0,
            sub_bit: 0,
            ones: 0,
            remaining: clock.step,
            clock,
        });
    }

    /// Raw register snapshot for inspection and debugger viewers.
    #[must_use]
    pub const fn regs(&self) -> (u8, u8, u8) {
        (self.control, self.mode, self.baud)
    }

    /// Whether a byte is waiting in the TX holding slot.
    #[must_use]
    pub const fn tx_queued(&self) -> bool {
        self.tx_holding.is_some()
    }

    /// Whether an unread received byte is waiting in `SC0BUF`.
    #[must_use]
    pub const fn rx_unread(&self) -> bool {
        self.rx_unread
    }
}

/// A pin batch scheduled for delivery to one seat at `at`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct PendingPins {
    #[id(1)]
    pub at: u64,
    #[id(2)]
    pub pins: PeerIn,
}

/// Two-console NEOP-10021 crossover link cable connecting seats A (`0`) and B (`1`).
///
/// Crosses `A.TXD0 -> B.RXD0`, `B.TXD0 -> A.RXD0`, `A.RTS -> B.CTS0`, and
/// `B.RTS -> A.CTS0`, with [`LINK_DELAY_TICKS`] propagation delay on every
/// transition so both seats always observe an order-independent snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct LinkCable {
    /// Per-seat `SIO0` wire engines (`[A, B]`).
    #[id(1)]
    pub endpoints: [UartEndpoint; 2],
    /// Last settled outgoing pins driven by each seat (`[A, B]`).
    #[id(2)]
    outputs: [ConsoleOut; 2],
    /// Incoming pins currently delivered to each seat (`[A, B]`).
    #[id(3)]
    delivered: [PeerIn; 2],
    /// Next scheduled pin batch for each seat (`[A, B]`), if any.
    #[id(4)]
    pending: [Option<PendingPins>; 2],
}

impl Default for LinkCable {
    fn default() -> Self {
        Self::new()
    }
}

impl LinkCable {
    /// Both consoles connected and idle at cold boot (`t = 0`).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            endpoints: [UartEndpoint::new(); 2],
            outputs: [ConsoleOut::IDLE; 2],
            delivered: [PeerIn::CONNECTED_IDLE; 2],
            pending: [None; 2],
        }
    }

    /// Validate all endpoint and pending-delivery invariants.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.endpoints[0].valid() && self.endpoints[1].valid()
    }

    /// Validate all invariants at exclusive cut `cut`: every pending delivery
    /// must lie at or after `cut` (never already overdue).
    #[must_use]
    pub const fn valid_at(&self, cut: u64) -> bool {
        self.valid()
            && match self.pending[0] {
                Some(p) => p.at >= cut && p.at <= cut.saturating_add(LINK_DELAY_TICKS),
                None => true,
            }
            && match self.pending[1] {
                Some(p) => p.at >= cut && p.at <= cut.saturating_add(LINK_DELAY_TICKS),
                None => true,
            }
    }

    /// Next tick at which a scheduled cable delivery is due, if any.
    #[must_use]
    pub fn next_deadline(&self) -> Option<u64> {
        match (self.pending[0], self.pending[1]) {
            (Some(a), Some(b)) => Some(a.at.min(b.at)),
            (Some(a), None) => Some(a.at),
            (None, Some(b)) => Some(b.at),
            (None, None) => None,
        }
    }

    /// Incoming pins currently delivered to both seats (`[A, B]`).
    #[must_use]
    pub const fn delivered(&self) -> [PeerIn; 2] {
        self.delivered
    }

    /// Whether seat `seat` has a delivery due at `at`.
    #[must_use]
    pub const fn due(&self, seat: usize, at: u64) -> bool {
        match self.pending[seat] {
            Some(p) => p.at == at,
            None => false,
        }
    }

    /// Deliver any scheduled pin batches due at `at`. Returns `[changed_a, changed_b]`.
    pub fn deliver(&mut self, at: u64) -> [bool; 2] {
        let mut changed = [false; 2];
        for i in 0..2 {
            if let Some(batch) = self.pending[i] {
                if batch.at == at {
                    self.pending[i] = None;
                    changed[i] = self.delivered[i] != batch.pins;
                    self.delivered[i] = batch.pins;
                }
            }
        }
        changed
    }

    /// Compare each seat's settled outgoing pins after tick `at` against the
    /// previous tick and schedule crossed delivery to the peer at
    /// `at + LINK_DELAY_TICKS`.
    pub fn finish_tick(&mut self, at: u64, outputs: [ConsoleOut; 2]) {
        for src in 0..2 {
            let out = outputs[src];
            if out != self.outputs[src] {
                self.outputs[src] = out;
                let dst = 1 - src;
                let pins = PeerIn {
                    rx: out.tx,
                    cts: out.rts,
                    sense: false,
                };
                debug_assert!(self.pending[dst].is_none());
                self.pending[dst] = Some(PendingPins {
                    at: at.saturating_add(LINK_DELAY_TICKS),
                    pins,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drive a `LinkCable` forward in lockstep for `ticks` ticks with both
    /// consoles' prescalers running and the given RTS latches. Returns
    /// collected `(tx_irq_count, rx_bytes)` per seat.
    fn run_cable(
        cable: &mut LinkCable,
        rts: [bool; 2],
        start: u64,
        end: u64,
    ) -> ([usize; 2], [alloc::vec::Vec<u8>; 2]) {
        let mut tx_irqs = [0usize; 2];
        let mut rx_bytes = [alloc::vec::Vec::new(), alloc::vec::Vec::new()];
        let mut now = start;
        while now < end {
            let next_a = cable.endpoints[0].next(true).saturating_add(now);
            let next_b = cable.endpoints[1].next(true).saturating_add(now);
            let next_c = cable.next_deadline().unwrap_or(u64::MAX);
            let at = next_a.min(next_b).min(next_c).min(end);
            let delta = at - now;
            if delta > 1 {
                let pre = delta - 1;
                let old = cable.delivered();
                for i in 0..2 {
                    let ev = cable.endpoints[i].elapse(pre, true, false, old[i]);
                    if ev.tx_irq {
                        tx_irqs[i] += 1;
                    }
                    if ev.rx_irq {
                        rx_bytes[i].push(cable.endpoints[i].read(0x50));
                        cable.endpoints[i].commit_read(0x50);
                    }
                }
                now += pre;
            }
            if at == end {
                let rem = end - now;
                if rem > 0 {
                    let old = cable.delivered();
                    for i in 0..2 {
                        let ev = cable.endpoints[i].elapse(rem, true, false, old[i]);
                        if ev.tx_irq {
                            tx_irqs[i] += 1;
                        }
                        if ev.rx_irq {
                            rx_bytes[i].push(cable.endpoints[i].read(0x50));
                            cable.endpoints[i].commit_read(0x50);
                        }
                    }
                }
                break;
            }
            let step = at - now;
            cable.deliver(at);
            let delivered = cable.delivered();
            for i in 0..2 {
                if step > 0 {
                    let ev = cable.endpoints[i].elapse(step, true, false, delivered[i]);
                    if ev.tx_irq {
                        tx_irqs[i] += 1;
                    }
                    if ev.rx_irq {
                        rx_bytes[i].push(cable.endpoints[i].read(0x50));
                        cable.endpoints[i].commit_read(0x50);
                    }
                }
                cable.endpoints[i].on_pins(delivered[i]);
            }
            let outs = [
                cable.endpoints[0].output(rts[0]),
                cable.endpoints[1].output(rts[1]),
            ];
            cable.finish_tick(at, outs);
            now = at;
        }
        (tx_irqs, rx_bytes)
    }

    fn init_bios_uart(ep: &mut UartEndpoint, cts: bool) {
        // Color BIOS VECT_COMINIT + VECT_COMRECIVESTART: 19,200 bps 8N1, CTSE=1, RXE=1.
        ep.write(0x51, 0x00, cts);
        ep.write(0x52, 0x69, cts);
        ep.write(0x53, 0x05, cts);
    }

    #[test]
    fn full_duplex_19200_8n1_round_trip() {
        let mut cable = LinkCable::new();
        let d = cable.delivered();
        init_bios_uart(&mut cable.endpoints[0], d[0].cts);
        init_bios_uart(&mut cable.endpoints[1], d[1].cts);

        // Seat A sends 0x92, Seat B sends 0xA5 simultaneously.
        cable.endpoints[0].write(0x50, 0x92, d[0].cts);
        cable.endpoints[1].write(0x50, 0xa5, d[1].cts);
        let outs = [
            cable.endpoints[0].output(false),
            cable.endpoints[1].output(false),
        ];
        cable.finish_tick(0, outs);

        let (tx_irqs, rx_bytes) = run_cable(&mut cable, [false, false], 0, 8_000);
        assert_eq!(tx_irqs, [1, 1]);
        assert_eq!(rx_bytes[0], alloc::vec![0xa5]);
        assert_eq!(rx_bytes[1], alloc::vec![0x92]);
        assert_eq!(cable.endpoints[0].read(0x51) & 0x1c, 0);
        assert_eq!(cable.endpoints[1].read(0x51) & 0x1c, 0);
        assert!(cable.valid_at(8_000));
    }

    #[test]
    fn rts_cts_stalls_next_frame_until_released() {
        let mut cable = LinkCable::new();
        let d = cable.delivered();
        init_bios_uart(&mut cable.endpoints[0], d[0].cts);
        init_bios_uart(&mut cable.endpoints[1], d[1].cts);

        // Seat B raises RTS (VECT_COMOFFRTS) at t = 0.
        let outs = [
            cable.endpoints[0].output(false),
            cable.endpoints[1].output(true),
        ];
        cable.finish_tick(0, outs);
        let _ = run_cable(&mut cable, [false, true], 0, 10);
        assert!(cable.delivered()[0].cts);

        // Seat A queues 0x5A while CTS0 is high: must stall.
        let d = cable.delivered();
        cable.endpoints[0].write(0x50, 0x5a, d[0].cts);
        assert!(cable.endpoints[0].tx_queued());
        assert!(cable.endpoints[0].tx_level());
        let (tx_irqs, rx_bytes) = run_cable(&mut cable, [false, true], 10, 10_000);
        assert_eq!(tx_irqs, [0, 0]);
        assert!(rx_bytes[1].is_empty());

        // Seat B lowers RTS (VECT_COMONRTS) at t = 10_000: Seat A starts and delivers 0x5A.
        let outs = [
            cable.endpoints[0].output(false),
            cable.endpoints[1].output(false),
        ];
        cable.finish_tick(10_000, outs);
        let (tx_irqs, rx_bytes) = run_cable(&mut cable, [false, false], 10_000, 20_000);
        assert_eq!(tx_irqs, [1, 0]);
        assert_eq!(rx_bytes[1], alloc::vec![0x5a]);
    }

    #[test]
    fn overrun_preserves_unread_byte_and_sets_oerr() {
        let mut cable = LinkCable::new();
        let d = cable.delivered();
        init_bios_uart(&mut cable.endpoints[0], d[0].cts);
        init_bios_uart(&mut cable.endpoints[1], d[1].cts);

        // Send 0x11 and do NOT read SC0BUF on Seat B, then send 0x22.
        cable.endpoints[0].write(0x50, 0x11, d[0].cts);
        let outs = [
            cable.endpoints[0].output(false),
            cable.endpoints[1].output(false),
        ];
        cable.finish_tick(0, outs);

        // Step manually without consuming Seat B's RX byte.
        let mut now = 0_u64;
        let mut sent_second = false;
        while now < 16_000 {
            let next_a = cable.endpoints[0].next(true).saturating_add(now);
            let next_b = cable.endpoints[1].next(true).saturating_add(now);
            let next_c = cable.next_deadline().unwrap_or(u64::MAX);
            let at = next_a.min(next_b).min(next_c).min(16_000);
            if at == 16_000 {
                break;
            }
            let step = at - now;
            if step > 1 {
                let old = cable.delivered();
                for i in 0..2 {
                    cable.endpoints[i].elapse(step - 1, true, false, old[i]);
                }
                now += step - 1;
            }
            cable.deliver(at);
            let del = cable.delivered();
            let ev_a = cable.endpoints[0].elapse(at - now, true, false, del[0]);
            cable.endpoints[1].elapse(at - now, true, false, del[1]);
            for i in 0..2 {
                cable.endpoints[i].on_pins(del[i]);
            }
            if ev_a.tx_irq && !sent_second {
                cable.endpoints[0].write(0x50, 0x22, del[0].cts);
                sent_second = true;
            }
            let outs = [
                cable.endpoints[0].output(false),
                cable.endpoints[1].output(false),
            ];
            cable.finish_tick(at, outs);
            now = at;
        }
        // First byte 0x11 must survive overrun, and OERR (bit 4) must be set.
        assert_eq!(cable.endpoints[1].read(0x50), 0x11);
        assert_eq!(cable.endpoints[1].read(0x51) & 0x10, 0x10);
        // Reading SC0CR clears OERR.
        assert!(!cable.endpoints[1].commit_read(0x51));
        assert_eq!(cable.endpoints[1].read(0x51) & 0x10, 0);
    }

    #[test]
    fn parity_and_nine_bit_wake_filter() {
        let mut cable = LinkCable::new();
        let d = cable.delivered();
        // 7-bit even parity on both ends: SC0CR = 0x60 (PE=1, EVEN=1), SC0MOD = 0x65 (7-bit, RXE=1, CTSE=1, BRG).
        for i in 0..2 {
            cable.endpoints[i].write(0x51, 0x60, d[i].cts);
            cable.endpoints[i].write(0x52, 0x65, d[i].cts);
            cable.endpoints[i].write(0x53, 0x05, d[i].cts);
        }
        cable.endpoints[0].write(0x50, 0x55, d[0].cts);
        let outs = [
            cable.endpoints[0].output(false),
            cable.endpoints[1].output(false),
        ];
        cable.finish_tick(0, outs);
        let (_, rx) = run_cable(&mut cable, [false, false], 0, 8_000);
        assert_eq!(rx[1], alloc::vec![0x55]);
        assert_eq!(cable.endpoints[1].read(0x51) & 0x1c, 0);

        // 9-bit mode with wake filter on Seat B (SC0MOD = 0x7D -> RXE=1, WU=1, 9-bit, BRG).
        let mut cable = LinkCable::new();
        let d = cable.delivered();
        cable.endpoints[0].write(0x53, 0x05, d[0].cts);
        cable.endpoints[1].write(0x53, 0x05, d[1].cts);
        cable.endpoints[1].write(0x52, 0x7d, d[1].cts);
        // Send with TB8 = 0: must be filtered out by WU=1.
        cable.endpoints[0].write(0x52, 0x4d, d[0].cts);
        cable.endpoints[0].write(0x50, 0x33, d[0].cts);
        let outs = [
            cable.endpoints[0].output(false),
            cable.endpoints[1].output(false),
        ];
        cable.finish_tick(0, outs);
        let (_, rx) = run_cable(&mut cable, [false, false], 0, 8_000);
        assert!(rx[1].is_empty());

        // Send with TB8 = 1: must be delivered with RB8 = 1.
        let d = cable.delivered();
        cable.endpoints[0].write(0x52, 0xcd, d[0].cts);
        cable.endpoints[0].write(0x50, 0x77, d[0].cts);
        let outs = [
            cable.endpoints[0].output(false),
            cable.endpoints[1].output(false),
        ];
        cable.finish_tick(8_000, outs);
        let (_, rx) = run_cable(&mut cable, [false, false], 8_000, 16_000);
        assert_eq!(rx[1], alloc::vec![0x77]);
        assert_eq!(cable.endpoints[1].read(0x51) & 0x80, 0x80);
    }
}
