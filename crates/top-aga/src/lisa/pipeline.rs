// SPDX-License-Identifier: MPL-2.0
//! Lisa: register-to-pixel pipeline delays (plan tickets R-5 and L-12).
//!
//! Register writes arrive on the register address bus during one colour clock
//! (eight super-high-resolution pixels) and become visible in Lisa's display
//! stages after the per-register delays tabulated in [`super`].
//!
//! # Zero point and coordinate system
//!
//! Each colour clock `c` (in [`crate::beam::Slot`] numbering) runs eight
//! super-high-resolution (35 ns) pixels; from slot `$03` through the end of
//! the line they start at horizontal counter `h_0 = (2c - 6) * 4 = 8c - 24`,
//! while slots `$00`..=`$02` continue the preceding line's 11-bit counter
//! until the reset at `$03`. A write delivered before the first pixel of
//! slot `c` starts with `elapsed = 0`.
//! Before each pixel is rendered, every pending write whose `elapsed` equals
//! one of its stage delays applies that stage in FIFO order; after the pixel
//! is rendered, every remaining entry increments `elapsed` by 1.
//!
//! A line strobe (`STREQU`, `STRVBL` or `STRHOR`) arrives in the last slot of
//! a line (`$E2` on a short line, `$E3` on a long line) and resets Lisa's
//! horizontal counter to `0` and the display window's per-line `BPL1DAT`
//! latches 32 super-high-resolution pixels (4 colour clocks) later, at the
//! start of slot `$03`, preserving `h_0 = 8c - 24` on both short (227-clock)
//! and long (228-clock) lines. `STRLONG` (slot `$01`) does not restart that
//! countdown because the closing refresh strobe itself already moves to `$E3`
//! on a long line. Pending resets are kept in a shift mask so short programmed
//! lines (`HTOTAL` 0 to 3) never overwrite an earlier pending reset.
//!
//! # Delay table (in super-high-resolution pixels)
//!
//! ```text
//! delay  register                    what changes
//!  6     BPLCON4 ESPRM, OSPRM        sprite colour bank
//!  6     SPRxDATA, SPRxDATB          the pattern a later match loads
//!  8     BPL1DAT                     sprites are allowed on this line
//! 10     COLORxx                     the entry
//! 14     SPRxPOS, SPRxCTL            position; CTL also disarms
//! 14     BPLCON4 BPLAM               exclusive-or of the pixel value
//! 14     FMODE                       sprite width; for bit planes the width
//!                                    waits for the next BPL1DAT
//! 14     BPL1DAT                     bit planes are allowed on this line
//! 16     SPRxDATA                    arms the sprite
//! 16     BPLxDAT / BPL1DAT           plane data; BPL1DAT copies all planes
//!                                    to the holding registers
//! 16     BPLCON0, 1, 2, 3            resolution, planes, scroll, priority,
//!                                    playfield offset, border
//! 16     DIWSTRT, DIWSTOP, DIWHIGH   window comparison values
//! 18     BPLCON0, BPLCON2            extra-half-brite on or off
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Colour writes and `BPLCON2`/`BPLCON3`.** A write to `COLORxx` uses
//!    the `BPLCON2` (`RDRAM`) and `BPLCON3` (`BANK`, `LOCT`) latched on the
//!    bus from the preceding colour clock, updating the palette table at once
//!    for read-back and low-half merging while keeping the pre-write 24-bit
//!    colour visible in the display pipeline for 10 super-high-resolution
//!    pixels. (Quirks 8 and 9 of [`super`]; single source \[9]
//!    `drawing.cpp:3812-3846, 4027-4045, 5468-5489`.)
//! 2. **Split-stage registers.** `BPLCON4` splits sprite banks (delay 6) from
//!    `BPLAM` (delay 14); `BPLCON0` and `BPLCON2` split display control
//!    (delay 16) from extra-half-brite enable/disable (delay 18); `SPRxDATA`
//!    splits pattern latch (delay 6) from arming (delay 16); `BPL1DAT` splits
//!    sprite line enable (delay 8), plane line enable (delay 14) and holding
//!    copy (delay 16). (Single source \[9]
//!    `drawing.cpp:3303-3400, 3503-3580, 3942-4125, 4224-4435, 5468-5516,
//!    7074-7240`.)
//! 3. **All `BPLxDAT` planes share delay 16.** Delaying planes 2 to 8 by the
//!    same 16 super-high-resolution pixels as `BPL1DAT` preserves the exact
//!    block boundary when back-to-back bit-plane blocks write `BPL8DAT` in
//!    the slot immediately after `BPL1DAT`.
//! 4. **FIFO tie-breaking.** When two writes from different colour clocks
//!    reach a stage on the same pixel (for example `FMODE` at delay 14 and
//!    `SPRxDATA` written one slot later at delay 6), the earlier write
//!    applies first.
//! 5. **`CLXCON` and `CLXCON2`.** Collision control registers are not in the
//!    R-5 delay table and take effect at the bus write (`U-4902`).
//!
//! # Known unknowns
//!
//! - `U-4902`: no hardware measurement backs the per-register delays.
//!
//! References are numbered in the crate header.

