// SPDX-License-Identifier: MPL-2.0
//! Alice: the owner of each colour clock, and the bit-plane fetch patterns.
//!
//! [`Allocator::grant`] is the only place that decides who has the Chip RAM
//! bus. The engines of the DMA channels say what they want in
//! [`Requests`]; the allocator applies the fixed slots of [`crate::beam`],
//! `DMACON` and the priorities, and returns one [`Owner`]. It does not move
//! data and it calls nobody.
//!
//! # Priorities
//!
//! ```text
//! 1  refresh, disk, audio   each in its own slots only
//! 2  bit planes             the slots of the fetch pattern below
//! 3  sprites                their own slots, unless bit planes are running
//! 4  Copper                 even colour clocks
//! 5  Blitter                any clock, but see quirk 3
//! 6  processor              any clock
//! ```
//!
//! (Official \[1] "Blitter operations and system DMA".)
//!
//! # Bit-plane fetch patterns
//!
//! A fetch block starts at `DDFSTRT` and repeats until the fetch ends. One
//! slot moves 16, 32 or 64 bits by `FMODE`, and still takes one colour
//! clock. Planes above the selected count leave their slot free. `-` is a
//! slot that no plane uses.
//!
//! ```text
//! FMODE 1-0  resolution  block  planes  plane fetched, from the block start
//! 0          low          8     8       8 4 6 2 7 3 5 1
//! 0          high         4     4       4 2 3 1
//! 0          super-high   2     2       2 1
//! 1 or 2     low         16     8       8 4 6 2 7 3 5 1, then 8 free
//! 1 or 2     high         8     8       8 4 6 2 7 3 5 1
//! 1 or 2     super-high   4     4       4 2 3 1
//! 3          low         32     8       8 4 6 2 7 3 5 1, then 24 free
//! 3          high        16     8       8 4 6 2 7 3 5 1, then 8 free
//! 3          super-high   8     8       8 4 6 2 7 3 5 1
//! ```
//!
//! `FMODE` 0 with up to six low-resolution or four high-resolution planes
//! is official \[1], figures 6-11 and 6-12. The other rows are a consensus of \[9]
//! `custom.cpp:962-1040` and \[11] `agnus_bitplanedma.v:479-491`, which
//! agree on every slot. No measurement on hardware is cited by either.
//!
//! # Behaviour and quirks
//!
//! 1. A fetch channel that does not use its slot leaves it to the lower
//!    priorities. (Official \[1].) Refresh always uses its four.
//! 2. While the bit-plane sequencer runs, a sprite loses its slot even when
//!    no plane uses it: `DDFSTRT` = `$30` costs sprite 7 whatever the number
//!    of planes. (Official for sprite 7 \[1] "Fetching data in a scrolled
//!    playfield"; the general rule is a consensus of \[9]
//!    `custom.cpp:9931-9950` and \[10] `Agnus.cpp:841-849`. \[11] takes the
//!    slot from the sprite only when a plane uses it.) \[9] also lets a
//!    sprite collide with the last clock of a fetch; that is not modelled.
//! 3. With `BLTPRI` clear, a processor that has waited three colour clocks
//!    in a row takes the next one from the Blitter. With `BLTPRI` set, the
//!    Blitter keeps every clock it wants. (Official \[1]; clocks lost to any
//!    user count, \[9] `blitter.cpp:1755`, `custom.cpp:12797-12804`, \[11]
//!    `agnus.v:426-430`. \[10] lets the
//!    processor in after two, `Agnus.cpp:528-533`, `AgnusDma.cpp:50, 75`.)
//! 4. The Blitter's last write, after its interrupt request is raised, does
//!    not yield to the processor. (Consensus \[9]
//!    `custom.cpp:12959-12966`, \[11] `agnus.v:208`. \[9] places the cause in
//!    the board logic of two AGA computers; that the CD32 board has it too is
//!    assumed, `U-4901`.)
//! 5. The fetch runs in units of 8 colour clocks, or one block when that is
//!    longer. It ends with the first unit that starts at or after `DDFSTOP`
//!    or the hardware limit, whichever comes first. Of that final unit only
//!    the first 8 clocks run. (Official for 8-clock units \[1]; consensus for
//!    longer ones, \[9] `custom.cpp:9641-9685` and \[11]
//!    `agnus_bitplanedma.v:445-470`.)
//! 6. The block starts at `DDFSTRT` itself, not at a multiple of its
//!    length. `DDFSTRT` and `DDFSTOP` have a resolution of 2 colour clocks.
//!    (Official for the resolution \[2]; consensus \[9]
//!    `custom.cpp:1258, 3830, 3841` for the mask, `9711-9730` for the
//!    comparison.)
//! 7. Sprite slots do not move with `FMODE` bits 3-2; each slot moves one,
//!    two or four words. (Official for the widths \[2]; consensus for the
//!    slots \[9] `custom.cpp:12275-12313`, \[11] `agnus_spritedma.v`.)
//! 8. A plane count above the maximum of the pattern fetches nothing.
//!    (Single source \[9] `custom.cpp:978-983, 1037-1044`; \[11] fetches the
//!    planes that have a slot.)
//!
//! # Known unknowns
//!
//! - `U-4901`: no hardware measurement backs the patterns of `FMODE` 1 to
//!   3, and the references differ on quirks 2 and 8 and on `DDFSTRT` equal
//!   to `DDFSTOP`. Quirk 4 is not confirmed for the CD32 board.
//!
//! References are numbered in the crate header.

