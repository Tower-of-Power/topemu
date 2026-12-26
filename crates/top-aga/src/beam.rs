// SPDX-License-Identifier: MPL-2.0
//! Beam geometry and the fixed DMA slots of a line.
//!
//! Alice counts colour clocks along a line and lines along a field. One
//! colour clock is one DMA slot: in each slot exactly one user owns the
//! Chip RAM bus. The slots listed here are fixed by the chip; bit-plane
//! slots depend on `DDFSTRT`, `DDFSTOP`, the resolution and `FMODE`, and
//! every slot left over goes to the Copper (even slots), the Blitter and
//! the processor. (Official \[1] "DMA time slot allocation".) The counters
//! are in [`crate::counter`]; [`crate::slot`] picks the owner of each slot.
//!
//! # Behaviour and quirks
//!
//! 1. A PAL line has 227 colour clocks (`$00..=$E2`). NTSC lines
//!    alternate between 227 and 228. (Official \[1]; consensus \[8].)
//! 2. A PAL field has 312 lines when short and 313 when long; NTSC has
//!    262 and 263. The long-frame bit toggles each field only while
//!    interlace is selected. (Official \[1].)
//! 3. The fourth memory-refresh slot is the last of the line (`$E2`, or
//!    `$E3` in a long line) and not next to the other three. (Consensus
//!    \[8], \[9] `custom.cpp:71, 10098-10103`, \[10]
//!    `AgnusEvents.cpp:713-716`.) The four belong to one request that starts
//!    with the line, so a programmed line has this slot at its own end.
//!    (Single source \[9] `custom.cpp:10013-10017, 12548`.) On very short
//!    lines the closing refresh takes precedence over a channel at that
//!    same position (model choice, `U-4983`).
//! 4. Bit-plane fetches cannot start before `$18` or continue past `$D8`
//!    whatever the data-fetch registers say. (Official \[1].)
//! 5. Slot numbers are those of the manual's diagram, in which a fetch
//!    with `DDFSTRT` = `$38` begins in slot `$38`. The beam counter is
//!    ahead of them: the owner of a slot is decided while the counter is
//!    three clocks past its number, see [`Slot::decided`]. (Consensus
//!    \[9]\[10]: \[9] counts from the counter and \[10] from the slot, and
//!    the two agree on the refresh, the Copper and the counter reads with
//!    this one offset.)
//!
//! 6. Alice puts a strobe on the register address bus in the first refresh
//!    slot, which is the last of the line, for the line that follows; and
//!    `STRLONG` in the second, `$01`, of a long line. The other refresh slots
//!    show the address of no register. (Official \[1] for the four strobes and
//!    the two slots; that the last slot is the first refresh is a consensus of
//!    \[9]\[10].) See [`refresh_register`]:
//!
//!    ```text
//!    slot         register   when
//!    $E2 or $E3   STREQU     lines 0 to 8, or 0 to 7 of a long field
//!                 STRVBL     the other lines up to the end of vertical blank
//!                 STRHOR     every other line, the last of a field included
//!    $01          STRLONG    long lines
//!                 none       short lines
//!    $03, $05     none
//!    ```
//!
//!    (Single source \[9] `custom.cpp:1272-1305, 11942-11955` for the lines;
//!    its faster path ends `STREQU` one line earlier, `U-4968`.)
//!
//! 7. `BEAMCON0` bit 7 (`VARBEAMEN`) selects the programmed horizontal and
//!    vertical terminal counts. Each count is inclusive. `PAL` and `LOLDIS`
//!    still suppress alternating long lines. The vertical blank select is
//!    independent: bit 12 (`VARVBEN`) selects `VBSTRT` and `VBSTOP` for
//!    internal blanking. (Official \[2], `BEAMCON0`, `HTOTAL`, `VTOTAL`.)
//!    The model keeps the register bus strobes of quirk 6 on their fixed
//!    lines. A field that ends before the first `STRHOR` cannot rearm
//!    the vertical interrupt in this model (`U-4984`).
//! 8. The horizontal total, sync positions and `HCENTER` are eight-bit
//!    colour-clock positions. The vertical registers are eleven-bit line
//!    positions. `HBSTRT` and `HBSTOP` also have fractional positions in
//!    bits 10–8. The block holds the programmed positions for the signal
//!    generators. (Official \[2], register descriptions.)
//! 9. Reset selects fixed timing. The dormant comparator values use the
//!    CD32 reference's power-on values, truncated to each register's width.
//!    The board supplies its initial `PAL` bit. (Official \[2] for fixed
//!    timing, single source \[9] `custom.cpp:6960-6973` for the values.)
//!
//! # Known unknowns
//!
//! - `U-4901`: hardware evidence for the fetch patterns of `FMODE` values 1
//!   to 3, which are in [`crate::slot`].
//! - `U-4968`: the lines of `STREQU`.
//! - `U-4983`: closing refresh priority for short programmed lines.
//! - `U-4984`: register bus strobes with programmed vertical blank.
//!
//! References are numbered in the crate header.

