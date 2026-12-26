// SPDX-License-Identifier: MPL-2.0
//! Bit-plane DMA: when the fetch of a line runs, and the plane pointers.
//!
//! The sequencer is Alice's: it starts at `DDFSTRT`, counts through the
//! pattern of [`crate::slot::Pattern`] and stops after `DDFSTOP`. In each
//! colour clock [`PlaneDma::advance`] gives the request for the slot
//! allocator. When the allocator grants the slot, [`PlaneDma::fetch`] gives
//! the address and moves the pointer.
//!
//! ```text
//! $092 DDFSTRT, $094 DDFSTOP   7-1 colour clock
//! $0E0 + 4n BPLxPTH            4-0 address bits 20-16
//! $0E2 + 4n BPLxPTL            15-1 address bits 15-1
//! $108 BPL1MOD, $10A BPL2MOD   15-1 signed number of bytes
//! ```
//!
//! (Official \[1]\[2].)
//!
//! # Behaviour and quirks
//!
//! 1. The fetch runs while four conditions hold: bit-plane DMA is on, the
//!    line is inside the vertical display window, `DDFSTRT` has been passed
//!    and `DDFSTOP` has not, and the slot is inside the hardware limits. It
//!    starts when the last of them becomes true, with the first plane of
//!    the pattern. (Consensus \[9] `custom.cpp:9693-9766` and \[11]
//!    `agnus_bitplanedma.v:385-440`.)
//! 2. Only a match with `DDFSTOP` ends the state "passed `DDFSTRT`"; the end
//!    of the line does not. With a stop that no line reaches (`$E4`) or that
//!    comes before the start, the next line begins to fetch at the hardware
//!    limit `$18`. (Consensus \[9]\[11] for this chipset; the original one
//!    differs.)
//! 3. The hardware limits are `$18` and `$D8`. `HARDDIS` in `BEAMCON0`
//!    removes them. (Official \[1]\[2].) So do `VARBEAMEN` in `BEAMCON0` and
//!    `SHRES` and `UHRES` in `BPLCON0`. (Single source \[9]
//!    `custom.cpp:3501-3507`; \[11] removes them for `HARDDIS` only.)
//! 4. When the conditions stop to hold, the unit in progress ends normally
//!    and one more follows, of which 8 clocks run. (Official \[1] for the
//!    standard windows: `$38` to `$D0` gives 20 words. \[1] table 3-14 gives
//!    49 words for the widest high-resolution line, one word at the limit;
//!    \[9] and \[11] fetch two there, 50, and this code does the same.)
//! 5. In the final 8 clocks the last fetch of each plane adds the modulo to
//!    its pointer, after the normal increment. (Official \[1] for the sum;
//!    consensus \[9] `custom.cpp:9657-9665` and \[11]
//!    `agnus_bitplanedma.v:477` for the place.)
//! 6. `BPL1MOD` belongs to planes 1, 3, 5 and 7 and `BPL2MOD` to the others.
//!    With `BSCAN2` in `FMODE` all planes use `BPL1MOD` in the lines whose
//!    lowest bit is that of the vertical start in `DIWSTRT`, and `BPL2MOD` in
//!    the others. (Official \[1]\[2].)
//! 7. `DDFSTOP` is compared before a `DDFSTRT` with the same value, so that
//!    the pair starts a fetch and does not stop it; quirk 2 applies to the
//!    next line. (Single source \[9];
//!    \[11] stops after one unit, `U-4901`.)
//! 8. When the vertical window closes during a fetch, two more clocks run.
//!    When DMA is switched off the fetch ends at once. (Single source \[9]
//!    `custom.cpp:9770-9785`.) A fetch that starts again in the same line
//!    runs to its own stop; \[9] ends it after two units, and \[11] starts it
//!    only at every second clock. `U-4967`.
//! 9. In `FMODE` 1 to 3, wide pointer increments and modulo additions suppress
//!    carries out of the low address bits below the fetch width, and unaligned
//!    fetches steer or duplicate words according to [`crate::slot::FetchMode`]
//!    (quirk 10 of [`crate::slot`]). (Single source \[9]
//!    `custom.cpp:9134-9217, 12159-12174, 12355`; \[11]
//!    `agnus_bitplanedma.v:507-516` uses flat addition. `U-4901`.)
//!
//! A write to a pointer or a modulo one slot before the fetch that uses it
//! comes too late, see [`crate::late`]. The caller applies the delays of the
//! other registers: two clocks for `DDFSTRT` and `DDFSTOP` and three for
//! `BPLCON0`.
//!
//! # Known unknowns
//!
//! - `U-4901`: the patterns of `FMODE` 1 to 3, quirk 7, and wide pointer carry
//!   suppression and bus steering (quirk 9).
//! - `U-4967`: a fetch interrupted and started again within a line.
//! - `U-4968`: hardware evidence for the writes that come too late.
//!
//! References are numbered in the crate header.