use top_state::{pod_enum, pod_struct};

/// Delay in super-high-resolution pixels for `BPLCON4` sprite banks (`ESPRM`, `OSPRM`).
pub const DELAY_SPRITE_BANK: u8 = 6;
/// Delay in super-high-resolution pixels for `SPRxDATA` / `SPRxDATB` data latch.
pub const DELAY_SPRITE_DATA: u8 = 6;
/// Delay in super-high-resolution pixels for `BPL1DAT` enabling sprites on the line.
pub const DELAY_BPL1_SPRITES: u8 = 8;
/// Delay in super-high-resolution pixels for `COLORxx` becoming visible.
pub const DELAY_COLOR: u8 = 10;
/// Delay in super-high-resolution pixels for `SPRxPOS` / `SPRxCTL`.
pub const DELAY_SPRITE_POS: u8 = 14;
/// Delay in super-high-resolution pixels for `BPLCON4` `BPLAM`.
pub const DELAY_BPLAM: u8 = 14;
/// Delay in super-high-resolution pixels for `FMODE` (sprite width and `SSCAN2`).
pub const DELAY_FMODE: u8 = 14;
/// Delay in super-high-resolution pixels for `BPL1DAT` enabling bit planes on the line.
pub const DELAY_BPL1_PLANES: u8 = 14;
/// Delay in super-high-resolution pixels for `SPRxDATA` arming the sprite.
pub const DELAY_SPRITE_ARM: u8 = 16;
/// Delay in super-high-resolution pixels for `BPLxDAT` / `BPL1DAT` holding copy.
pub const DELAY_BPL_DATA: u8 = 16;
/// Delay in super-high-resolution pixels for `BPLCON0`..`BPLCON3` display fields.
pub const DELAY_BPLCON: u8 = 16;
/// Delay in super-high-resolution pixels for `DIWSTRT`, `DIWSTOP`, `DIWHIGH`.
pub const DELAY_DIW: u8 = 16;
/// Delay in super-high-resolution pixels for `BPLCON0` / `BPLCON2` extra-half-brite.
pub const DELAY_EHB: u8 = 18;
/// Delay in super-high-resolution pixels from a line strobe (`STREQU`,
/// `STRVBL` or `STRHOR`) to resetting Lisa's horizontal counter at slot `$03`.
pub const DELAY_LINE_RESET: u8 = 32;

/// Maximum writes held simultaneously in the pipeline. On the real bus at
/// most one write arrives every 8 super-high-resolution pixels and the
/// longest delay is 18, so hardware uses at most 3 slots; 16 accommodates
/// multi-register bursts in unit tests without overflowing.
pub const CAPACITY: usize = 16;