use crate::counter::{Blank, Counter, Totals};
use crate::regs::Reg;
use top_state::pod_struct;

pub use crate::planes::VARBEAMEN;

/// `BEAMCON0`: use the programmed vertical blank interval internally.
pub const VARVBEN: u16 = 0x1000;

/// Alice's programmed beam registers. Writes take effect at the caller's
/// register write edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BeamRegisters {
    /// Beam control.
    pub beamcon0: u16,
    /// Horizontal terminal count.
    pub htotal: u8,
    /// Horizontal sync start.
    pub hsstrt: u8,
    /// Horizontal sync stop.
    pub hsstop: u8,
    /// Horizontal blank start, including fractional bits.
    pub hbstrt: u16,
    /// Horizontal blank stop, including fractional bits.
    pub hbstop: u16,
    /// Vertical terminal count.
    pub vtotal: u16,
    /// Vertical sync start.
    pub vsstrt: u16,
    /// Vertical sync stop.
    pub vsstop: u16,
    /// Vertical blank start.
    pub vbstrt: u16,
    /// Vertical blank stop.
    pub vbstop: u16,
    /// Horizontal position of the vertical sync edge in a long field.
    pub hcenter: u8,
}

pod_struct!(BeamRegisters {
    1 => beamcon0: u16,
    2 => htotal: u8,
    3 => hsstrt: u8,
    4 => hsstop: u8,
    5 => hbstrt: u16 => 0..0x0800,
    6 => hbstop: u16 => 0..0x0800,
    7 => vtotal: u16 => 0..0x0800,
    8 => vsstrt: u16 => 0..0x0800,
    9 => vsstop: u16 => 0..0x0800,
    10 => vbstrt: u16 => 0..0x0800,
    11 => vbstop: u16 => 0..0x0800,
    12 => hcenter: u8,
});

impl BeamRegisters {
    /// Reset before the board sets `PAL` for its video standard.
    pub const RESET: Self = Self {
        beamcon0: 0,
        htotal: 0xFF,
        hsstrt: 0,
        hsstop: 0,
        hbstrt: 0x07FF,
        hbstop: 0x07FF,
        vtotal: 0x07FF,
        vsstrt: 0x07FF,
        vsstop: 0x07FF,
        vbstrt: 0x07FF,
        vbstop: 0x07FF,
        hcenter: 0xFF,
    };

    /// Apply a write, returning whether this block owns the register.
    pub const fn write(&mut self, reg: Reg, value: u16) -> bool {
        let [_, clock] = value.to_be_bytes();
        let position = value & 0x07FF;
        match reg {
            Reg::BEAMCON0 => self.beamcon0 = value & 0x7FF7,
            Reg::HTOTAL => self.htotal = clock,
            Reg::HSSTRT => self.hsstrt = clock,
            Reg::HSSTOP => self.hsstop = clock,
            Reg::HBSTRT => self.hbstrt = position,
            Reg::HBSTOP => self.hbstop = position,
            Reg::VTOTAL => self.vtotal = position,
            Reg::VSSTRT => self.vsstrt = position,
            Reg::VSSTOP => self.vsstop = position,
            Reg::VBSTRT => self.vbstrt = position,
            Reg::VBSTOP => self.vbstop = position,
            Reg::HCENTER => self.hcenter = clock,
            _ => return false,
        }
        true
    }

