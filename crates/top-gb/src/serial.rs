// SPDX-License-Identifier: MPL-2.0
//! Game Boy serial I/O — SM83 SB, SC and link-port signals.
//!
//! # Used in
//!
//! DMG, MGB, SGB/SGB2 and CGB 0–E, plus the later AGB compatibility host.
//! SGB has the registers internally. The original SGB has no external link
//! jack, while SGB2 exposes one. \[1]\[2]
//!
//! # Overview
//!
//! An eight-bit bidirectional shift register sends its most significant bit
//! first with a locally generated clock or an incoming clock. A board
//! endpoint exchanges the outgoing and incoming bit at a timestamped clock
//! event. Pair scheduling, electrical link timing, IR and the Printer
//! protocol belong to R-LINK (#769). \[1]\[3]
//!
//! # Register / port map
//!
//! ```text
//! Address  Register  Read                           Write
//! FF01     SB        Live 8-bit shift register      Replace the live byte
//! FF02     SC        $7E | (control & $81), mono    7 arm, 0 internal clock
//! FF02     SC        $7C | (control & $83), CGB     7 arm, 1 fast, 0 internal
//! ```
//!
//! Here mono includes CGB/AGB compatibility mode. SC bit 1 reads 1 and
//! has no effect after compatibility-mode control writes. The initial raw
//! SC latch across handover is covered by the board table. \[1]\[3]
//!
//! # Behaviour and quirks
//!
//! 1. **Shift and complete** (consensus \[1]\[3]\[4]). While armed, each bit event
//!    presents the old SB bit 7 and shifts incoming data into bit 0. SB
//!    reads expose partial progress. The eighth event commits the received
//!    byte, clears SC bit 7 and requests IF bit 3 at that event. IE and IME
//!    only gate dispatch to $0058. Internal clock with an idle disconnected
//!    input shifts in ones. External clock waits indefinitely for eight
//!    supplied events, with no autonomous shift or IRQ.
//!
//! 2. **Internal clock rate** (consensus \[1]\[3]\[4]). These rates use the
//!    nominal 4.194304 MHz base; SGB scales with its host clock. Double
//!    speed doubles both rates without changing CPU T-cycles per bit.
//!
//!    ```text
//!    Mode     T-cycles/bit   normal Hz   double Hz
//!    Slow            512        8192       16384
//!    Fast             16      262144      524288
//!    ```
//!
//! 3. **Clock phase** (single-source (`SameBoy`) \[3], boot-phase test \[5]).
//!    Use divider bit 7 (slow) or 2 (fast) in CPU T-cycle units. Every falling
//!    edge toggles the local serial clock phase, including while idle or
//!    externally clocked. An armed internal transfer shifts on the local
//!    high-to-low toggle. A reset of DIV can therefore supply an early
//!    toggle. SC writes preserve the divider phase, reset the bit count,
//!    and drive a high local phase low under the **old** SC control before
//!    latching the new control and tap. This may clock one old-transfer bit.
//!    A clear bit 7 disarms subsequent shifts. Keep divider phase, serial
//!    phase, SB, SC and progress in the board's deterministic state.
//!
//! 4. **Source switch and STOP** (single-source (`SameBoy`) \[3]). External
//!    bit events are consumed only while armed and in external clock mode.
//!    Internal bit timing follows the divider across HALT, true STOP and
//!    a speed-switch reset. U-2045 tracks the exact electrical edge and
//!    simultaneous control/clock writes. R-LINK supplies external bit
//!    events and defines simultaneous endpoint ordering.
//!
//! # Known unknowns
//!
//! - U-2045 — Serial divider phase on unusual writes, external edges and disconnect transients.
//! - U-2000/U-2001 — STOP entry and speed-switch clock gating.
//!
//! # References
//!
//! 1. gbdev, [Pan Docs](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b)
//!    at `728441ad545534989550d3f6c39782af43800b3b`,
//!    `src/Serial_Data_Transfer_(Link_Cable).md:12–95`.
//! 2. Joonas Javanainen, [Game Boy: Complete Technical Reference](https://github.com/Gekkio/gb-ctr/tree/8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21)
//!    at `8a7a0128e6cf3ca59cdfdf802d08cf9c53c01d21`,
//!    `chapter/console/intro.typ:25–45`, `chapter/console/clocks.typ:14–24`.
//! 3. Lior Halphon, [SameBoy](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d)
//!    at `ea667ad79aa28409f034b1fd6da7304e1844750d`, `Core/timing.c:238–323`,
//!    `Core/memory.c:1745–1763`, `Core/gb.c:1350–1385,1742–1743`.
//! 4. mGBA authors, [mGBA](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195)
//!    at `568c431e0dbd32c1a1ef24230a423d6414178195`, `src/gb/sio.c:14–105`.
//! 5. Joonas Javanainen, [Mooneye Test Suite](https://github.com/Gekkio/mooneye-test-suite/tree/8d742b9d55055f6878a2f3017e0ccf2234cd692c)
//!    at `8d742b9d55055f6878a2f3017e0ccf2234cd692c`,
//!    `acceptance/serial/boot_sclk_align-dmgABCmgb.s:21–30`.

use top_state::{MemBlock, Pod, StateError, Stateful};