#[cfg(test)]
mod tests;

use top_state::pod_struct;

use crate::beam::{FETCH_HARD_START, FETCH_HARD_STOP, Slot};
use crate::blit::ADDRESS_MASK;
use crate::late::{LateWrite, with_high, with_low};
use crate::lisa::{SHRES, UHRES};
use crate::slot::{FINAL_UNIT, Fetch, FetchMode, Pattern};

/// `BEAMCON0`: no hardware limits.
pub const HARDDIS: u16 = 0x4000;
/// `BEAMCON0`: the beam counters use the programmed totals.
pub const VARBEAMEN: u16 = 0x0080;
/// `FMODE`: bit-plane scan doubling (quirk 6).
pub const BSCAN2: u16 = 0x4000;

/// The last slot inside the hardware limits. A stop is seen in the slot
/// before its position, so that the unit that ends there is not the last.
const LIMIT_LAST: u8 = FETCH_HARD_STOP - 2;
/// `DDFSTRT` and `DDFSTOP`: the bits compared.
const POSITION: u16 = 0x00FE;

/// The registers and conditions the sequencer sees in one colour clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Control {
    /// The pattern of `BPLCON0` and `FMODE`.
    pub pattern: Pattern,
    /// Number of planes, [`crate::lisa::plane_count`] of `BPLCON0`.
    pub planes: u8,
    /// `DDFSTRT`.
    pub start: u16,
    /// `DDFSTOP`.
    pub stop: u16,
    /// Bit-plane DMA and the master enable are on.
    pub dma: bool,
    /// The line is inside the vertical display window.
    pub window: bool,
    /// The hardware limits are off, [`unlimited`].
    pub unlimited: bool,
}

/// What the sequencer wants in one colour clock.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Step {
    /// The request for the slot allocator.
    pub fetch: Fetch,
    /// This fetch adds the modulo (quirk 5).
    pub modulo: bool,
}

/// [`PlaneDma::run`]: no fetch.
const IDLE: u8 = 0;
/// [`PlaneDma::run`]: units follow each other.
const RUNNING: u8 = 1;
/// [`PlaneDma::run`]: the final unit follows the one in progress.
const STOPPING: u8 = 2;
/// [`PlaneDma::run`]: the final unit.
const FINAL: u8 = 3;

/// The bit-plane sequencer, pointers and modulos.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlaneDma {
    /// `BPLxPT`, plane 1 first.
    pub pointer: [u32; 8],
    /// `BPL1MOD` and `BPL2MOD`.
    pub modulo: [u16; 2],
    /// `DDFSTRT` has been passed and `DDFSTOP` has not (quirk 2).
    pub enabled: bool,
    /// The conditions of quirk 1 held in the last clock.
    pub wanted: bool,
    /// The state of the fetch.
    pub run: u8,
    /// Clocks since the start of the unit in progress.
    pub offset: u8,
    /// Clocks left after the window has closed, 0 while it is open (quirk 8).
    pub closing: u8,
    /// The last write to a pointer or a modulo.
    pub late: LateWrite,
}

/// Number of the first modulo in [`PlaneDma::late`], after the pointers.
const LATE_MODULO: u8 = 8;

pod_struct!(PlaneDma {
    1 => pointer: [u32; 8],
    2 => modulo: [u16; 2],
    3 => enabled: bool,
    4 => wanted: bool,
    5 => run: u8 => 0..4,
    6 => offset: u8 => 0..32,
    7 => closing: u8 => 0..3,
    8 => late: LateWrite,
});

impl PlaneDma {
    /// The state after reset.
    pub const RESET: Self = Self {
        pointer: [0; 8],
        modulo: [0; 2],
        enabled: false,
        wanted: false,
        run: 0,
        offset: 0,
        closing: 0,
        late: LateWrite::RESET,
    };
}

impl Default for PlaneDma {
    fn default() -> Self {
        Self::RESET
    }
}

