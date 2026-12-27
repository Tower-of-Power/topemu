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
//! 4. The Blitter's last area write does not yield to the processor,
//!    even when it is still pending after the interrupt request.
//!    (Consensus \[9]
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
//!    length. [`crate::planes`] has the sequencer. `DDFSTRT` and `DDFSTOP` have a resolution of 2 colour clocks.
//!    (Official for the resolution \[2]; consensus \[9]
//!    `custom.cpp:1258, 3830, 3841` for the mask, `9711-9730` for the
//!    comparison.)
//! 7. Sprite slots do not move with `FMODE` bits 3-2; each slot moves one,
//!    two or four words. (Official for the widths \[2]; consensus for the
//!    slots \[9] `custom.cpp:12275-12313`, \[11] `agnus_spritedma.v`.)
//! 8. A plane count above the maximum of the pattern fetches nothing.
//!    (Single source \[9] `custom.cpp:978-983, 1037-1044`; \[11] fetches the
//!    planes that have a slot.)
//! 9. The Copper's slots are the ones decided while the beam counter is odd.
//!    In a long line these are the even slots. A short line ends with an even
//!    count, `$E2`, and the next begins with another, `$00`: there the
//!    Copper asks once too early. An access it wants in slot `$E0` takes the
//!    bus, reads address 0 and is lost; the Copper repeats it in slot `$E1`,
//!    which it gets if no fetch uses it. The next one is `$00`. (Consensus
//!    \[9] `custom.cpp:9382-9392, 9487-9500` and \[10] `AgnusDma.cpp:33-41`,
//!    `Copper.cpp:244-252`. In \[10] an internal step of the Copper also
//!    takes slot `$E0`, and one that comes to slot `$E1` of a long line
//!    takes that; here neither does, as in \[9].)
//!    The same parity rule applies to the programmed last slot in the
//!    model. The observed fixed counts are the evidence for that choice
//!    (`U-4983`).
//! 10. `FMODE` bits 1-0 and 3-2 select 16, 32 or 64-bit fetch widths (official
//!     \[2]). In `FMODE` 1 to 3, wide DMA pointer increments suppress carries
//!     out of the address bits below the fetch width: bits 1-0 for 32-bit modes
//!     (1 and 2) and bits 2-0 for 64-bit mode (3), both for the slot increment
//!     and for a bit-plane modulo add. Wide Chip RAM reads follow each mode's
//!     bus steering: mode 1 duplicates the low word of an aligned long word
//!     when bit 1 is set; mode 2 duplicates the selected word of the aligned
//!     long word at every alignment, including aligned addresses (high word
//!     duplicated when bit 1 is clear, low word when bit 1 is set); mode 3
//!     reads the upper long word twice when bit 2 is set and duplicates the
//!     low word of each long word when bit 1 is set. (Single source \[9]
//!     `custom.cpp:9134-9217, 12159-12174, 12270-12357`; \[11]
//!     `agnus_bitplanedma.v:507-516` and `agnus_spritedma.v:159-176` use flat
//!     addition. `U-4901`.)
//!
//! # Known unknowns
//!
//! - `U-4901`: no hardware measurement backs the patterns of `FMODE` 1 to 3,
//!   wide pointer carry suppression, unaligned bus steering or `FMODE` 2 word
//!   duplication, and the references differ on quirks 2, 8 and 10 and on
//!   `DDFSTRT` equal to `DDFSTOP`. Quirk 4 is not confirmed for the CD32 board.
//! - `U-4983`: closing refresh priority and Copper retry at a programmed wrap.
//!
//! References are numbered in the crate header.

#[cfg(test)]
mod tests;

use core::fmt;

use top_state::pod_struct;

use crate::beam::{FixedSlot, Slot, fixed_slot};
use crate::blit::ADDRESS_MASK;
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

/// The shortest fetch unit, and the length of the final one (quirk 5).
pub const FINAL_UNIT: u8 = 8;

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
    /// Taken by the Copper and of no use to it (quirk 9).
    CopperLost,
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
            Self::CopperLost => f.write_str("CX"),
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

/// What a slot is to the Copper.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CopperTurn {
    /// Nothing: the position is not one of the Copper's, another user has
    /// it, or Copper DMA is off. The Copper stands still.
    None,
    /// The Copper can use it, for an access or for an internal step.
    Open,
    /// An access asked for here takes the bus and does not work (quirk 9).
    Lost,
}

/// What the Blitter wants in one colour clock.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BlitterRequest {
    /// Nothing.
    #[default]
    None,
    /// An internal cycle. The processor can use this slot for a transfer.
    Idle,
    /// An access.
    Access,
    /// The last write of an operation (quirk 4).
    Final,
}

/// The arbiter of the Chip RAM bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Allocator {
    /// Colour clocks in a row the processor has waited, up to
    /// [`PROCESSOR_PATIENCE`].
    pub waited: u8,
}