#[cfg(test)]
mod tests;

use core::fmt;

use top_state::pod_struct;

use crate::beam::{FETCH_HARD_START, FixedSlot, fixed_slot};
use crate::lisa::{HIRES, SHRES};

/// `DMACON`: the Blitter keeps every colour clock it wants.
pub const BLTPRI: u16 = 0x0400;
/// `DMACON`: master enable of all the channels below.
pub const DMAEN: u16 = 0x0200;
/// `DMACON`: bit planes.
pub const BPLEN: u16 = 0x0100;
/// `DMACON`: Copper.
pub const COPEN: u16 = 0x0080;
/// `DMACON`: Blitter.
pub const BLTEN: u16 = 0x0040;
/// `DMACON`: sprites.
pub const SPREN: u16 = 0x0020;
/// `DMACON`: disk.
pub const DSKEN: u16 = 0x0010;
/// `DMACON`: audio channel 0; channel `n` is this bit shifted left by `n`.
pub const AUD0EN: u16 = 0x0001;

/// Colour clocks in a row the processor waits before it takes one from the
/// Blitter (quirk 3).
pub const PROCESSOR_PATIENCE: u8 = 3;

/// The clock at which the hardware limit ends a fetch (quirk 5).
const FETCH_LIMIT: u8 = 0xD7;
/// The shortest fetch unit, and the length of the final one.
const UNIT: u8 = 8;

/// Who has the Chip RAM bus during one colour clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Owner {
    /// Nobody asked for it.
    Free,
    /// Memory refresh.
    Refresh,
    /// Disk DMA.
    Disk,
    /// Audio DMA of the channel, 0 to 3.
    Audio(u8),
    /// Bit-plane DMA of the plane, 0 to 7.
    Plane(u8),
    /// Sprite DMA: the sprite, and true for its second slot of the line.
    Sprite(u8, bool),
    /// The Copper.
    Copper,
    /// The Blitter.
    Blitter,
    /// The processor.
    Processor,
}

impl fmt::Display for Owner {
    /// Two characters per owner, with planes numbered from 1 as in the
    /// manual, so that a line prints as a table.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Free => f.write_str("--"),
            Self::Refresh => f.write_str("RF"),
            Self::Disk => f.write_str("DK"),
            Self::Audio(channel) => write!(f, "A{channel}"),
            Self::Plane(plane) => write!(f, "P{}", plane + 1),
            Self::Sprite(sprite, _) => write!(f, "S{sprite}"),
            Self::Copper => f.write_str("CO"),
            Self::Blitter => f.write_str("BL"),
            Self::Processor => f.write_str("CP"),
        }
    }
}

