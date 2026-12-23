// SPDX-License-Identifier: MPL-2.0
//! Game Boy divider and timer — SM83 system counter, DIV and TIMA.
//!
//! # Used in
//!
//! DMG 0/A/B/C, MGB, SGB/SGB2, CGB 0–E in either compatibility mode,
//! and the later AGB host profile. \[1]\[2]
//!
//! # Overview
//!
//! A free-running divider supplies the visible DIV byte, the programmable
//! timer, the serial clock and the APU frame-sequencer clock. The timer
//! raises IF bit 2 ($0050 vector) independently of IE and IME. The board
//! timestamps divider transitions and register strobes in CPU T-cycles. \[1]\[2]\[3]
//!
//! # Register / port map
//!
//! ```text
//! Address  Register  Read                        Write
//! FF04     DIV       Counter bits 15:8           Clear whole counter, any data
//! FF05     TIMA      Current timer count         Counter byte, subject to reload
//! FF06     TMA       Reload byte                 Reload byte
//! FF07     TAC       $F8 | control bits 2:0      2 enable, 1:0 divider tap
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Counting** (consensus \[1]\[2]\[3]). Use a wrapping 16-bit phase in CPU
//!    T-cycle units. A board that advances by M-cycles advances the phase by
//!    four and must retain the phase of writes and reloads. TIMA increments once
//!    on the selected divider bit's falling edge when enabled. TAC writes
//!    never rephase the divider. At double speed all these periods are unchanged
//!    in CPU T-cycles and take half the elapsed crystal time.
//!
//!    ```text
//!    TAC[1:0]  Tap (T-cycle units)  T-cycles / increment  Hz at 4,194,304 T/s
//!    00        9                    1024                   4096
//!    01        3                      16                 262144
//!    10        5                      64                  65536
//!    11        7                     256                  16384
//!    ```
//!
//! 2. **Register-induced edges.** For a DIV write, evaluate falling edges from
//!    old phase to zero, including TIMA if enabled, serial, and APU (bit 12
//!    normal, bit 13 double). A TAC write that switches an enabled timer from
//!    a high tap to a low tap also ticks once. On monochrome hardware the
//!    falling edge of the enabled signal itself can tick when disabling with
//!    the old tap high. On CGB, Pan Docs places the enable gate after edge
//!    detection, so disabling does not tick. Enabling while changing a high
//!    tap to a low tap can be unit-dependent. The `SameBoy` baseline uses the
//!    monochrome rule across families, including no disabled-to-enabled glitch.
//!    Use that CGB/AGB fallback (single-source (`SameBoy`)) pending U-2043. \[1]\[2]
//!
//! 3. **Overflow** (consensus for visible reload and IRQ delay \[1]\[2]\[3]).
//!    A tick taking TIMA from $FF to $00 opens the pending interval at T0.
//!    TIMA reads $00 until T0 + 4 T. At T0 + 4 T it takes TMA and raises IF bit
//!    2. A TIMA write in the pending interval stores the written byte and
//!    cancels both reload and request. A TIMA write in the reload M-cycle
//!    loses to the reload. A TMA write in that M-cycle changes both registers.
//!    A TMA write while pending updates the byte that will reload. A plain
//!    TIMA write cannot trigger overflow. Follow the Pan Docs circuit account
//!    for cancellation. `SameBoy` stages TMA at overflow and masks the pending
//!    read to zero, but its TIMA write path does not clear the pending IRQ.
//!    The remaining subcycle collisions belong to U-2043 and U-2007. \[1]\[2]
//!
//! 4. **STOP, HALT and speed changes** (single-source (`SameBoy`) for transition
//!    timing \[2]\[4]). A real STOP entry or speed-switch DIV reset uses the
//!    same falling-edge evaluation as the DIV write, then holds or advances
//!    the divider according to the board's clock gates. Ordinary HALT keeps
//!    the divider running. True STOP freezes it at zero until wake. The
//!    `SameBoy` IME-clear wake path holds reset four additional CPU T-cycles.
//!    Keep the reload phase and shared tap levels through the switch boundary.
//!    See `top-sm83` §§8–9 for W/P/K, the pause and the speed transition.
//!
//! # Known unknowns
//!
//! - U-2043 — Color TAC races and phase-level timer write collisions.
//! - U-2000/U-2001/U-2007 — STOP clock gating, speed transition, and board strobe phase.
//!
//! # References
//!
//! 1. gbdev, [Pan Docs](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b)
//!    at `728441ad545534989550d3f6c39782af43800b3b`,
//!    `src/Timer_and_Divider_Registers.md:3–64`, `src/Timer_Obscure_Behaviour.md:29–107`.
//! 2. Lior Halphon, [SameBoy](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d)
//!    at `ea667ad79aa28409f034b1fd6da7304e1844750d`, `Core/timing.c:194–213,271–323,472–520,563–583`,
//!    `Core/memory.c:625–628,669–675,1495–1511,1583–1589`, `Core/sm83_cpu.c:357–453,1610–1627`.
//! 3. mGBA authors, [mGBA](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195)
//!    at `568c431e0dbd32c1a1ef24230a423d6414178195`, `src/gb/timer.c:17–119`,
//!    `src/gb/io.c:392–420`.
//! 4. `TopEmu`, `crates/top-sm83/src/lib.rs:455–514,563–604` at
//!    `c6937599426ce93e17dc3c64116220601f5ec503`.