    /// Select the beam counter totals. Use [`Self::blank`] for the
    /// independently selected programmed vertical blank interval.
    #[must_use]
    pub const fn totals(&self) -> Totals {
        let fixed = Totals::fixed(self.beamcon0);
        if self.beamcon0 & VARBEAMEN == 0 {
            return fixed;
        }
        Totals {
            last_clock: self.htotal,
            last_line: self.vtotal,
            ..fixed
        }
    }

    /// Classify the current line using the selected internal blank interval.
    /// In the programmed interval, `VBSTRT` starts blank and `VBSTOP`
    /// marks its end. The interval can cross the field boundary.
    #[must_use]
    pub const fn blank(&self, counter: &Counter) -> Blank {
        if self.beamcon0 & VARVBEN == 0 {
            return counter.blank(self.totals());
        }

        let line = counter.line;
        if line == self.vbstop {
            Blank::Last
        } else if (line >= self.vbstrt && line < self.vbstop)
            || (self.vbstrt > self.vbstop && (line >= self.vbstrt || line < self.vbstop))
        {
            Blank::Inside
        } else {
            Blank::Outside
        }
    }
}

/// Video standard of the console, which selects the master crystal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Standard {
    /// 28 375 160 Hz nominal crystal, 313-line long field.
    Pal,
    /// 315 000 000 / 11 Hz crystal, 263-line long field.
    Ntsc,
}

/// Master-crystal periods per colour clock. ADR-0057 §2 gives the length of
/// a crystal period in ticks of the machine.
pub const TICKS_PER_COLOR_CLOCK: u32 = 8;
/// Master-crystal periods per processor clock.
pub const TICKS_PER_CPU_CLOCK: u32 = 2;
/// Master-crystal periods per low-resolution pixel (140 ns).
pub const TICKS_PER_LORES_PIXEL: u32 = 4;
/// Master-crystal periods per high-resolution pixel (70 ns).
pub const TICKS_PER_HIRES_PIXEL: u32 = 2;
/// Master-crystal periods per super-high-resolution pixel (35 ns).
pub const TICKS_PER_SHRES_PIXEL: u32 = 1;
/// Master-crystal periods per CIA `E` clock.
pub const TICKS_PER_E_CLOCK: u32 = 40;

/// Colour clocks in a short line (every PAL line).
pub const COLOR_CLOCKS_PER_LINE: u16 = 227;
/// Colour clocks in a long NTSC line.
pub const COLOR_CLOCKS_PER_LONG_LINE: u16 = 228;

/// The memory-refresh slots of a short line (quirk 3).
pub const REFRESH_SLOTS: [u8; 4] = [0x01, 0x03, 0x05, 0xE2];
/// The disk DMA slots.
pub const DISK_SLOTS: [u8; 3] = [0x07, 0x09, 0x0B];
/// The audio DMA slots, channel 0 first.
pub const AUDIO_SLOTS: [u8; 4] = [0x0D, 0x0F, 0x11, 0x13];
/// First sprite DMA slot. Sprite `n` owns `$15 + 4n` and `$17 + 4n`.
pub const FIRST_SPRITE_SLOT: u8 = 0x15;
/// Earliest colour clock of a bit-plane fetch (quirk 4).
pub const FETCH_HARD_START: u8 = 0x18;
/// Latest colour clock at which a bit-plane fetch unit may start.
pub const FETCH_HARD_STOP: u8 = 0xD8;

impl Standard {
    /// The nominal master crystal frequency in hertz as an exact fraction
    /// (numerator, denominator).
    #[must_use]
    pub const fn master_hz(self) -> (u64, u64) {
        match self {
            Self::Pal => (28_375_160, 1),
            Self::Ntsc => (315_000_000, 11),
        }
    }

    /// Lines in a field (quirk 2).
    #[must_use]
    pub const fn lines(self, long_field: bool) -> u16 {
        match (self, long_field) {
            (Self::Pal, false) => 312,
            (Self::Pal, true) => 313,
            (Self::Ntsc, false) => 262,
            (Self::Ntsc, true) => 263,
        }
    }

    /// True when lines alternate between 227 and 228 colour clocks.
    #[must_use]
    pub const fn has_long_lines(self) -> bool {
        matches!(self, Self::Ntsc)
    }
}

/// Clocks by which the beam counter is ahead of the slot whose owner is
/// being decided (quirk 5).
pub const DECISION_LEAD: u8 = 3;