/// Which delayed Lisa register write a [`PipelineEntry`] carries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum WriteKind {
    BplCon0 = 0,
    BplCon1 = 1,
    BplCon2 = 2,
    BplCon3 = 3,
    BplCon4 = 4,
    Fmode = 5,
    Color = 6,
    DiwStrt = 7,
    DiwStop = 8,
    DiwHigh = 9,
    PlaneDma = 10,
    PlaneWord = 11,
    SpritePos = 12,
    SpriteCtl = 13,
    SpriteDataA = 14,
    SpriteDataB = 15,
    SpriteWordA = 16,
    SpriteWordB = 17,
}

pod_enum!(WriteKind: u8 {
    BplCon0 = 0,
    BplCon1 = 1,
    BplCon2 = 2,
    BplCon3 = 3,
    BplCon4 = 4,
    Fmode = 5,
    Color = 6,
    DiwStrt = 7,
    DiwStop = 8,
    DiwHigh = 9,
    PlaneDma = 10,
    PlaneWord = 11,
    SpritePos = 12,
    SpriteCtl = 13,
    SpriteDataA = 14,
    SpriteDataB = 15,
    SpriteWordA = 16,
    SpriteWordB = 17,
});

impl WriteKind {
    /// Final delay (in super-high-resolution pixels) after which this entry retires.
    #[must_use]
    pub const fn max_delay(self) -> u8 {
        match self {
            Self::BplCon0 | Self::BplCon2 => DELAY_EHB,
            Self::BplCon1
            | Self::BplCon3
            | Self::DiwStrt
            | Self::DiwStop
            | Self::DiwHigh
            | Self::PlaneDma
            | Self::PlaneWord
            | Self::SpriteDataA
            | Self::SpriteWordA => DELAY_BPLCON,
            Self::BplCon4 | Self::Fmode | Self::SpritePos | Self::SpriteCtl => DELAY_BPLAM,
            Self::Color => DELAY_COLOR,
            Self::SpriteDataB | Self::SpriteWordB => DELAY_SPRITE_DATA,
        }
    }

    /// Whether `index` and `data` obey this kind's invariants.
    #[must_use]
    const fn valid_payload(self, index: u8, data: u64) -> bool {
        match self {
            Self::BplCon0
            | Self::BplCon1
            | Self::BplCon2
            | Self::BplCon3
            | Self::BplCon4
            | Self::Fmode
            | Self::DiwStrt
            | Self::DiwStop
            | Self::DiwHigh => index == 0 && data <= 0xFFFF,
            Self::Color => data <= 0x00FF_FFFF,
            Self::PlaneDma | Self::SpriteDataA | Self::SpriteDataB => index < 8,
            Self::PlaneWord
            | Self::SpritePos
            | Self::SpriteCtl
            | Self::SpriteWordA
            | Self::SpriteWordB => index < 8 && data <= 0xFFFF,
        }
    }
}

/// One in-flight register write inside Lisa's display pipeline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PipelineEntry {
    /// Register write class.
    pub kind: WriteKind,
    /// Plane (0..8), sprite (0..8), palette entry (0..=255), or 0.
    pub index: u8,
    /// Super-high-resolution pixels elapsed since the write arrived.
    pub elapsed: u8,
    /// Payload: 64-bit DMA word, 16-bit register word, or pre-write 24-bit RGB
    /// for [`WriteKind::Color`].
    pub data: u64,
}

pod_struct!(PipelineEntry {
    1 => kind: WriteKind,
    2 => index: u8,
    3 => elapsed: u8 => 0..19,
    4 => data: u64,
});

impl PipelineEntry {
    /// Canonical value stored in unused queue slots.
    pub const EMPTY: Self = Self {
        kind: WriteKind::BplCon0,
        index: 0,
        elapsed: 0,
        data: 0,
    };