use top_state::{MemBlock, Pod, StateError, Stateful};

/// Overflow reload pipeline state for `TIMA` (`$FF05`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum ReloadPhase {
    /// Normal counting.
    Idle = 0,
    /// `TIMA` wrapped `$FF -> $00`; reads `$00` for four CPU T-cycles before
    /// loading `TMA` and raising `IF.2`. A `TIMA` write cancels both.
    Pending = 1,
    /// Reload aperture M-cycle (four CPU T-cycles). A `TIMA` write is ignored;
    /// a `TMA` write updates both `TMA` and `TIMA`.
    Reloading = 2,
}

/// Divider falling-edge outputs emitted on one CPU T-cycle or reset.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent divider tap edge outputs"
)]
pub struct DividerEdges {
    /// Mature `TIMA` reload raised `IF.2`.
    pub tima_irq: bool,
    /// Falling edge on the `DIV-APU` frame-sequencer tap (bit 12 normal, bit 13 double).
    pub div_apu_fall: bool,
    /// Falling edge on the slow serial divider tap (bit 7).
    pub serial_slow_fall: bool,
    /// Falling edge on the CGB fast serial divider tap (bit 2).
    pub serial_fast_fall: bool,
}

impl DividerEdges {
    pub const NONE: Self = Self {
        tima_irq: false,
        div_apu_fall: false,
        serial_slow_fall: false,
        serial_fast_fall: false,
    };
}

/// Deterministic state of the Game Boy 16-bit system counter and `TIMA` timer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct GbTimerState {
    #[id(1)]
    pub div_counter: u16,
    #[id(2)]
    pub tima: u8,
    #[id(3)]
    pub tma: u8,
    #[id(4)]
    pub tac: u8,
    #[id(5)]
    pub reload_phase: ReloadPhase,
    #[id(6)]
    pub reload_ticks: u8,
    #[id(7)]
    pub stopped: bool,
    #[id(8)]
    pub div_hold_ticks: u8,
    #[id(9)]
    pub pending_div_reset: bool,
    #[id(10)]
    pub pending_tac_write: Option<u8>,
}