impl PlaneDma {
    /// Steps the sequencer to `slot`. Call it once per colour clock.
    pub fn advance(&mut self, slot: Slot, control: Control) -> Step {
        self.late.step();
        self.follow(slot, control);
        if self.run == IDLE {
            return Step::default();
        }
        let mut step = Step {
            fetch: control.pattern.at(self.offset, control.planes),
            modulo: false,
        };
        if self.closing > 0 {
            self.closing -= 1;
            if self.closing == 0 {
                self.run = IDLE;
            }
            // The sprites have their slots back already.
            if step.fetch == Fetch::Unused {
                step.fetch = Fetch::Idle;
            }
        }
        let length = if self.run == FINAL {
            let last_block = FINAL_UNIT - control.pattern.block().min(FINAL_UNIT);
            step.modulo = self.offset % FINAL_UNIT >= last_block;
            FINAL_UNIT
        } else {
            control.pattern.unit()
        };
        self.offset += 1;
        if self.offset >= length {
            self.offset = 0;
            self.run = match self.run {
                RUNNING => RUNNING,
                STOPPING => FINAL,
                _ => IDLE,
            };
        }
        step
    }

    /// Follows the conditions of quirk 1.
    fn follow(&mut self, slot: Slot, control: Control) {
        // The stop is seen one clock before its position, and so before a
        // start with the same value (quirk 7).
        if u16::from(slot.next_clock()) == control.stop & POSITION {
            self.enabled = false;
        }
        if u16::from(slot.clock) == control.start & POSITION {
            self.enabled = true;
        }
        let inside = control.unlimited || (FETCH_HARD_START..=LIMIT_LAST).contains(&slot.clock);
        let wanted = control.dma && control.window && self.enabled && inside;
        if self.run == IDLE {
            if wanted && !self.wanted {
                self.run = RUNNING;
                self.offset = 0;
                self.closing = 0;
            }
        } else if !control.dma {
            self.run = IDLE;
        } else {
            if self.run == RUNNING && !wanted {
                self.run = STOPPING;
            }
            if !control.window && self.closing == 0 {
                self.closing = 2;
            }
        }
        self.wanted = wanted;
    }

    /// The access of a slot the allocator has granted to `plane` (0 to 7):
    /// returns its address and moves the pointer past one fetch in `mode`
    /// (quirk 9). `modulo` is the register to add, from [`modulo_register`],
    /// when [`Step::modulo`] is set.
    pub fn fetch(&mut self, plane: u8, mode: FetchMode, modulo: Option<usize>) -> u32 {
        let plane = plane & 7;
        let modulo = modulo.map_or(0, |index| {
            let late = self.late.overrides(LATE_MODULO + u8::from(index & 1 != 0));
            let value = late.unwrap_or_else(|| u32::from(self.modulo[index & 1]));
            let [_, _, high, low] = value.to_be_bytes();
            i16::from_be_bytes([high, low & 0xFE])
        });
        let pointer = &mut self.pointer[usize::from(plane)];
        let address = self.late.overrides(plane).unwrap_or(*pointer);
        *pointer = mode.advance_pointer(address, modulo);
        address
    }

    /// A write to `BPLxPTH` of `plane`, 0 to 7, in the slot of the last
    /// [`Self::advance`].
    pub fn write_pointer_high(&mut self, plane: u8, value: u16) {
        self.write_pointer(plane, |pointer| with_high(pointer, value));
    }

    /// A write to `BPLxPTL` of `plane`, as [`Self::write_pointer_high`].
    pub fn write_pointer_low(&mut self, plane: u8, value: u16) {
        self.write_pointer(plane, |pointer| with_low(pointer, value));
    }

    fn write_pointer(&mut self, plane: u8, change: impl Fn(u32) -> u32) {
        let pointer = &mut self.pointer[usize::from(plane & 7)];
        self.late.record(plane & 7, *pointer);
        *pointer = change(*pointer) & ADDRESS_MASK;
    }

    /// A write to `BPL1MOD` (0) or `BPL2MOD` (1), as
    /// [`Self::write_pointer_high`].
    pub fn write_modulo(&mut self, index: usize, value: u16) {
        let modulo = &mut self.modulo[index & 1];
        let number = LATE_MODULO + u8::from(index & 1 != 0);
        self.late.record(number, u32::from(*modulo));
        *modulo = value;
    }
}

/// Whether the hardware limits are off (quirk 3).
#[must_use]
pub const fn unlimited(beamcon0: u16, bplcon0: u16) -> bool {
    beamcon0 & (HARDDIS | VARBEAMEN) != 0 || bplcon0 & (SHRES | UHRES) != 0
}

/// The modulo `plane` (0 to 7) uses in `line`: 0 for `BPL1MOD`, 1 for
/// `BPL2MOD` (quirk 6).
#[must_use]
pub fn modulo_register(plane: u8, fmode: u16, diwstrt: u16, line: u16) -> usize {
    if fmode & BSCAN2 == 0 {
        usize::from(plane & 1)
    } else {
        usize::from(((diwstrt >> 8) ^ line) & 1)
    }
}