    /// Constructs a new pending 16-bit register write.
    #[must_use]
    pub fn word(kind: WriteKind, index: u8, value: u16) -> Self {
        Self {
            kind,
            index,
            elapsed: 0,
            data: u64::from(value),
        }
    }

    /// Constructs a new pending 64-bit DMA write.
    #[must_use]
    pub const fn wide(kind: WriteKind, index: u8, data: u64) -> Self {
        Self {
            kind,
            index,
            elapsed: 0,
            data,
        }
    }

    /// Constructs a new pending colour-table override holding the pre-write
    /// 24-bit RGB value.
    #[must_use]
    pub fn color(slot: u8, before_rgb: u32) -> Self {
        Self {
            kind: WriteKind::Color,
            index: slot,
            elapsed: 0,
            data: u64::from(before_rgb & 0x00FF_FFFF),
        }
    }

    /// Low 16 bits of [`Self::data`].
    #[must_use]
    pub const fn low_word(self) -> u16 {
        let [.., high, low] = self.data.to_be_bytes();
        u16::from_be_bytes([high, low])
    }

    /// Low 24 bits of [`Self::data`].
    #[must_use]
    pub const fn low_rgb(self) -> u32 {
        let [.., r, g, b] = self.data.to_be_bytes();
        u32::from_be_bytes([0, r, g, b])
    }
}

impl Default for PipelineEntry {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Fixed-capacity FIFO of in-flight writes inside Lisa.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pipeline {
    /// Active entries live in `entries[..len]` in FIFO order; the tail holds
    /// [`PipelineEntry::EMPTY`].
    pub entries: [PipelineEntry; CAPACITY],
    /// Number of active entries.
    pub len: u8,
}

pod_struct!(Pipeline {
    1 => entries: [PipelineEntry; CAPACITY],
    2 => len: u8 => 0..17,
});

impl Pipeline {
    /// Empty pipeline after reset.
    pub const RESET: Self = Self {
        entries: [PipelineEntry::EMPTY; CAPACITY],
        len: 0,
    };

    /// Whether the pipeline has no pending writes.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Active entries in FIFO order.
    #[must_use]
    pub fn active(&self) -> &[PipelineEntry] {
        &self.entries[..usize::from(self.len)]
    }

    /// Mutable active entries in FIFO order.
    pub fn active_mut(&mut self) -> &mut [PipelineEntry] {
        &mut self.entries[..usize::from(self.len)]
    }

    /// Appends `entry`. If full, pops and returns the oldest entry first so
    /// the caller can flush its remaining stages.
    pub fn push(&mut self, entry: PipelineEntry) -> Option<PipelineEntry> {
        let len = usize::from(self.len);
        if len == CAPACITY {
            let oldest = self.entries[0];
            self.entries.copy_within(1..CAPACITY, 0);
            self.entries[CAPACITY - 1] = entry;
            Some(oldest)
        } else {
            self.entries[len] = entry;
            self.len += 1;
            None
        }
    }

    /// Increments `elapsed` on every active entry after a pixel is rendered.
    pub fn tick(&mut self) {
        for entry in self.active_mut() {
            entry.elapsed += 1;
        }
    }

    /// Validates all active entries and canonical zeroing of the unused tail.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let len = usize::from(self.len);
        if len > CAPACITY {
            return false;
        }
        for entry in &self.entries[..len] {
            if entry.elapsed > entry.kind.max_delay()
                || !entry.kind.valid_payload(entry.index, entry.data)
            {
                return false;
            }
        }
        if !self.entries[..len]
            .windows(2)
            .all(|pair| pair[0].elapsed >= pair[1].elapsed)
        {
            return false;
        }
        self.entries[len..]
            .iter()
            .all(|entry| *entry == PipelineEntry::EMPTY)
    }
}

impl Default for Pipeline {
    fn default() -> Self {
        Self::RESET
    }
}