impl GbTimerState {
    /// Cold power-on timer state (PC `$0000`, boot ROM entry).
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            div_counter: 0,
            tima: 0,
            tma: 0,
            tac: 0,
            reload_phase: ReloadPhase::Idle,
            reload_ticks: 0,
            stopped: false,
            div_hold_ticks: 0,
            pending_div_reset: false,
            pending_tac_write: None,
        }
    }

    /// Deterministic post-boot handover timer state with the given 16-bit divider phase.
    #[must_use]
    pub const fn handover(div_counter: u16) -> Self {
        Self {
            div_counter,
            tima: 0,
            tma: 0,
            tac: 0,
            reload_phase: ReloadPhase::Idle,
            reload_ticks: 0,
            stopped: false,
            div_hold_ticks: 0,
            pending_div_reset: false,
            pending_tac_write: None,
        }
    }

    /// Divider tap bit index in CPU T-cycle units for `TAC[1:0]`.
    #[must_use]
    pub const fn tap_bit(tac: u8) -> u8 {
        match tac & 0x03 {
            0 => 9,
            1 => 3,
            2 => 5,
            _ => 7,
        }
    }

    /// Instantaneous `AND(TAC.2, DIV[tap])` input to the `TIMA` falling-edge detector.
    #[must_use]
    pub const fn timer_signal(div_counter: u16, tac: u8) -> bool {
        (tac & 0x04) != 0 && ((div_counter >> Self::tap_bit(tac)) & 1) != 0
    }

    /// Visible `DIV` register (`$FF04`, bits 15:8 of the internal counter).
    #[must_use]
    pub const fn read_div(&self) -> u8 {
        self.div_counter.to_be_bytes()[0]
    }

    /// Visible `TIMA` register (`$FF05`). Reads `$00` during the four-T-cycle pending window.
    #[must_use]
    pub const fn read_tima(&self) -> u8 {
        if matches!(self.reload_phase, ReloadPhase::Pending) {
            0
        } else {
            self.tima
        }
    }

    /// Visible `TMA` register (`$FF06`).
    #[must_use]
    pub const fn read_tma(&self) -> u8 {
        self.tma
    }

    /// Visible `TAC` register (`$FF07`, upper five bits forced high).
    #[must_use]
    pub const fn read_tac(&self) -> u8 {
        0xf8 | (self.tac & 0x07)
    }

    /// Stage a `$FF04` (`DIV`) write from step 2; applied in step 4 of the same tick.
    pub const fn stage_div_reset(&mut self) {
        self.pending_div_reset = true;
    }

    /// Stage a `$FF07` (`TAC`) write from step 2; evaluated on the pre-advance divider in step 4.
    pub const fn stage_tac_write(&mut self, value: u8) {
        self.pending_tac_write = Some(value & 0x07);
    }

    /// Apply a CPU write to `$FF04` (`DIV`) immediately on the CPU strobe T-cycle.
    pub fn write_div(&mut self, double_speed: bool) -> DividerEdges {
        self.pending_div_reset = false;
        let old_div = self.div_counter;
        let old_sig = Self::timer_signal(old_div, self.tac);
        self.div_counter = 0;
        if old_sig {
            self.clock_tima();
        }
        let div_apu_bit = if double_speed { 13 } else { 12 };
        DividerEdges {
            tima_irq: false,
            div_apu_fall: bit_fell(old_div, 0, div_apu_bit),
            serial_slow_fall: bit_fell(old_div, 0, 7),
            serial_fast_fall: bit_fell(old_div, 0, 2),
        }
    }

    /// Apply a CPU write to `$FF07` (`TAC`) immediately on the CPU strobe T-cycle.
    pub fn write_tac(&mut self, value: u8) {
        let new_tac = value & 0x07;
        let old_tac = self.tac;
        self.tac = new_tac;
        self.pending_tac_write = None;
        if !self.stopped && self.div_hold_ticks == 0 {
            let new_div = self.div_counter;
            let old_div = new_div.wrapping_sub(1);
            let old_before = Self::timer_signal(old_div, old_tac);
            let old_after = Self::timer_signal(new_div, old_tac);
            if old_before && !old_after {
                return;
            }
            let new_before = Self::timer_signal(old_div, new_tac);
            let new_after = Self::timer_signal(new_div, new_tac);
            if (old_before && !new_before) || (new_before && !new_after) {
                self.clock_tima();
            }
        } else {
            let old_sig = Self::timer_signal(self.div_counter, old_tac);
            let new_sig = Self::timer_signal(self.div_counter, new_tac);
            if old_sig && !new_sig {
                self.clock_tima();
            }
        }
    }

    /// Apply a CPU write to `$FF05` (`TIMA`).
    ///
    /// - During `Pending`, stores `value` and cancels both the reload and `IF.2`.
    /// - During `Reloading`, the reload wins and the write is ignored.
    /// - During `Idle`, stores `value` without triggering overflow.
    pub const fn write_tima(&mut self, value: u8) {
        match self.reload_phase {
            ReloadPhase::Idle => self.tima = value,
            ReloadPhase::Pending => {
                self.tima = value;
                self.reload_phase = ReloadPhase::Idle;
                self.reload_ticks = 0;
            }
            ReloadPhase::Reloading => {}
        }
    }

    /// Apply a CPU write to `$FF06` (`TMA`).
    ///
    /// During `Reloading`, also updates `TIMA` with the new reload byte.
    pub const fn write_tma(&mut self, value: u8) {
        self.tma = value;
        if matches!(self.reload_phase, ReloadPhase::Reloading) {
            self.tima = value;
        }
    }

    /// Reset and freeze `DIV` on `STOP` entry (`Completion::StopEnter`).
    pub fn enter_stop(&mut self, double_speed: bool) -> DividerEdges {
        let edges = self.reset_divider_now(double_speed);
        self.stopped = true;
        self.div_hold_ticks = 0;
        self.pending_div_reset = false;
        edges
    }

    /// Release `STOP` freeze (`Completion::StopLeave`). When `IME` is clear,
    /// hold reset for four additional CPU T-cycles per the `SameBoy` wake path.
    pub const fn leave_stop(&mut self, ime: bool) {
        self.stopped = false;
        self.div_hold_ticks = if ime { 0 } else { 4 };
    }

    /// Reset `DIV` for a CGB speed switch (`Completion::SpeedSwitch`).
    pub fn reset_for_speed_switch(&mut self, double_speed: bool) -> DividerEdges {
        self.pending_div_reset = false;
        self.reset_divider_now(double_speed)
    }

    /// Advance the divider and timer by one CPU T-cycle (ADR-0025 §3.2 step 4).
    ///
    /// Evaluates any staged `TAC` write on the pre-advance divider phase, advances
    /// the mature reload pipeline, then applies the natural divider increment or
    /// staged `DIV` reset and any resulting falling-edge `TIMA` increment.
    pub fn tick_t_cycle(&mut self, double_speed: bool) -> DividerEdges {
        self.tick_t_cycle_after_strobe(double_speed, false)
    }

    /// Variant of [`Self::tick_t_cycle`] that skips advancing `reload_ticks` on the
    /// exact tick where a preceding CPU strobe (`write_div`/`write_tac`) opened `Pending`.
    #[inline]
    pub fn tick_t_cycle_after_strobe(
        &mut self,
        double_speed: bool,
        skip_reload: bool,
    ) -> DividerEdges {
        // 1. Advance an already-open reload phase by one T-cycle.
        let mut tima_irq = false;
        let mut matured_now = false;
        if !skip_reload {
            match self.reload_phase {
                ReloadPhase::Idle => {}
                ReloadPhase::Pending => {
                    self.reload_ticks -= 1;
                    if self.reload_ticks == 0 {
                        self.tima = self.tma;
                        self.reload_phase = ReloadPhase::Reloading;
                        self.reload_ticks = 4;
                        tima_irq = true;
                        matured_now = true;
                    }
                }
                ReloadPhase::Reloading => {
                    self.reload_ticks -= 1;
                    if self.reload_ticks == 0 {
                        self.reload_phase = ReloadPhase::Idle;
                    }
                }
            }
        }

        // 2. Evaluate a staged TAC write against the pre-advance divider phase.
        let mut tima_edge = false;
        if let Some(new_tac) = self.pending_tac_write.take() {
            let old_sig = Self::timer_signal(self.div_counter, self.tac);
            let new_sig = Self::timer_signal(self.div_counter, new_tac);
            self.tac = new_tac;
            if old_sig && !new_sig {
                tima_edge = true;
            }
        }

        // 3. Advance the divider (or apply staged DIV reset) and detect falling edges.
        let old_div = self.div_counter;
        let new_div = if self.pending_div_reset {
            self.pending_div_reset = false;
            0
        } else if self.stopped {
            0
        } else if self.div_hold_ticks > 0 {
            self.div_hold_ticks -= 1;
            0
        } else {
            old_div.wrapping_add(1)
        };
        let old_sig = Self::timer_signal(old_div, self.tac);
        let new_sig = Self::timer_signal(new_div, self.tac);
        self.div_counter = new_div;

        if old_sig && !new_sig {
            tima_edge = true;
        }

        // Suppress a coincident TIMA increment into a reload that just committed.
        if tima_edge && !matured_now {
            self.clock_tima();
        }

        let div_apu_bit = if double_speed { 13 } else { 12 };
        DividerEdges {
            tima_irq,
            div_apu_fall: bit_fell(old_div, new_div, div_apu_bit),
            serial_slow_fall: bit_fell(old_div, new_div, 7),
            serial_fast_fall: bit_fell(old_div, new_div, 2),
        }
    }

    fn reset_divider_now(&mut self, double_speed: bool) -> DividerEdges {
        let old_div = self.div_counter;
        let old_sig = Self::timer_signal(old_div, self.tac);
        self.div_counter = 0;
        if old_sig {
            self.clock_tima();
        }
        let div_apu_bit = if double_speed { 13 } else { 12 };
        DividerEdges {
            tima_irq: false,
            div_apu_fall: bit_fell(old_div, 0, div_apu_bit),
            serial_slow_fall: bit_fell(old_div, 0, 7),
            serial_fast_fall: bit_fell(old_div, 0, 2),
        }
    }

    fn clock_tima(&mut self) {
        let (next, overflow) = self.tima.overflowing_add(1);
        self.tima = next;
        if overflow {
            self.reload_phase = ReloadPhase::Pending;
            self.reload_ticks = 4;
        }
    }
}

const fn bit_fell(old: u16, new: u16, bit: u8) -> bool {
    ((old >> bit) & 1) == 1 && ((new >> bit) & 1) == 0
}

impl Stateful for GbTimerState {
    type Scalars = GbTimerState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"GBTM";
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
        let phase_ticks_ok = match s.reload_phase {
            ReloadPhase::Idle => s.reload_ticks == 0,
            ReloadPhase::Pending | ReloadPhase::Reloading => (1..=4).contains(&s.reload_ticks),
        };
        if s.tac > 7
            || !phase_ticks_ok
            || s.div_hold_ticks > 4
            || (s.stopped && s.div_counter != 0)
            || s.pending_tac_write.is_some_and(|v| v > 7)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