/// What the bit-plane sequencer does in one colour clock.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Fetch {
    /// It is not running: sprites can use their slots.
    #[default]
    Idle,
    /// It is running, and no plane uses this clock (quirk 2).
    Unused,
    /// It fetches the plane, 0 to 7.
    Plane(u8),
}

/// What the users of the bus want in one colour clock. A request says that
/// the user has work; the allocator applies the slots and `DMACON`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Requests {
    /// Disk slots wanted in this line, bit 0 for the first.
    pub disk: u8,
    /// Audio channels that want data, bit 0 for channel 0.
    pub audio: u8,
    /// The state of the bit-plane sequencer.
    pub fetch: Fetch,
    /// Sprites that want their slots in this line, bit 0 for sprite 0.
    pub sprites: u8,
    /// The Copper wants an access.
    pub copper: bool,
    /// What the Blitter wants.
    pub blitter: BlitterRequest,
    /// The processor waits for an access.
    pub processor: bool,
}

/// What the Blitter wants in one colour clock.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BlitterRequest {
    /// Nothing.
    #[default]
    None,
    /// An access.
    Access,
    /// The last write of an operation (quirk 4).
    Final,
}

/// The arbiter of the Chip RAM bus.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Allocator {
    /// Colour clocks in a row the processor has waited, up to
    /// [`PROCESSOR_PATIENCE`].
    pub waited: u8,
}

pod_struct!(Allocator {
    1 => waited: u8 => 0..4,
});

impl Allocator {
    /// Decides the owner of colour clock `clock` and counts the wait of the
    /// processor. Call it once per colour clock.
    pub fn grant(&mut self, clock: u8, dmacon: u16, requests: Requests) -> Owner {
        let owner = self.owner(clock, dmacon, requests);
        self.waited = if requests.processor && owner != Owner::Processor {
            (self.waited + 1).min(PROCESSOR_PATIENCE)
        } else {
            0
        };
        owner
    }

    fn owner(self, clock: u8, dmacon: u16, requests: Requests) -> Owner {
        let enabled = |channel: u16| dmacon & DMAEN != 0 && dmacon & channel != 0;
        let fixed = fixed_slot(clock);
        match fixed {
            Some(FixedSlot::Refresh) => return Owner::Refresh,
            Some(FixedSlot::Disk(index)) if enabled(DSKEN) && bit(requests.disk, index) => {
                return Owner::Disk;
            }
            Some(FixedSlot::Audio(channel))
                if enabled(AUD0EN << channel) && bit(requests.audio, channel) =>
            {
                return Owner::Audio(channel);
            }
            _ => {}
        }
        match (requests.fetch, fixed) {
            (Fetch::Plane(plane), _) if enabled(BPLEN) => return Owner::Plane(plane),
            (Fetch::Idle, Some(FixedSlot::Sprite(sprite, second)))
                if enabled(SPREN) && bit(requests.sprites, sprite) =>
            {
                return Owner::Sprite(sprite, second);
            }
            _ => {}
        }
        if requests.copper && enabled(COPEN) && clock & 1 == 0 {
            return Owner::Copper;
        }
        let yields = requests.processor
            && self.waited >= PROCESSOR_PATIENCE
            && dmacon & BLTPRI == 0
            && requests.blitter != BlitterRequest::Final;
        if requests.blitter != BlitterRequest::None && enabled(BLTEN) && !yields {
            Owner::Blitter
        } else if requests.processor {
            Owner::Processor
        } else {
            Owner::Free
        }
    }
}

const fn bit(mask: u8, index: u8) -> bool {
    (mask >> index) & 1 != 0
}

