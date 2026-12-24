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
//! 3. The fourth memory-refresh slot sits at the end of the line (`$E2`)
//!    rather than next to the other three. (Consensus \[8].)
//! 4. Bit-plane fetches cannot start before `$18` or continue past `$D8`
//!    whatever the data-fetch registers say. (Official \[1].)
//!
//! # Known unknowns
//!
//! - `U-4901`: hardware evidence for the fetch patterns of `FMODE` values 1
//!   to 3, which are in [`crate::slot`].
//!
//! References are numbered in the crate header.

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

/// The memory-refresh slots (quirk 3).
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

/// The fixed user of colour clock `color_clock`, if any. Whether the user
/// takes the slot depends on its DMA enable and its own state; an unused
/// fixed slot is free for the Copper, the Blitter and the processor.
#[must_use]
pub fn fixed_slot(color_clock: u8) -> Option<FixedSlot> {
    match color_clock {
        0x01 | 0x03 | 0x05 | 0xE2 => Some(FixedSlot::Refresh),
        0x07 | 0x09 | 0x0B => Some(FixedSlot::Disk((color_clock - 0x07) / 2)),
        0x0D | 0x0F | 0x11 | 0x13 => Some(FixedSlot::Audio((color_clock - 0x0D) / 2)),
        0x15..=0x33 if color_clock & 1 == 1 => {
            let index = (color_clock - FIRST_SPRITE_SLOT) / 2;
            Some(FixedSlot::Sprite(index / 2, index & 1 == 1))
        }
        _ => None,
    }
}