/// Deterministic state of the standalone Game Boy serial endpoint (`SB`/`SC`).
///
/// External clock events (`clock_external_bit`) and `incoming_line` provide the
/// clean seam for `#818` pair link and printer attachments.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct GbSerialState {
    /// Live 8-bit shift register (`$FF01`).
    #[id(1)]
    pub sb: u8,
    /// Control latch (`$FF02`): bit 7 arm, bit 1 CGB fast clock, bit 0 internal clock.
    #[id(2)]
    pub sc: u8,
    /// Local divider-derived serial clock flip-flop (toggles on selected divider falling edges).
    #[id(3)]
    pub clock_phase: bool,
    /// Number of bits shifted in the active transfer (`0..=7`).
    #[id(4)]
    pub bits_shifted: u8,
    /// In-flight MSB-first transmitted bits for pair link / test inspection.
    #[id(5)]
    pub outgoing_byte: u8,
    /// Most recent completed transmitted byte.
    #[id(6)]
    pub last_completed_tx: u8,
    /// Total completed 8-bit transfers since reset.
    #[id(7)]
    pub completed_count: u64,
    /// Current incoming `SIN` level (`true` when disconnected/idle high, shifting in `$FF`).
    #[id(8)]
    pub incoming_line: bool,
}

impl GbSerialState {
    /// Cold power-on serial state (disconnected port pulls `SIN` high).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            sb: 0x00,
            sc: 0x00,
            clock_phase: false,
            bits_shifted: 0,
            outgoing_byte: 0x00,
            last_completed_tx: 0x00,
            completed_count: 0,
            incoming_line: true,
        }
    }

    /// Post-boot handover serial state with divider-aligned `clock_phase`.
    #[must_use]
    pub const fn handover(clock_phase: bool) -> Self {
        Self {
            sb: 0x00,
            sc: 0x00,
            clock_phase,
            bits_shifted: 0,
            outgoing_byte: 0x00,
            last_completed_tx: 0x00,
            completed_count: 0,
            incoming_line: true,
        }
    }

    /// Read `$FF01` (`SB`).
    #[must_use]
    pub const fn read_sb(&self) -> u8 {
        self.sb
    }

    /// Write `$FF01` (`SB`).
    pub const fn write_sb(&mut self, value: u8) {
        self.sb = value;
    }

    /// Read `$FF02` (`SC`), applying the monochrome/compat (`$7E`) or native CGB (`$7C`) mask.
    #[must_use]
    pub const fn read_sc(&self, native_cgb: bool) -> u8 {
        if native_cgb {
            0x7c | (self.sc & 0x83)
        } else {
            0x7e | (self.sc & 0x81)
        }
    }

    /// Whether the endpoint currently selects the CGB fast serial divider tap (bit 2).
    #[must_use]
    pub const fn fast_clock(&self, native_cgb: bool) -> bool {
        native_cgb && (self.sc & 0x02) != 0
    }

    /// Whether an internal-clock transfer is armed (`SC.7` and `SC.0` both set).
    #[must_use]
    pub const fn internal_armed(&self) -> bool {
        (self.sc & 0x81) == 0x81
    }

    /// Whether an external-clock transfer is armed (`SC.7` set and `SC.0` clear).
    #[must_use]
    pub const fn external_armed(&self) -> bool {
        (self.sc & 0x81) == 0x80
    }

    /// Write `$FF02` (`SC`) per quirk 3 and ADR-0025 §3.2 step 2.
    ///
    /// Preserves divider phase, resets `bits_shifted`, forces a high local
    /// `clock_phase` low under the **old** `SC` control (which may shift one
    /// bit of an armed old internal transfer), and then latches the new `SC`.
    /// Returns `true` if that forced toggle completed a byte and requests `IF.3`.
    pub fn write_sc(&mut self, value: u8, native_cgb: bool) -> bool {
        self.bits_shifted = 0;
        let mut irq = false;
        if self.clock_phase {
            self.clock_phase = false;
            if self.internal_armed() {
                irq = self.shift_one_bit(self.incoming_line).1;
            }
        }
        self.sc = if native_cgb {
            value & 0x83
        } else {
            value & 0x81
        };
        irq
    }

    /// Consume a falling edge on the selected internal divider tap (bit 7 slow, bit 2 fast).
    ///
    /// Toggles `clock_phase` even when idle or externally clocked; shifts one bit
    /// on a `true -> false` transition while armed for internal clock.
    /// Returns `true` when the eighth bit completes and requests `IF.3`.
    pub fn tick_divider_edge(&mut self) -> bool {
        let was_high = self.clock_phase;
        self.clock_phase = !was_high;
        if was_high && self.internal_armed() {
            self.shift_one_bit(self.incoming_line).1
        } else {
            false
        }
    }

    /// Seam for `#818` pair link / printer: supply one external shift clock edge.
    ///
    /// Returns `Some((outgoing_bit, completed_if3))` if armed in external clock mode,
    /// or `None` if idle or internally clocked.
    pub fn clock_external_bit(&mut self, incoming: bool) -> Option<(bool, bool)> {
        if !self.external_armed() {
            return None;
        }
        Some(self.shift_one_bit(incoming))
    }

    fn shift_one_bit(&mut self, incoming: bool) -> (bool, bool) {
        let out_bit = (self.sb & 0x80) != 0;
        self.outgoing_byte = (self.outgoing_byte << 1) | u8::from(out_bit);
        self.sb = (self.sb << 1) | u8::from(incoming);
        self.bits_shifted += 1;
        if self.bits_shifted >= 8 {
            self.bits_shifted = 0;
            self.sc &= !0x80;
            self.last_completed_tx = self.outgoing_byte;
            self.completed_count = self.completed_count.wrapping_add(1);
            (out_bit, true)
        } else {
            (out_bit, false)
        }
    }
}

impl Stateful for GbSerialState {
    type Scalars = GbSerialState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"GBSI";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }

    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Self, (): &()) -> Result<(), StateError> {
        if (s.sc & !0x83) != 0 || s.bits_shifted >= 8 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