pod_struct!(Allocator {
    1 => waited: u8 => 0..4,
});

impl Allocator {
    /// The state after reset.
    pub const RESET: Self = Self { waited: 0 };
}

impl Default for Allocator {
    fn default() -> Self {
        Self::RESET
    }
}

impl Allocator {
    /// Decides the owner of `slot` and counts the wait of the processor. Call
    /// it once per colour clock.
    pub fn grant(&mut self, slot: Slot, dmacon: u16, requests: Requests) -> Owner {
        self.grant_with_blitter(slot, dmacon, requests).0
    }

    /// Decides the owner and whether the Blitter can advance. An internal
    /// Blitter cycle can coincide with a processor transfer, provided
    /// the processor did not take the slot through the wait rule.
    pub fn grant_with_blitter(
        &mut self,
        slot: Slot,
        dmacon: u16,
        requests: Requests,
    ) -> (Owner, bool) {
        let yields = requests.processor
            && self.waited >= PROCESSOR_PATIENCE
            && dmacon & BLTPRI == 0
            && blitter_can_yield(requests.blitter);
        let owner = Self::owner(slot, dmacon, requests, yields);
        let blitter_advances = owner == Owner::Blitter
            || (requests.blitter == BlitterRequest::Idle
                && enabled(dmacon, BLTEN)
                && !yields
                && matches!(owner, Owner::Free | Owner::Processor));
        self.waited = if requests.processor && owner != Owner::Processor {
            (self.waited + 1).min(PROCESSOR_PATIENCE)
        } else {
            0
        };
        (owner, blitter_advances)
    }

    fn owner(slot: Slot, dmacon: u16, requests: Requests, yields: bool) -> Owner {
        if let Some(owner) = above_the_copper(slot, dmacon, requests) {
            return owner;
        }
        if requests.copper {
            match copper_turn(slot, dmacon, requests) {
                CopperTurn::Open => return Owner::Copper,
                CopperTurn::Lost => return Owner::CopperLost,
                CopperTurn::None => {}
            }
        }
        if matches!(
            requests.blitter,
            BlitterRequest::Access | BlitterRequest::Final
        ) && enabled(dmacon, BLTEN)
            && !yields
        {
            Owner::Blitter
        } else if requests.processor {
            Owner::Processor
        } else {
            Owner::Free
        }
    }
}

/// What `slot` is to the Copper. The Copper also steps in slots in which it
/// does not use the bus, so it asks here whether it can; [`Allocator::grant`]
/// gives the same answer for an access. `requests.copper` is not used.
#[must_use]
pub fn copper_turn(slot: Slot, dmacon: u16, requests: Requests) -> CopperTurn {
    if !enabled(dmacon, COPEN) || above_the_copper(slot, dmacon, requests).is_some() {
        return CopperTurn::None;
    }
    // At an even terminal count the beam wraps from even to even. The
    // decision three clocks ahead of slot zero then loses a Copper access.
    let wraps_even = slot.last & 1 == 0;
    if wraps_even && slot.last.checked_sub(2) == Some(slot.clock) {
        return CopperTurn::Lost;
    }
    let open_parity = u8::from(wraps_even && slot.last.checked_sub(1) == Some(slot.clock));
    if slot.clock & 1 == open_parity {
        CopperTurn::Open
    } else {
        CopperTurn::None
    }
}

/// The owner of `slot` among the users with a higher priority than the
/// Copper.
fn above_the_copper(slot: Slot, dmacon: u16, requests: Requests) -> Option<Owner> {
    let fixed = fixed_slot(slot);
    match fixed {
        Some(FixedSlot::Refresh) => return Some(Owner::Refresh),
        Some(FixedSlot::Disk(index)) if enabled(dmacon, DSKEN) && bit(requests.disk, index) => {
            return Some(Owner::Disk);
        }
        Some(FixedSlot::Audio(channel))
            if enabled(dmacon, AUD0EN << channel) && bit(requests.audio, channel) =>
        {
            return Some(Owner::Audio(channel));
        }
        _ => {}
    }
    match (requests.fetch, fixed) {
        (Fetch::Plane(plane), _) if enabled(dmacon, BPLEN) => Some(Owner::Plane(plane)),
        (Fetch::Idle, Some(FixedSlot::Sprite(sprite, second)))
            if enabled(dmacon, SPREN) && bit(requests.sprites, sprite) =>
        {
            Some(Owner::Sprite(sprite, second))
        }
        _ => None,
    }
}

/// Whether the Blitter lets a processor that has waited long enough go
/// first. The last write of an operation does not (quirk 4). That this holds
/// on the console's board is an assumption, `U-4901`; no other place depends
/// on it.
fn blitter_can_yield(request: BlitterRequest) -> bool {
    request != BlitterRequest::Final
}

const fn enabled(dmacon: u16, channel: u16) -> bool {
    dmacon & DMAEN != 0 && dmacon & channel != 0
}