/// One DMA slot of a line: a colour clock of the Chip RAM bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Slot {
    /// Number within the line, as in the manual's diagram.
    pub clock: u8,
    /// The line is a long one.
    pub long_line: bool,
    /// The number of the last slot of the line.
    pub last: u8,
}

impl Slot {
    /// A slot of a fixed 227-clock line.
    #[must_use]
    pub const fn short(clock: u8) -> Self {
        Self {
            clock,
            long_line: false,
            last: 0xE2,
        }
    }

    /// A slot of a 228-clock line of an NTSC console.
    #[must_use]
    pub const fn long(clock: u8) -> Self {
        Self {
            clock,
            long_line: true,
            last: 0xE3,
        }
    }

    /// The slot whose owner is decided in the colour clock the beam counter
    /// shows (quirk 5). The first counts of a line decide the last slots of
    /// the line before it.
    #[must_use]
    pub const fn decided(counter: &Counter, totals: Totals) -> Self {
        if counter.clock >= DECISION_LEAD {
            Self {
                clock: counter.clock - DECISION_LEAD,
                long_line: counter.long_line,
                last: totals.last_clock(counter.long_line),
            }
        } else {
            let mut long_line = counter.long_line;
            let mut clocks_back = (DECISION_LEAD - counter.clock) as u16;
            loop {
                long_line = totals.alternate && !long_line;
                let last = totals.last_clock(long_line);
                let slots = last as u16 + 1;
                if slots >= clocks_back {
                    let [_, clock] = (slots - clocks_back).to_be_bytes();
                    return Self {
                        clock,
                        long_line,
                        last,
                    };
                }
                clocks_back -= slots;
            }
        }
    }

    /// The number of the slot after this one.
    #[must_use]
    pub const fn next_clock(self) -> u8 {
        if self.clock >= self.last {
            0
        } else {
            self.clock + 1
        }
    }
}

#[cfg(test)]
mod tests;

/// A user whose slot position within the line is fixed by the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FixedSlot {
    /// Memory refresh.
    Refresh,
    /// Disk DMA: the slot of the line, 0 to 2.
    Disk(u8),
    /// Audio DMA for the channel.
    Audio(u8),
    /// Sprite DMA: the sprite, and false for its first word of the line
    /// (position or image A), true for its second (control or image B).
    Sprite(u8, bool),
}

/// The fixed user of `slot`, if any. Whether the user
/// takes the slot depends on its DMA enable and its own state; an unused
/// fixed slot is free for the Copper, the Blitter and the processor.
#[must_use]
pub fn fixed_slot(slot: Slot) -> Option<FixedSlot> {
    let clock = slot.clock;
    match clock {
        _ if clock == slot.last => Some(FixedSlot::Refresh),
        0x01 | 0x03 | 0x05 => Some(FixedSlot::Refresh),
        0x07 | 0x09 | 0x0B => Some(FixedSlot::Disk((clock - 0x07) / 2)),
        0x0D | 0x0F | 0x11 | 0x13 => Some(FixedSlot::Audio((clock - 0x0D) / 2)),
        0x15..=0x33 if clock & 1 == 1 => {
            let index = (clock - FIRST_SPRITE_SLOT) / 2;
            Some(FixedSlot::Sprite(index / 2, index & 1 == 1))
        }
        _ => None,
    }
}

/// The register address on the bus in the refresh slot that is decided while
/// the counters are at `counter` (quirk 6). `None` when `slot` is not a
/// refresh slot.
#[must_use]
pub fn refresh_register(slot: Slot, counter: &Counter, totals: Totals) -> Option<Reg> {
    if fixed_slot(slot) != Some(FixedSlot::Refresh) {
        return None;
    }
    // The line number has already changed when the last slot of a line is
    // decided, and so has the length for slot $01.
    let last_equalisation = if counter.long_field { 7 } else { 8 };
    Some(if slot.clock == slot.last {
        if counter.line <= last_equalisation {
            Reg::STREQU
        } else if counter.line <= totals.blank_end {
            Reg::STRVBL
        } else {
            Reg::STRHOR
        }
    } else if slot.clock == REFRESH_SLOTS[0] && slot.long_line {
        Reg::STRLONG
    } else {
        Reg::NOOP
    })
}