/// Words one slot moves for a two-bit `FMODE` width field: bits 1-0 for bit
/// planes, bits 3-2 for sprites (quirk 7).
#[must_use]
pub const fn words_per_slot(field: u16) -> u8 {
    match field & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => 4,
    }
}

/// The order of planes in a block, by the number of planes it can hold.
/// Planes count from 1 as in the table of the module header.
const ORDER_8: [u8; 8] = [8, 4, 6, 2, 7, 3, 5, 1];
const ORDER_4: [u8; 4] = [4, 2, 3, 1];
const ORDER_2: [u8; 2] = [2, 1];

/// The fetch pattern of one resolution and fetch width.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pattern {
    block: u8,
}

impl Pattern {
    /// The pattern `BPLCON0` and `FMODE` select. `SHRES` wins over `HIRES`.
    #[must_use]
    pub const fn new(bplcon0: u16, fmode: u16) -> Self {
        let base = if bplcon0 & SHRES != 0 {
            2
        } else if bplcon0 & HIRES != 0 {
            4
        } else {
            8
        };
        Self {
            block: base * words_per_slot(fmode),
        }
    }

    /// Colour clocks in a block: each plane is fetched once per block.
    #[must_use]
    pub const fn block(self) -> u8 {
        self.block
    }

    /// Colour clocks in a unit: the fetch ends only between units (quirk 5).
    #[must_use]
    pub const fn unit(self) -> u8 {
        if self.block > UNIT { self.block } else { UNIT }
    }

    /// The most planes the pattern has slots for.
    #[must_use]
    pub const fn max_planes(self) -> u8 {
        if self.block > 8 { 8 } else { self.block }
    }

    /// What happens `offset` colour clocks after the start of the fetch with
    /// `planes` planes selected. A count above [`Self::max_planes`] fetches
    /// nothing.
    #[must_use]
    pub fn at(self, offset: u8, planes: u8) -> Fetch {
        let order: &[u8] = match self.max_planes() {
            8 => &ORDER_8,
            4 => &ORDER_4,
            _ => &ORDER_2,
        };
        match order.get(usize::from(offset % self.block)) {
            Some(&plane) if plane <= planes && planes <= self.max_planes() => {
                Fetch::Plane(plane - 1)
            }
            _ => Fetch::Unused,
        }
    }
}

/// The fetch of a whole line whose registers do not change during the line
/// (quirks 5 and 6). The bit-plane engine follows changes clock by clock;
/// this is the result it has to give when there are none.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Window {
    pattern: Pattern,
    /// First colour clock.
    pub start: u8,
    /// First colour clock after the fetch.
    pub end: u8,
}

impl Window {
    /// The fetch between `ddfstrt` and `ddfstop`, or `None` when the start
    /// is after the hardware limit. A stop that is not after the start is
    /// never reached, so the hardware limit ends the fetch (\[9]; `U-4901`).
    #[must_use]
    pub fn new(pattern: Pattern, ddfstrt: u16, ddfstop: u16) -> Option<Self> {
        let [_, start] = (ddfstrt & 0x00FE).to_be_bytes();
        let [_, stop] = (ddfstop & 0x00FE).to_be_bytes();
        if start > FETCH_LIMIT {
            return None;
        }
        let stop = if stop > start {
            stop.min(FETCH_LIMIT)
        } else {
            FETCH_LIMIT
        };
        let start = start.max(FETCH_HARD_START);
        let units = stop.saturating_sub(start).div_ceil(pattern.unit());
        let end = u16::from(start) + u16::from(units) * u16::from(pattern.unit()) + u16::from(UNIT);
        Some(Self {
            pattern,
            start,
            end: u8::try_from(end).unwrap_or(u8::MAX),
        })
    }

    /// The state of the sequencer at colour clock `clock`.
    #[must_use]
    pub fn at(self, clock: u8, planes: u8) -> Fetch {
        if clock < self.start || clock >= self.end {
            Fetch::Idle
        } else {
            self.pattern.at(clock - self.start, planes)
        }
    }
}