const fn bit(mask: u8, index: u8) -> bool {
    (mask >> index) & 1 != 0
}

/// Two-bit `FMODE` width and page-mode field: bits 1-0 for bit planes,
/// bits 3-2 for sprites (quirks 7 and 10).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FetchMode {
    /// 16-bit single-CAS fetch (1 word, 2 bytes).
    #[default]
    Normal,
    /// 32-bit single-CAS fetch (`BPL32` / `SPR32`, 2 words, 4 bytes).
    Wide32,
    /// 16-bit double-CAS fetch (`BPAGEM` / `SPAGEM`, 2 words, 4 bytes).
    DoubleCas16,
    /// 32-bit double-CAS fetch (`BPL32 | BPAGEM` / `SPR32 | SPAGEM`, 4 words,
    /// 8 bytes).
    Wide64,
}

impl FetchMode {
    /// Decodes a two-bit `FMODE` width field (bits 1-0).
    #[must_use]
    pub const fn from_field(field: u16) -> Self {
        match field & 3 {
            0 => Self::Normal,
            1 => Self::Wide32,
            2 => Self::DoubleCas16,
            _ => Self::Wide64,
        }
    }

    /// Bit-plane fetch mode from `FMODE` bits 1-0.
    #[must_use]
    pub const fn bitplanes(fmode: u16) -> Self {
        Self::from_field(fmode)
    }

    /// Sprite fetch mode from `FMODE` bits 3-2.
    #[must_use]
    pub const fn sprites(fmode: u16) -> Self {
        Self::from_field(fmode >> 2)
    }

    /// 16-bit words moved by one slot (1, 2 or 4).
    #[must_use]
    pub const fn words(self) -> u8 {
        match self {
            Self::Normal => 1,
            Self::Wide32 | Self::DoubleCas16 => 2,
            Self::Wide64 => 4,
        }
    }

    /// Bytes moved by one slot (2, 4 or 8).
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Normal => 2,
            Self::Wide32 | Self::DoubleCas16 => 4,
            Self::Wide64 => 8,
        }
    }

    /// Advances a Chip RAM DMA pointer by one fetch of this width plus a
    /// signed byte modulo, suppressing carries out of the low address bits
    /// below the fetch width (quirk 10).
    #[must_use]
    pub fn advance_pointer(self, address: u32, modulo: i16) -> u32 {
        let add = self.bytes();
        let low_mask = add - 1;
        let modulo = 0_u32.wrapping_add_signed(i32::from(modulo & !1));
        let high = (address & !low_mask)
            .wrapping_add(add)
            .wrapping_add(modulo & !low_mask);
        let low = address.wrapping_add(add).wrapping_add(modulo) & low_mask;
        (high | low) & ADDRESS_MASK
    }

    /// Reads 16, 32 or 64 bits from 32-bit big-endian Chip RAM at `address`
    /// under this mode's alignment and bus-steering rules (quirk 10).
    ///
    /// `read_long` returns the 4-byte-aligned big-endian long word containing
    /// its argument. The fetched bits are returned left-aligned from bit 63,
    /// with unused low bits zeroed so the value fits Lisa's 64-bit data
    /// registers directly.
    #[must_use]
    pub fn read(self, address: u32, mut read_long: impl FnMut(u32) -> u32) -> u64 {
        let duplicate_low = |long: u32| {
            let low = long & 0xFFFF;
            (low << 16) | low
        };
        match self {
            Self::Normal => {
                let long = read_long(address & !3);
                let word = if address & 2 == 0 {
                    long >> 16
                } else {
                    long & 0xFFFF
                };
                u64::from(word) << 48
            }
            Self::Wide32 => {
                let long = read_long(address & !3);
                let data = if address & 2 != 0 {
                    duplicate_low(long)
                } else {
                    long
                };
                u64::from(data) << 32
            }
            Self::DoubleCas16 => {
                let long = read_long(address & !3);
                let word = if address & 2 != 0 {
                    long & 0xFFFF
                } else {
                    long >> 16
                };
                u64::from((word << 16) | word) << 32
            }
            Self::Wide64 => {
                let base = address & !7;
                let (first, second) = if address & 4 != 0 {
                    (base | 4, base | 4)
                } else {
                    (base, base | 4)
                };
                let mut high = read_long(first);
                let mut low = read_long(second);
                if address & 2 != 0 {
                    high = duplicate_low(high);
                    low = duplicate_low(low);
                }
                (u64::from(high) << 32) | u64::from(low)
            }
        }
    }
}

/// Words one slot moves for a two-bit `FMODE` width field: bits 1-0 for bit
/// planes, bits 3-2 for sprites (quirk 7).
#[must_use]
pub const fn words_per_slot(field: u16) -> u8 {
    FetchMode::from_field(field).words()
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
        if self.block > FINAL_UNIT {
            self.block
        } else {
            FINAL_UNIT
        }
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
