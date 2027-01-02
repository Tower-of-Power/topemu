// SPDX-License-Identifier: MPL-2.0
//! The cartridge flash device of the parent module's spec (§§1–6), as pure
//! state machines. The system owns decode, bus timing and the array bytes. A
//! write returns at most one [`Effect`] for the caller to apply to its array.
//!
//! Choices this file makes where the spec leaves room (all single-source
//! baselines are the spec's own words):
//!
//! - Erase and protect confirmations are accepted after either setup byte
//!   (`$80` or `$9A`), and `$10` only at the `$5555` alias. A malformed
//!   cycle returns to array mode (spec §3).
//! - A timed operation keeps its deadline in absolute system ticks. A poll at
//!   the deadline tick still sees status, because samples use the state
//!   strictly before the tick (ADR-0019 tie table, "Timed flash completion").
//! - A program that wants a zero-to-one transition takes the ordinary program
//!   time and leaves the cell AND data, like any other (spec §5, U-1354).

use alloc::{boxed::Box, vec};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use sha1::{Digest, Sha1};
use top_state::{MemBlock, Pod, StateError, Stateful};

/// Command-address aliases: the low 15 bits (spec §3, ares baseline).
const ALIAS: u32 = 0x7fff;
const UNLOCK_1: u32 = 0x5555;
const UNLOCK_2: u32 = 0x2aaa;
/// Deadline of a program that never ends. No write starts one. A File saved
/// before behaviour epoch 10 can hold it, and [`Flash::load_scalars`] ends it.
const STALLED: u64 = u64::MAX;
/// Largest window one select can address.
pub const WINDOW: u32 = 0x20_0000;

/// Flash density within the SNK family (spec §1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Density {
    Mbit4,
    Mbit8,
    Mbit16,
}

impl Density {
    #[must_use]
    pub const fn bytes(self) -> u32 {
        match self {
            Self::Mbit4 => 0x8_0000,
            Self::Mbit8 => 0x10_0000,
            Self::Mbit16 => 0x20_0000,
        }
    }
    /// Ordinary 64 KiB blocks. The four boot blocks follow them.
    const fn ordinary(self) -> u8 {
        match self {
            Self::Mbit4 => 7,
            Self::Mbit8 => 15,
            Self::Mbit16 => 31,
        }
    }
    /// Total blocks, numbered from zero in each chip.
    #[must_use]
    pub const fn blocks(self) -> u8 {
        self.ordinary() + 4
    }
    /// Start and length of block `n`, if it exists.
    #[must_use]
    pub const fn block(self, n: u8) -> Option<(u32, u32)> {
        let k = self.ordinary();
        if n < k {
            return Some((n as u32 * 0x1_0000, 0x1_0000));
        }
        let top = k as u32 * 0x1_0000;
        match n - k {
            0 => Some((top, 0x8000)),
            1 => Some((top + 0x8000, 0x2000)),
            2 => Some((top + 0xa000, 0x2000)),
            3 => Some((top + 0xc000, 0x4000)),
            _ => None,
        }
    }
    /// The block holding chip-relative byte `offset`.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)] // below the ordinary count, at most 30
    pub const fn block_of(self, offset: u32) -> Option<u8> {
        if offset >= self.bytes() {
            return None;
        }
        let k = self.ordinary();
        let ordinary = offset >> 16;
        if ordinary < k as u32 {
            return Some(ordinary as u8);
        }
        Some(match offset & 0xffff {
            0..=0x7fff => k,
            0x8000..=0x9fff => k + 1,
            0xa000..=0xbfff => k + 2,
            _ => k + 3,
        })
    }
    const fn code(self) -> u8 {
        match self {
            Self::Mbit4 => 4,
            Self::Mbit8 => 8,
            Self::Mbit16 => 16,
        }
    }
    /// The Toshiba pair the project defaults to (spec §1).
    const fn toshiba_device(self) -> u8 {
        match self {
            Self::Mbit4 => 0xab,
            Self::Mbit8 => 0x2c,
            Self::Mbit16 => 0x2f,
        }
    }
    /// Smallest profile holding `len` bytes.
    const fn smallest(len: usize) -> Option<Self> {
        match len {
            1..=0x8_0000 => Some(Self::Mbit4),
            0x8_0001..=0x10_0000 => Some(Self::Mbit8),
            0x10_0001..=0x20_0000 => Some(Self::Mbit16),
            _ => None,
        }
    }
}

/// One fitted chip. The IDs are what autoselect reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Chip {
    pub density: Density,
    pub manufacturer: u8,
    pub device: u8,
    /// Program, erase and protect take effect only on a writable chip.
    pub writable: bool,
}

impl Chip {
    /// The default retail profile of a density: Toshiba, writable.
    #[must_use]
    pub const fn toshiba(density: Density) -> Self {
        Self {
            density,
            manufacturer: 0x98,
            device: density.toshiba_device(),
            writable: true,
        }
    }
    /// Whether the ID pair is a known SNK profile of this density (spec §1).
    #[must_use]
    pub const fn known_ids(self) -> bool {
        matches!(
            (self.density, self.manufacturer, self.device),
            (Density::Mbit4, 0x98, 0xab)
                | (Density::Mbit8, 0x98 | 0xec, 0x2c)
                | (Density::Mbit16, 0x98 | 0xec, 0x2f)
        )
    }
}

/// Reported busy durations in system ticks. `None` is the ares baseline:
/// the operation completes at once (spec §5). Durations apply to chips of
/// `scope` only, or to all of them when it is `None`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timing {
    pub scope: Option<Density>,
    pub program: Option<u64>,
    /// Erase of an 8 KiB block.
    pub erase_8k: Option<u64>,
    /// Erase of a 64 KiB block.
    pub erase_64k: Option<u64>,
}

impl Timing {
    /// Every operation completes immediately.
    pub const IMMEDIATE: Self = Self {
        scope: None,
        program: None,
        erase_8k: None,
        erase_64k: None,
    };
    /// The hardware report of spec §5: 33 us, 57.5 ms and 441 ms on the
    /// 12,288,000 Hz grid, rounded up, for the tested 16 Mbit device only.
    pub const MEASURED_16M: Self = Self {
        scope: Some(Density::Mbit16),
        program: Some(406),
        erase_8k: Some(706_560),
        erase_64k: Some(5_419_008),
    };
    fn program_for(self, chip: Chip) -> Option<u64> {
        if self.scope.is_some_and(|d| d != chip.density) {
            return None;
        }
        self.program
    }
    fn erase_for(self, chip: Chip, length: u32) -> Option<u64> {
        if self.scope.is_some_and(|d| d != chip.density) {
            return None;
        }
        match length {
            0x2000 => self.erase_8k,
            0x1_0000 => self.erase_64k,
            _ => None,
        }
    }
}

/// What a cartridge presents: up to two chips and a timing profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Profile {
    pub chips: [Option<Chip>; 2],
    pub timing: Timing,
}

impl Profile {
    /// Canonical bytes for state identity (ADR-0019 IDEN): presence, IDs,
    /// capacity and writable status per select, then the timing profile.
    #[must_use]
    pub fn identity(&self) -> [u8; 40] {
        let mut out = [0; 40];
        for (i, chip) in self.chips.iter().enumerate() {
            if let Some(c) = chip {
                out[i * 5..i * 5 + 5].copy_from_slice(&[
                    1,
                    c.manufacturer,
                    c.device,
                    c.density.code(),
                    u8::from(c.writable),
                ]);
            }
        }
        let t = self.timing;
        out[10] = t.scope.map_or(0, Density::code);
        for (i, v) in [t.program, t.erase_8k, t.erase_64k].into_iter().enumerate() {
            let at = 11 + i * 9;
            out[at] = u8::from(v.is_some());
            out[at + 1..at + 9].copy_from_slice(&v.unwrap_or(0).to_be_bytes());
        }
        out
    }
    #[must_use]
    pub fn chip(&self, select: usize) -> Option<Chip> {
        self.chips.as_slice().get(select).copied().flatten()
    }
}

/// Evidence for geometry resolution (spec §2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Evidence {
    /// The catalogue of known images, then the retail length defaults.
    Auto,
    /// A validated chip map (board information or measured IDs).
    Explicit([Option<Chip>; 2]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Diagnostic {
    /// More than 2 MiB with no usable evidence of a second chip. Chips are
    /// mapped read-only until a profile is selected.
    AmbiguousSecondChip,
    /// Bytes beyond the mapped chips. Destructive commands are suppressed.
    UnmappedBytes,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GeometryError {
    Length,
    /// Explicit chips that cannot hold the image or omit the first select.
    Inconsistent,
}

/// A resolved profile and anything the caller should report.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resolved {
    pub profile: Profile,
    pub diagnostic: Option<Diagnostic>,
}

/// An image whose dump length does not give the fitted chip (spec §2).
#[derive(Clone, Copy, Debug)]
#[cfg_attr(
    not(any(feature = "board-exceptions", feature = "identify")),
    allow(dead_code)
)]
struct Known {
    sha1: [u8; 20],
    len: usize,
    /// The one fitted chip. The dump omits the rest of it, which is erased.
    density: Density,
}

/// Every entry needs evidence of the fitted chip, listed in spec §2.
const CATALOGUE: &[Known] = &[
    // Pachi-Slot Aruze Oukoku Pocket: Hanabi (Japan) (v05).
    Known {
        sha1: [
            0x9d, 0x30, 0xe0, 0xc6, 0x78, 0x51, 0xbc, 0x99, 0xe4, 0xa7, 0x7e, 0x89, 0xe3, 0xfb,
            0xc1, 0x01, 0xb3, 0x58, 0xb4, 0x58,
        ],
        len: 0x8_0000,
        density: Density::Mbit8,
    },
];

/// The catalogued density of an image. Only an image with the length of an
/// entry is hashed.
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
fn known_density(catalogue: &[Known], bytes: &[u8]) -> Option<Density> {
    if catalogue.iter().all(|known| known.len != bytes.len()) {
        return None;
    }
    let sha1: [u8; 20] = Sha1::digest(bytes).into();
    catalogue
        .iter()
        .find(|known| known.len == bytes.len() && known.sha1 == sha1)
        .map(|known| known.density)
}

#[cfg(not(any(feature = "board-exceptions", feature = "identify")))]
const fn known_density(_catalogue: &[Known], _bytes: &[u8]) -> Option<Density> {
    None
}

/// Spec §2, in its stated order: explicit chip map, then the catalogue by
/// image hash, then retail length defaults.
///
/// # Errors
/// Rejects empty and oversized images and inconsistent explicit maps.
pub fn resolve(
    bytes: &[u8],
    evidence: Evidence,
    timing: Timing,
) -> Result<Resolved, GeometryError> {
    resolve_with(CATALOGUE, bytes, evidence, timing)
}

fn resolve_with(
    catalogue: &[Known],
    bytes: &[u8],
    evidence: Evidence,
    timing: Timing,
) -> Result<Resolved, GeometryError> {
    let len = bytes.len();
    if len == 0 || len > 0x40_0000 {
        return Err(GeometryError::Length);
    }
    let make = |chips, diagnostic| Resolved {
        profile: Profile { chips, timing },
        diagnostic,
    };
    match evidence {
        Evidence::Auto => {
            if let Some(density) =
                known_density(catalogue, bytes).or_else(|| Density::smallest(len))
            {
                return Ok(make([Some(Chip::toshiba(density)), None], None));
            }
            let second = &bytes[WINDOW as usize..];
            let plausible = second != &bytes[..second.len().min(WINDOW as usize)]
                && second.iter().any(|b| *b != second[0]);
            let mut chip = Chip::toshiba(Density::Mbit16);
            if len == 0x40_0000 && plausible {
                return Ok(make([Some(chip), Some(chip)], None));
            }
            chip.writable = false;
            Ok(make(
                [Some(chip), Some(chip)],
                Some(Diagnostic::AmbiguousSecondChip),
            ))
        }
        Evidence::Explicit(mut chips) => {
            let Some(first) = chips[0] else {
                return Err(GeometryError::Inconsistent);
            };
            let first_cap = first.density.bytes() as usize;
            let window = WINDOW as usize;
            // File bytes between the first chip's end and 2 MiB have no chip.
            if len > first_cap && (len <= window || (chips[1].is_some() && first_cap < window)) {
                return Err(GeometryError::Inconsistent);
            }
            let end = window + chips[1].map_or(0, |c| c.density.bytes() as usize);
            let unmapped = len > end;
            for chip in chips.iter_mut().flatten() {
                chip.writable &= chip.known_ids() && !unmapped;
            }
            Ok(make(chips, unmapped.then_some(Diagnostic::UnmappedBytes)))
        }
    }
}

/// The per-select array images of a resolved profile: the file bytes placed
/// at their chip offsets, with confirmed omitted erased bytes as `$FF`.
#[must_use]
pub fn normalize(profile: &Profile, bytes: &[u8]) -> [Option<Box<[u8]>>; 2] {
    let image = |select: usize| {
        let chip = profile.chip(select)?;
        let cap = chip.density.bytes() as usize;
        let start = select * WINDOW as usize;
        let mut out = vec![0xff; cap];
        if let Some(part) = bytes.get(start..) {
            let n = part.len().min(cap);
            out[..n].copy_from_slice(&part[..n]);
        }
        Some(out.into_boxed_slice())
    };
    [image(0), image(1)]
}

/// Changes a write or completion asks the owner of the array to make.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    /// Store this byte (already the result of the cell AND data).
    Program { offset: u32, value: u8 },
    /// Set every block whose bit is set to `$FF`.
    Erase { blocks: u64 },
}

impl Effect {
    /// Apply to a chip's array block.
    pub fn apply(self, chip: Chip, array: &mut MemBlock) {
        match self {
            Self::Program { offset, value } => {
                let _ = array.set(offset as usize, value);
            }
            Self::Erase { blocks } => {
                for n in 0..chip.density.blocks() {
                    if blocks >> n & 1 != 0
                        && let Some((start, len)) = chip.density.block(n)
                    {
                        let _ = array.fill(start as usize, len as usize, 0xff);
                    }
                }
            }
        }
    }
}

const IDLE: u8 = 0;
const UNLOCKED_1: u8 = 1;
const UNLOCKED_2: u8 = 2;
const PROGRAM: u8 = 3;
const SETUP: u8 = 4;
const SETUP_1: u8 = 5;
const CONFIRM: u8 = 6;
const AUTOSELECT: u8 = 1;
const ACK: u8 = 2;
const OP_PROGRAM: u8 = 1;
const OP_ERASE: u8 = 2;

/// One chip's command state.
#[derive(Clone, Copy, Pod)]
pub struct ChipState {
    #[id(1)]
    phase: u8,
    #[id(2)]
    flags: u8,
    /// One lock bit per block. Cleared when the cartridge reloads (spec §7).
    #[id(3)]
    locks: u64,
    #[id(4)]
    op: u8,
    /// Program byte offset or erase block number of the timed operation.
    #[id(5)]
    target: u32,
    #[id(6)]
    data: u8,
    #[id(7)]
    deadline: u64,
    /// DQ6 phase of the next status read.
    #[id(8)]
    poll: u8,
}

impl ChipState {
    /// Power-on array mode with no operation running.
    const POWER_ON: Self = Self {
        phase: IDLE,
        flags: 0,
        // The cartridge reload clears every block lock (spec §7).
        locks: 0,
        op: 0,
        target: 0,
        data: 0,
        deadline: 0,
        poll: 0,
    };

    fn reset(&mut self) {
        self.phase = IDLE;
        self.flags = 0;
    }

    fn write(
        &mut self,
        chip: Chip,
        timing: Timing,
        array: &[u8],
        offset: u32,
        value: u8,
        at: u64,
    ) -> Option<Effect> {
        if self.op != 0 {
            // The busy chip owns itself.
            return None;
        }
        let alias = offset & ALIAS;
        match self.phase {
            IDLE => {
                if value == 0xaa && alias == UNLOCK_1 {
                    self.phase = UNLOCKED_1;
                }
            }
            UNLOCKED_1 => {
                self.phase = if value == 0x55 && alias == UNLOCK_2 {
                    UNLOCKED_2
                } else {
                    self.reset();
                    IDLE
                };
            }
            UNLOCKED_2 => {
                // Autoselect keeps this phase: a bare command is a third cycle.
                self.flags = 0;
                self.phase = match (alias == UNLOCK_1).then_some(value) {
                    Some(0x90) => {
                        self.flags = AUTOSELECT;
                        UNLOCKED_2
                    }
                    Some(0xa0) => PROGRAM,
                    Some(0x80 | 0x9a) => SETUP,
                    _ => IDLE,
                };
            }
            PROGRAM => {
                self.reset();
                return self.program(chip, timing, array, offset, value, at);
            }
            SETUP => {
                self.phase = if value == 0xaa && alias == UNLOCK_1 {
                    SETUP_1
                } else {
                    IDLE
                };
            }
            SETUP_1 => {
                self.phase = if value == 0x55 && alias == UNLOCK_2 {
                    CONFIRM
                } else {
                    IDLE
                };
            }
            _ => return self.confirm(chip, timing, offset, value, alias, at),
        }
        None
    }

    fn program(
        &mut self,
        chip: Chip,
        timing: Timing,
        array: &[u8],
        offset: u32,
        value: u8,
        at: u64,
    ) -> Option<Effect> {
        let block = chip.density.block_of(offset)?;
        if !chip.writable || self.locks >> block & 1 != 0 {
            return None;
        }
        let old = *array.get(offset as usize)?;
        let Some(duration) = timing.program_for(chip) else {
            return Some(Effect::Program {
                offset,
                value: old & value,
            });
        };
        self.op = OP_PROGRAM;
        self.target = offset;
        self.data = value;
        self.poll = 0;
        self.deadline = at.saturating_add(duration).min(STALLED - 1);
        None
    }

    fn confirm(
        &mut self,
        chip: Chip,
        timing: Timing,
        offset: u32,
        value: u8,
        alias: u32,
        at: u64,
    ) -> Option<Effect> {
        let block = chip.density.block_of(offset);
        match value {
            0x30 | 0x10 if value == 0x30 || alias == UNLOCK_1 => {
                let mask = if value == 0x10 {
                    all(chip) & !self.locks
                } else {
                    block.map_or(0, |b| 1 << b) & !self.locks
                };
                if !chip.writable || mask == 0 {
                    self.flags = ACK;
                    return None;
                }
                if value == 0x30
                    && let Some(b) = block
                    && let Some((_, len)) = chip.density.block(b)
                    && let Some(duration) = timing.erase_for(chip, len)
                {
                    *self = Self {
                        phase: IDLE,
                        flags: 0,
                        op: OP_ERASE,
                        target: u32::from(b),
                        data: 0,
                        poll: 0,
                        deadline: at.saturating_add(duration).min(STALLED - 1),
                        ..*self
                    };
                    return None;
                }
                self.flags = ACK;
                Some(Effect::Erase { blocks: mask })
            }
            0x9a => {
                self.reset();
                if chip.writable
                    && let Some(b) = block
                {
                    self.locks |= 1 << b;
                }
                None
            }
            _ => {
                self.reset();
                None
            }
        }
    }

    /// The byte a read returns, without side effects.
    fn read(self, chip: Chip, array: &[u8], offset: u32) -> u8 {
        if self.op != 0 {
            let expected = if self.op == OP_PROGRAM {
                self.data
            } else {
                0xff
            };
            return !expected & 0x80 | (self.poll & 1) << 6;
        }
        if self.flags & ACK != 0 {
            return 0xff;
        }
        if self.flags & AUTOSELECT != 0 {
            let supported = chip.known_ids();
            return match offset % 0x4000 {
                0 => chip.manufacturer,
                1 => chip.device,
                2 if supported => 0x02,
                3 if supported => 0x80,
                _ => 0xff,
            };
        }
        array
            .get(offset as usize % array.len().max(1))
            .copied()
            .unwrap_or(0xff)
    }

    fn commit_read(&mut self) {
        if self.op != 0 {
            self.poll ^= 1;
        } else if self.flags & ACK != 0 {
            self.reset();
        }
    }

    fn settle(&mut self, array: &[u8], at: u64) -> Option<Effect> {
        if self.op == 0 || self.deadline > at {
            return None;
        }
        let effect = if self.op == OP_PROGRAM {
            Effect::Program {
                offset: self.target,
                value: array.get(self.target as usize).copied().unwrap_or(0xff) & self.data,
            }
        } else {
            Effect::Erase {
                blocks: 1 << self.target,
            }
        };
        *self = Self {
            locks: self.locks,
            ..Self::POWER_ON
        };
        Some(effect)
    }
}

fn all(chip: Chip) -> u64 {
    (1_u64 << chip.density.blocks()) - 1
}

/// Where a chip stands in its command sequence, for observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandPhase {
    /// Array mode: reads return the array (or autoselect, see [`ChipView::autoselect`]).
    Array,
    /// The first unlock cycle was seen.
    Unlocked1,
    /// Both unlock cycles were seen. A command byte is next.
    Unlocked2,
    /// The next write programs one byte.
    Program,
    /// An erase or protect setup command was seen.
    EraseSetup,
    /// The first unlock cycle of the erase sequence was seen.
    EraseUnlocked1,
    /// Both erase unlock cycles were seen. The erase or protect confirmation is next.
    EraseConfirm,
}

/// The timed operation a chip is busy with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Busy {
    Idle,
    /// Programming the byte at the chip-relative offset with the data the host wrote.
    Program {
        offset: u32,
        data: u8,
    },
    /// Erasing one block.
    Erase {
        block: u8,
    },
}

/// A read-only copy of one chip's command state ([`Flash::chip_view`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChipView {
    pub phase: CommandPhase,
    /// Reads at the autoselect addresses return the chip IDs.
    pub autoselect: bool,
    /// An erase finished and the next read returns `$FF`.
    pub acknowledge: bool,
    pub busy: Busy,
    /// The tick the timed operation completes at. `None` when idle.
    pub deadline: Option<u64>,
    /// Protected blocks, one bit per block.
    pub locks: u64,
}

/// Both selects of a cartridge. A missing chip keeps its power-on state.
#[derive(Clone, Copy, Pod)]
pub struct Flash {
    #[id(1)]
    chips: [ChipState; 2],
}

impl Default for Flash {
    fn default() -> Self {
        Self {
            chips: [ChipState::POWER_ON; 2],
        }
    }
}

impl Flash {
    /// A byte strobe on `select` at chip-relative `offset`, in bus order.
    /// A missing chip ignores it (spec §4).
    pub fn write(
        &mut self,
        profile: &Profile,
        select: usize,
        array: &[u8],
        offset: u32,
        value: u8,
        at: u64,
    ) -> Option<Effect> {
        let chip = profile.chip(select)?;
        self.chips[select].write(chip, profile.timing, array, offset, value, at)
    }

    /// The byte a read returns. A missing chip returns `$00` (spec §0 baseline).
    #[must_use]
    pub fn read(&self, profile: &Profile, select: usize, array: &[u8], offset: u32) -> u8 {
        profile
            .chip(select)
            .map_or(0, |chip| self.chips[select].read(chip, array, offset))
    }

    /// The side effects of a read strobe: status polling and the erase
    /// acknowledge.
    pub fn commit_read(&mut self, profile: &Profile, select: usize) {
        if profile.chip(select).is_some() {
            self.chips[select].commit_read();
        }
    }

    /// Complete a timed operation whose deadline is `at` or earlier.
    pub fn settle(
        &mut self,
        profile: &Profile,
        select: usize,
        array: &[u8],
        at: u64,
    ) -> Option<Effect> {
        profile.chip(select)?;
        self.chips[select].settle(array, at)
    }

    /// The earliest finite deadline of a pending operation.
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        self.chips
            .iter()
            .filter(|c| c.op != 0)
            .map(|c| c.deadline)
            .min()
    }

    /// A read-only copy of the command state of `select`, or `None` for a missing chip.
    #[must_use]
    pub fn chip_view(&self, profile: &Profile, select: usize) -> Option<ChipView> {
        profile.chip(select)?;
        let c = self.chips.as_slice().get(select)?;
        let phase = match c.phase {
            UNLOCKED_1 => CommandPhase::Unlocked1,
            UNLOCKED_2 => CommandPhase::Unlocked2,
            PROGRAM => CommandPhase::Program,
            SETUP => CommandPhase::EraseSetup,
            SETUP_1 => CommandPhase::EraseUnlocked1,
            CONFIRM => CommandPhase::EraseConfirm,
            _ => CommandPhase::Array,
        };
        let busy = match c.op {
            OP_PROGRAM => Busy::Program {
                offset: c.target,
                data: c.data,
            },
            OP_ERASE => Busy::Erase {
                block: u8::try_from(c.target).unwrap_or(u8::MAX),
            },
            _ => Busy::Idle,
        };
        Some(ChipView {
            phase,
            autoselect: c.flags & AUTOSELECT != 0,
            acknowledge: c.flags & ACK != 0,
            busy,
            deadline: (c.op != 0).then_some(c.deadline),
            locks: c.locks,
        })
    }

    /// Whether any chip is busy.
    #[must_use]
    pub fn busy(&self, select: usize) -> bool {
        self.chips.as_slice().get(select).is_some_and(|c| c.op != 0)
    }

    /// Block lock bits of a select (cleared on cartridge reload).
    #[must_use]
    pub fn locks(&self, select: usize) -> u64 {
        self.chips.as_slice().get(select).map_or(0, |c| c.locks)
    }

    /// Program `data` at chip-relative `offset` for the optional HLE BIOS
    /// (`VECT_FLASHWRITE`, spec §6). Respects `writable` and block locks,
    /// clears bits only (`old & new`), and leaves the chip in array mode.
    pub fn hle_program(
        &mut self,
        profile: &Profile,
        select: usize,
        array: &mut MemBlock,
        offset: u32,
        data: &[u8],
    ) -> bool {
        let Some(chip) = profile.chip(select) else {
            return false;
        };
        if !chip.writable || self.chips[select].op != 0 {
            return false;
        }
        let Ok(len) = u32::try_from(data.len()) else {
            return false;
        };
        let Some(end) = offset.checked_add(len) else {
            return false;
        };
        if end > chip.density.bytes() {
            return false;
        }
        let locks = self.chips[select].locks;
        for i in 0..len {
            let Some(block) = chip.density.block_of(offset + i) else {
                return false;
            };
            if locks >> block & 1 != 0 {
                return false;
            }
        }
        self.chips[select].reset();
        for (i, &byte) in data.iter().enumerate() {
            let at = offset as usize + i;
            let old = array.bytes()[at];
            let _ = array.set(at, old & byte);
        }
        true
    }

    /// Erase one unprotected block for the optional HLE BIOS (`VECT_FLASHERS`).
    pub fn hle_erase_block(
        &mut self,
        profile: &Profile,
        select: usize,
        array: &mut MemBlock,
        block: u8,
    ) -> bool {
        let Some(chip) = profile.chip(select) else {
            return false;
        };
        if !chip.writable || self.chips[select].op != 0 {
            return false;
        }
        let Some((start, len)) = chip.density.block(block) else {
            return false;
        };
        if self.chips[select].locks >> block & 1 != 0 {
            return false;
        }
        self.chips[select].reset();
        let _ = array.fill(start as usize, len as usize, 0xff);
        true
    }

    /// Erase every unprotected block on `select` for the optional HLE BIOS
    /// (`VECT_FLASHALLERS`).
    pub fn hle_erase_all(
        &mut self,
        profile: &Profile,
        select: usize,
        array: &mut MemBlock,
    ) -> bool {
        let Some(chip) = profile.chip(select) else {
            return false;
        };
        if !chip.writable || self.chips[select].op != 0 {
            return false;
        }
        self.chips[select].reset();
        let mask = all(chip) & !self.chips[select].locks;
        Effect::Erase { blocks: mask }.apply(chip, array);
        true
    }

    /// Lock `count` consecutive blocks starting at `first_block` on `select`
    /// for the optional HLE BIOS (`VECT_FLASHPROTECT`).
    pub fn hle_protect(
        &mut self,
        profile: &Profile,
        select: usize,
        first_block: u8,
        count: u8,
    ) -> bool {
        let Some(chip) = profile.chip(select) else {
            return false;
        };
        if !chip.writable || self.chips[select].op != 0 || count == 0 {
            return false;
        }
        let Some(end) = first_block.checked_add(count) else {
            return false;
        };
        if end > chip.density.blocks() {
            return false;
        }
        self.chips[select].reset();
        for block in first_block..end {
            self.chips[select].locks |= 1 << block;
        }
        true
    }

    /// Check the scalars against the profile that will execute them.
    ///
    /// # Errors
    /// Rejects combinations the profile cannot produce.
    pub fn check(&self, profile: &Profile, cut: Option<u64>) -> Result<(), StateError> {
        for (select, s) in self.chips.iter().enumerate() {
            let Some(chip) = profile.chip(select) else {
                if s.phase | s.flags | s.op | s.data | s.poll != 0
                    || s.locks != 0
                    || s.target != 0
                    || s.deadline != 0
                {
                    return Err(StateError::InvalidScalar);
                }
                continue;
            };
            let idle_op = s.op == 0 && (s.target, s.data, s.deadline, s.poll) == (0, 0, 0, 0);
            let timed = match s.op {
                0 => false,
                OP_PROGRAM => {
                    s.target < chip.density.bytes()
                        && (s.deadline == STALLED || cut.is_none_or(|t| s.deadline >= t))
                        && s.deadline != 0
                }
                OP_ERASE => {
                    chip.density
                        .block(u8::try_from(s.target).map_err(|_| StateError::InvalidScalar)?)
                        .is_some_and(|(_, len)| profile.timing.erase_for(chip, len).is_some())
                        && cut.is_none_or(|t| s.deadline >= t)
                        && s.deadline != 0
                        && s.deadline != STALLED
                        && s.data == 0
                }
                _ => return Err(StateError::InvalidScalar),
            };
            // A pending operation never outlives the gates that admitted it.
            let admitted = s.op == 0
                || chip.writable && {
                    let block = match s.op {
                        OP_PROGRAM => chip.density.block_of(s.target),
                        _ => u8::try_from(s.target).ok(),
                    };
                    block.is_some_and(|b| s.locks >> b & 1 == 0)
                };
            let flags_ok = match s.flags {
                0 => true,
                AUTOSELECT => s.phase == UNLOCKED_2,
                ACK => s.phase == CONFIRM,
                _ => false,
            };
            let phase_ok = if s.op != 0 {
                s.phase == IDLE && s.flags == 0
            } else {
                s.phase <= CONFIRM
            };
            if !(idle_op || timed)
                || !admitted
                || !flags_ok
                || !phase_ok
                || s.poll > 1
                || s.locks >> chip.density.blocks() != 0
                || s.op == OP_PROGRAM && profile.timing.program_for(chip).is_none()
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
}

impl Stateful for Flash {
    type Scalars = Self;
    type Config = ();
    const CHUNK: [u8; 4] = *b"NFLA";
    const VERSION: u16 = 1;
    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut Self) {
        *out = *self;
    }
    fn load_scalars(&mut self, src: &Self) {
        *self = *src;
        for chip in &mut self.chips {
            if chip.op == OP_PROGRAM && chip.deadline == STALLED {
                // The cell already holds the result.
                *chip = ChipState {
                    locks: chip.locks,
                    ..ChipState::POWER_ON
                };
            }
        }
    }
    fn validate(_: &Self, (): &()) -> Result<(), StateError> {
        Ok(())
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use top_state::{MemClass, MemId};

    struct Rig {
        profile: Profile,
        flash: Flash,
        array: [Option<MemBlock>; 2],
    }

    impl Rig {
        fn new(chips: [Option<Chip>; 2], timing: Timing) -> Self {
            let profile = Profile { chips, timing };
            let array = [0, 1].map(|i| {
                let chip = profile.chip(i)?;
                let mut block = MemBlock::new(
                    MemId {
                        path: *b"TEST",
                        key: 1 + u8::try_from(i).unwrap(),
                    },
                    MemClass::Volatile,
                    chip.density.bytes() as usize,
                );
                assert!(block.fill(0, block.len(), 0xff));
                Some(block)
            });
            Self {
                profile,
                flash: Flash::default(),
                array,
            }
        }
        fn one(density: Density) -> Self {
            Self::new([Some(Chip::toshiba(density)), None], Timing::IMMEDIATE)
        }
        fn put(&mut self, select: usize, offset: u32, value: u8, at: u64) {
            let bytes = self.array[select].as_ref().map_or(&[][..], MemBlock::bytes);
            let effect = self
                .flash
                .write(&self.profile, select, bytes, offset, value, at);
            if let (Some(effect), Some(chip), Some(block)) = (
                effect,
                self.profile.chip(select),
                self.array[select].as_mut(),
            ) {
                effect.apply(chip, block);
            }
            self.flash.check(&self.profile, None).unwrap();
        }
        fn unlock(&mut self, select: usize, at: u64) {
            self.put(select, 0x5555, 0xaa, at);
            self.put(select, 0x2aaa, 0x55, at);
        }
        fn command(&mut self, select: usize, byte: u8, at: u64) {
            self.unlock(select, at);
            self.put(select, 0x5555, byte, at);
        }
        fn program(&mut self, offset: u32, value: u8, at: u64) {
            self.command(0, 0xa0, at);
            self.put(0, offset, value, at);
        }
        fn erase_block(&mut self, offset: u32, at: u64) {
            self.command(0, 0x80, at);
            self.unlock(0, at);
            self.put(0, offset, 0x30, at);
        }
        fn protect(&mut self, offset: u32, at: u64) {
            self.command(0, 0x9a, at);
            self.unlock(0, at);
            self.put(0, offset, 0x9a, at);
        }
        /// A read with its side effects, as the bus performs it.
        fn read(&mut self, select: usize, offset: u32) -> u8 {
            let bytes = self.array[select].as_ref().map_or(&[][..], MemBlock::bytes);
            let value = self.flash.read(&self.profile, select, bytes, offset);
            self.flash.commit_read(&self.profile, select);
            value
        }
        fn peek(&self, select: usize, offset: u32) -> u8 {
            let bytes = self.array[select].as_ref().map_or(&[][..], MemBlock::bytes);
            self.flash.read(&self.profile, select, bytes, offset)
        }
        fn settle(&mut self, at: u64) {
            for select in 0..2 {
                let bytes = self.array[select].as_ref().map_or(&[][..], MemBlock::bytes);
                if let (Some(effect), Some(chip), Some(block)) = (
                    self.flash.settle(&self.profile, select, bytes, at),
                    self.profile.chip(select),
                    self.array[select].as_mut(),
                ) {
                    effect.apply(chip, block);
                }
            }
        }
    }

    #[test]
    fn block_maps_cover_each_chip_exactly() {
        for (density, blocks, top) in [
            (Density::Mbit4, 11, 0x7_0000),
            (Density::Mbit8, 19, 0xf_0000),
            (Density::Mbit16, 35, 0x1f_0000),
        ] {
            assert_eq!(density.blocks(), blocks);
            let mut end = 0;
            for n in 0..blocks {
                let (start, len) = density.block(n).unwrap();
                assert_eq!(start, end);
                assert_eq!(density.block_of(start), Some(n));
                assert_eq!(density.block_of(start + len - 1), Some(n));
                end = start + len;
            }
            assert_eq!(end, density.bytes());
            assert_eq!(density.block(blocks), None);
            assert_eq!(density.block_of(density.bytes()), None);
            let lens: Vec<_> = (blocks - 4..blocks)
                .map(|n| density.block(n).unwrap())
                .collect();
            assert_eq!(
                lens,
                [
                    (top, 0x8000),
                    (top + 0x8000, 0x2000),
                    (top + 0xa000, 0x2000),
                    (top + 0xc000, 0x4000)
                ]
            );
        }
    }

    #[test]
    fn retail_lengths_resolve_to_one_toshiba_chip() {
        for (len, density, device) in [
            (0x8_0000, Density::Mbit4, 0xab),
            (0x10_0000, Density::Mbit8, 0x2c),
            (0x20_0000, Density::Mbit16, 0x2f),
            // A non-canonical image rounds up, with an erased tail.
            (0x8_0001, Density::Mbit8, 0x2c),
            (0x8000, Density::Mbit4, 0xab),
            (0x9_6000, Density::Mbit8, 0x2c),
        ] {
            let image = alloc::vec![0x11; len];
            let r = resolve(&image, Evidence::Auto, Timing::IMMEDIATE).unwrap();
            let chip = r.profile.chips[0].unwrap();
            assert_eq!(r.profile.chips[1], None);
            assert_eq!(
                (chip.density, chip.manufacturer, chip.device),
                (density, 0x98, device)
            );
            assert!(chip.writable && r.diagnostic.is_none());
            let [first, none] = normalize(&r.profile, &image);
            let first = first.unwrap();
            assert!(none.is_none() && first.len() == density.bytes() as usize);
            assert!(first[..len].iter().all(|b| *b == 0x11));
            assert!(first[len..].iter().all(|b| *b == 0xff));
        }
        assert_eq!(
            resolve(&[], Evidence::Auto, Timing::IMMEDIATE),
            Err(GeometryError::Length)
        );
        assert_eq!(
            resolve(
                &alloc::vec![0; 0x40_0001],
                Evidence::Auto,
                Timing::IMMEDIATE
            ),
            Err(GeometryError::Length)
        );
    }

    /// A table with one entry: a 512 KiB dump of an 8 Mbit chip.
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    fn table(image: &[u8]) -> [Known; 1] {
        [Known {
            sha1: Sha1::digest(image).into(),
            len: image.len(),
            density: Density::Mbit8,
        }]
    }

    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    #[test]
    fn a_catalogued_image_wins_over_its_length_and_other_images_do_not_change() {
        let image = alloc::vec![0x11; 0x8_0000];
        let table = table(&image);
        let auto = |bytes: &[u8]| {
            resolve_with(&table, bytes, Evidence::Auto, Timing::IMMEDIATE)
                .unwrap()
                .profile
        };
        let profile = auto(&image);
        assert_eq!(profile.chips, [Some(Chip::toshiba(Density::Mbit8)), None]);
        // The part the dump omits is erased flash, not a repeat of the image.
        let [array, none] = normalize(&profile, &image);
        let array = array.unwrap();
        assert!(none.is_none() && array.len() == 0x10_0000);
        assert!(array[..0x8_0000].iter().all(|b| *b == 0x11));
        assert!(array[0x8_0000..].iter().all(|b| *b == 0xff));

        // One other byte, or the same bytes with a longer tail, is another image.
        let mut other = image.clone();
        other[0x7_ffff] = 0x10;
        assert_eq!(auto(&other).chips[0], Some(Chip::toshiba(Density::Mbit4)));
        let long = alloc::vec![0x11; 0x10_0001];
        assert_eq!(auto(&long).chips[0], Some(Chip::toshiba(Density::Mbit16)));

        // The shipped table does not hold the synthetic image.
        let shipped = resolve(&image, Evidence::Auto, Timing::IMMEDIATE).unwrap();
        assert_eq!(
            shipped.profile.chips[0],
            Some(Chip::toshiba(Density::Mbit4))
        );
        assert_ne!(shipped.profile.identity(), profile.identity());
    }

    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    #[test]
    fn an_explicit_map_wins_over_the_catalogue() {
        let image = alloc::vec![0x11; 0x8_0000];
        for density in [Density::Mbit4, Density::Mbit16] {
            let map = [Some(Chip::toshiba(density)), None];
            let r = resolve_with(
                &table(&image),
                &image,
                Evidence::Explicit(map),
                Timing::IMMEDIATE,
            )
            .unwrap();
            assert_eq!(r.profile.chips, map);
        }
    }

    #[test]
    fn every_catalogue_entry_names_a_dump_shorter_than_its_chip() {
        for (n, known) in CATALOGUE.iter().enumerate() {
            assert!(known.len < known.density.bytes() as usize);
            assert_ne!(Density::smallest(known.len), Some(known.density));
            assert!(CATALOGUE[..n].iter().all(|other| other.sha1 != known.sha1));
        }
    }

    #[test]
    fn four_mebibytes_need_a_plausible_second_half() {
        let mut image: Vec<u8> = (0..0x40_0000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13).to_le_bytes()[0])
            .collect();
        // The generator repeats with the half size, so make the halves differ.
        image[0x20_0000 + 77] ^= 0x55;
        let r = resolve(&image, Evidence::Auto, Timing::IMMEDIATE).unwrap();
        assert!(r.profile.chips.iter().flatten().all(|c| c.writable));
        assert_eq!(r.diagnostic, None);
        let [_, second] = normalize(&r.profile, &image);
        assert_eq!(second.unwrap()[..], image[0x20_0000..]);
        // A repeated half, constant fill and an odd length map read-only.
        let mirrored = [image[..0x20_0000].to_vec(), image[..0x20_0000].to_vec()].concat();
        image[0x20_0000..].fill(0xff);
        for bytes in [mirrored, image.clone(), image[..0x30_0000].to_vec()] {
            let r = resolve(&bytes, Evidence::Auto, Timing::IMMEDIATE).unwrap();
            assert_eq!(r.diagnostic, Some(Diagnostic::AmbiguousSecondChip));
            assert!(r.profile.chips.iter().flatten().all(|c| !c.writable));
        }
    }

    #[test]
    fn explicit_evidence_never_drops_bytes_between_chips() {
        let image = alloc::vec![0x44; 0x40_0000];
        let small = Chip::toshiba(Density::Mbit4);
        let full = Chip::toshiba(Density::Mbit16);
        assert_eq!(
            resolve(
                &image,
                Evidence::Explicit([Some(small), Some(full)]),
                Timing::IMMEDIATE
            ),
            Err(GeometryError::Inconsistent)
        );
    }

    #[test]
    fn explicit_evidence_keeps_ids_and_suppresses_unknown_pairs() {
        let image = alloc::vec![0x22; 0x10_0000];
        let samsung = Chip {
            manufacturer: 0xec,
            device: 0x2c,
            ..Chip::toshiba(Density::Mbit8)
        };
        let r = resolve(
            &image,
            Evidence::Explicit([Some(samsung), None]),
            Timing::IMMEDIATE,
        )
        .unwrap();
        assert_eq!(r.profile.chips[0], Some(samsung));
        // A pair that is not a known SNK profile is retained but read-only.
        let sharp = Chip {
            manufacturer: 0xb0,
            device: 0x2c,
            ..samsung
        };
        let r = resolve(
            &image,
            Evidence::Explicit([Some(sharp), None]),
            Timing::IMMEDIATE,
        )
        .unwrap();
        assert_eq!(
            r.profile.chips[0].map(|c| (c.manufacturer, c.writable)),
            Some((0xb0, false))
        );
        // A chip that cannot hold the file, and a missing first select.
        let small = Chip::toshiba(Density::Mbit4);
        assert_eq!(
            resolve(
                &image,
                Evidence::Explicit([Some(small), None]),
                Timing::IMMEDIATE
            ),
            Err(GeometryError::Inconsistent)
        );
        assert_eq!(
            resolve(
                &image,
                Evidence::Explicit([None, Some(small)]),
                Timing::IMMEDIATE
            ),
            Err(GeometryError::Inconsistent)
        );
        // Bytes above 2 MiB with no second chip suppress destructive commands.
        let big = alloc::vec![0x33; 0x30_0000];
        let full = Chip::toshiba(Density::Mbit16);
        let r = resolve(
            &big,
            Evidence::Explicit([Some(full), None]),
            Timing::IMMEDIATE,
        )
        .unwrap();
        assert_eq!(r.diagnostic, Some(Diagnostic::UnmappedBytes));
        assert!(!r.profile.chips[0].unwrap().writable);
    }

    #[test]
    fn program_clears_bits_only_and_erase_restores_them() {
        let mut rig = Rig::one(Density::Mbit8);
        rig.program(0x1234, 0xf0, 1);
        assert_eq!(rig.peek(0, 0x1234), 0xf0);
        rig.program(0x1234, 0x3c, 2);
        assert_eq!(rig.peek(0, 0x1234), 0x30);
        // The armed cycle consumes even $F0 and an unlock address as data.
        rig.program(0x40, 0xf0, 3);
        assert_eq!(rig.peek(0, 0x40), 0xf0);
        rig.program(0x5555, 0xaa, 4);
        assert_eq!(rig.peek(0, 0x5555), 0xaa);
        assert_eq!(rig.flash.read(&rig.profile, 0, &[0xff], 0x5555), 0xff);
        // Unprogrammed neighbours are untouched.
        assert_eq!(rig.peek(0, 0x1235), 0xff);
        rig.erase_block(0x1000, 5);
        assert_eq!(rig.peek(0, 0x1234), 0xff);
        assert_eq!(rig.peek(0, 0x5555), 0xff);
    }

    #[test]
    fn block_erase_acknowledges_once_and_other_blocks_survive() {
        let mut rig = Rig::one(Density::Mbit8);
        rig.program(0x1_0000, 0x00, 1);
        rig.program(0x20, 0x00, 1);
        rig.erase_block(0x0100, 2);
        // One $FF acknowledge on any offset, then array reads again.
        assert_eq!(rig.read(0, 0x1_0000), 0xff);
        assert_eq!(rig.peek(0, 0x1_0000), 0x00);
        assert_eq!(rig.peek(0, 0x20), 0xff);
        rig.program(0x20, 0x5a, 3);
        assert_eq!(rig.read(0, 0x20), 0x5a);
        // Before the acknowledge the decoder still takes another confirm.
        rig.erase_block(0, 4);
        rig.put(0, 0x1_0000, 0x30, 4);
        assert_eq!(rig.read(0, 0x20), 0xff);
        assert_eq!(rig.peek(0, 0x1_0000), 0xff);
        // A reset before the acknowledge discards it.
        rig.program(0x1_0030, 0x77, 5);
        rig.erase_block(0, 6);
        rig.put(0, 0, 0xf0, 6);
        assert_eq!(rig.read(0, 0x1_0030), 0x77);
        assert_eq!(rig.peek(0, 0x20), 0xff);
    }

    #[test]
    fn chip_erase_skips_protected_blocks() {
        let mut rig = Rig::one(Density::Mbit4);
        rig.program(0x0, 0x01, 1);
        rig.program(0x2_0000, 0x02, 1);
        rig.program(0x7_a000, 0x03, 1); // boot block 9
        rig.protect(0x2_0000, 2);
        rig.protect(0x7_a000, 2);
        assert_eq!(rig.flash.locks(0), 1 << 2 | 1 << 9);
        rig.command(0, 0x80, 3);
        rig.unlock(0, 3);
        rig.put(0, 0x5555, 0x10, 3);
        assert_eq!(rig.read(0, 0), 0xff); // acknowledge
        assert_eq!(rig.peek(0, 0), 0xff);
        assert_eq!(rig.peek(0, 0x2_0000), 0x02);
        assert_eq!(rig.peek(0, 0x7_a000), 0x03);
        // Programming and block erase leave a protected block alone.
        rig.program(0x2_0001, 0x00, 4);
        assert_eq!(rig.peek(0, 0x2_0001), 0xff);
        rig.erase_block(0x2_0000, 5);
        assert_eq!(rig.read(0, 0), 0xff); // a rejected erase still acknowledges once
        assert_eq!(rig.peek(0, 0x2_0000), 0x02);
        // Reset and a malformed sequence keep protection.
        rig.put(0, 0, 0xf0, 6);
        rig.put(0, 0x5555, 0xaa, 6);
        rig.put(0, 0, 0x00, 6);
        assert_eq!(rig.flash.locks(0), 1 << 2 | 1 << 9);
    }

    #[test]
    fn protect_at_the_5555_alias_locks_block_zero() {
        let mut rig = Rig::one(Density::Mbit8);
        rig.command(0, 0x9a, 1);
        rig.unlock(0, 1);
        rig.put(0, 0x5555, 0x9a, 1);
        assert_eq!(rig.flash.locks(0), 1);
        rig.program(0x10, 0, 2);
        assert_eq!(rig.peek(0, 0x10), 0xff);
    }

    #[test]
    fn autoselect_reports_ids_and_a_bare_command_is_a_third_cycle() {
        let mut rig = Rig::one(Density::Mbit16);
        rig.command(0, 0x90, 1);
        assert_eq!(
            [0, 1, 2, 3, 4, 0x4000, 0x4001].map(|o| rig.peek(0, o)),
            [0x98, 0x2f, 0x02, 0x80, 0xff, 0x98, 0x2f]
        );
        // A bare A0 at $5555 starts a program without another unlock.
        rig.put(0, 0x5555, 0xa0, 2);
        rig.put(0, 0x200, 0x12, 2);
        assert_eq!(rig.peek(0, 0x200), 0x12);
        // A full unlock sent from autoselect is dropped.
        rig.command(0, 0x90, 3);
        rig.put(0, 0x5555, 0xaa, 3);
        assert_eq!(rig.read(0, 0x200), 0x12);
        assert_eq!(rig.peek(0, 0), 0xff);
        // $F0 returns to the array and keeps the bytes.
        rig.command(0, 0x90, 4);
        rig.put(0, 0, 0xf0, 4);
        assert_eq!(rig.peek(0, 0x200), 0x12);
    }

    #[test]
    fn partial_sequences_show_the_array_and_malformed_ones_clear() {
        let mut rig = Rig::one(Density::Mbit4);
        rig.program(0x100, 0x44, 1);
        rig.put(0, 0x5555, 0xaa, 2);
        assert_eq!(rig.read(0, 0x100), 0x44);
        rig.put(0, 0x2aaa, 0x55, 2);
        assert_eq!(rig.read(0, 0x100), 0x44);
        // The sequence survived the reads.
        rig.put(0, 0x5555, 0x90, 2);
        assert_eq!(rig.peek(0, 1), 0xab);
        rig.put(0, 0x5555, 0xf0, 2);
        // Wrong addresses and values fall back to idle.
        for (a, v) in [(0x5554, 0xaa), (0x5555, 0xab)] {
            rig.put(0, a, v, 3);
            rig.put(0, 0x2aaa, 0x55, 3);
            rig.put(0, 0x5555, 0xa0, 3);
            rig.put(0, 0x100, 0, 3);
            assert_eq!(rig.peek(0, 0x100), 0x44);
        }
        // The low 15 bits decode: $D555 and $AAAA alias the unlock pair.
        rig.put(0, 0xd555, 0xaa, 4);
        rig.put(0, 0xaaaa, 0x55, 4);
        rig.put(0, 0x5555, 0x90, 4);
        assert_eq!(rig.peek(0, 0), 0x98);
    }

    #[test]
    fn missing_and_read_only_chips_ignore_commands() {
        let mut rig = Rig::new(
            [Some(Chip::toshiba(Density::Mbit16)), None],
            Timing::IMMEDIATE,
        );
        rig.command(1, 0x90, 1);
        rig.put(1, 0, 0, 1);
        assert_eq!(rig.read(1, 0), 0x00);
        assert_eq!(rig.flash.read(&rig.profile, 1, &[], 0x5555), 0);
        rig.flash.check(&rig.profile, None).unwrap();
        // CS0 is unaffected by CS1 traffic.
        assert_eq!(rig.peek(0, 0), 0xff);
        // An unknown pair is probed but never changed.
        let odd = Chip {
            manufacturer: 0xb0,
            device: 0x99,
            writable: false,
            ..Chip::toshiba(Density::Mbit8)
        };
        let mut ro = Rig::new([Some(odd), None], Timing::IMMEDIATE);
        ro.command(0, 0x90, 1);
        assert_eq!(
            [0, 1, 2, 3].map(|o| ro.peek(0, o)),
            [0xb0, 0x99, 0xff, 0xff]
        );
        ro.put(0, 0, 0xf0, 1);
        ro.program(0x10, 0, 2);
        ro.erase_block(0, 3);
        ro.protect(0, 4);
        assert_eq!(ro.flash.locks(0), 0);
        assert_eq!(ro.peek(0, 0x10), 0xff);
    }

    #[test]
    fn smaller_arrays_repeat_for_reads_only() {
        let mut rig = Rig::one(Density::Mbit4);
        rig.program(0x1234, 0x5a, 1);
        assert_eq!(rig.peek(0, 0x8_1234), 0x5a);
        assert_eq!(rig.peek(0, 0x10_1234), 0x5a);
        // A program target outside the block map is dropped.
        rig.program(0x9_0000, 0x00, 2);
        assert_eq!(rig.peek(0, 0x1_0000), 0xff);
        assert_eq!(rig.peek(0, 0x9_0000), 0xff);
        rig.erase_block(0x9_0000, 3);
        assert_eq!(rig.read(0, 0x1234), 0xff); // a rejected erase still acknowledges
        assert_eq!(rig.peek(0, 0x1234), 0x5a);
    }

    const SCRIPT: Timing = Timing {
        scope: None,
        program: Some(100),
        erase_8k: Some(1000),
        erase_64k: Some(5000),
    };

    #[test]
    fn timed_program_polls_status_until_its_deadline() {
        let mut rig = Rig::new([Some(Chip::toshiba(Density::Mbit16)), None], SCRIPT);
        rig.program(0x40, 0x7f, 1_000);
        assert!(rig.flash.busy(0));
        assert_eq!(rig.flash.deadline(), Some(1_100));
        assert_eq!(rig.peek(0, 0x40), 0x80);
        // DQ7 is the complement of the written bit, DQ6 alternates per read.
        let reads: Vec<u8> = (0..4).map(|_| rig.read(0, 0x40)).collect();
        assert_eq!(reads, [0x80, 0xc0, 0x80, 0xc0]);
        // Competing writes are ignored. Array bytes are unchanged until the end.
        rig.put(0, 0x5555, 0xaa, 1_050);
        rig.put(0, 0x40, 0xf0, 1_050);
        assert!(rig.flash.busy(0));
        rig.settle(1_099);
        assert!(rig.flash.busy(0));
        rig.settle(1_100);
        assert!(!rig.flash.busy(0));
        assert_eq!(rig.flash.deadline(), None);
        assert_eq!(rig.read(0, 0x40), 0x7f);
        // The cell AND is applied once, and the chip is in array mode.
        assert_eq!(rig.read(0, 0x41), 0xff);
    }

    #[test]
    fn timed_erase_uses_the_block_class_and_leaves_other_sizes_immediate() {
        let mut rig = Rig::new([Some(Chip::toshiba(Density::Mbit16)), None], SCRIPT);
        rig.program(0x1_0000, 0, 1);
        rig.settle(10_000);
        rig.erase_block(0x1_0000, 20_000); // 64 KiB
        assert_eq!(rig.flash.deadline(), Some(25_000));
        assert_eq!(rig.read(0, 0), 0x00); // erase status: DQ7 is zero
        assert_eq!(rig.read(0, 0), 0x40);
        rig.settle(25_000);
        assert_eq!(rig.read(0, 0x1_0000), 0xff);
        // An 8 KiB boot block takes its own time.
        rig.program(0x1f_8000 + 0x2000, 0x01, 30_000);
        rig.settle(30_100);
        rig.erase_block(0x1f_a000 - 0x2000, 40_000);
        assert_eq!(rig.flash.deadline(), Some(41_000));
        rig.settle(41_000);
        assert_eq!(rig.peek(0, 0x1f_a000 - 0x2000), 0xff);
        // A 32 KiB block and a chip erase are unqualified and immediate.
        rig.program(0x1f_0000, 0x01, 50_000);
        rig.settle(50_100);
        rig.erase_block(0x1f_0000, 60_000);
        assert!(!rig.flash.busy(0));
        assert_eq!(rig.peek(0, 0x1f_0000), 0xff);
        assert_eq!(rig.read(0, 0), 0xff); // acknowledge
    }

    #[test]
    fn timing_outside_its_scope_is_immediate() {
        let mut rig = Rig::new(
            [Some(Chip::toshiba(Density::Mbit4)), None],
            Timing::MEASURED_16M,
        );
        rig.program(0, 0x12, 1);
        assert!(!rig.flash.busy(0));
        assert_eq!(rig.peek(0, 0), 0x12);
        let mut rig = Rig::new(
            [Some(Chip::toshiba(Density::Mbit16)), None],
            Timing::MEASURED_16M,
        );
        rig.program(0, 0x12, 1_000);
        assert_eq!(rig.flash.deadline(), Some(1_406));
        rig.erase_block(0x1_0000, 2_000);
        assert!(rig.flash.busy(0)); // an erase issued during a program is ignored
        assert_eq!(rig.flash.deadline(), Some(1_406));
        rig.settle(1_406);
        rig.erase_block(0x1_0000, 2_000);
        assert_eq!(rig.flash.deadline(), Some(2_000 + 5_419_008));
        rig.settle(2_000 + 5_419_008);
        rig.erase_block(0x1f_a000 - 0x2000, 10_000_000);
        assert_eq!(rig.flash.deadline(), Some(10_000_000 + 706_560));
    }

    #[test]
    fn a_program_that_needs_an_erase_ends_with_the_cell_and_data() {
        // The Color BIOS programs `$AA` and then `$55` over it. On a Toshiba
        // chip it waits for `$00` or DQ5 with no time limit (U-1355).
        let mut rig = Rig::new([Some(Chip::toshiba(Density::Mbit16)), None], SCRIPT);
        rig.program(0x40, 0xaa, 1);
        rig.settle(1_000);
        assert_eq!(rig.read(0, 0x40), 0xaa);
        rig.program(0x40, 0x55, 2_000);
        assert_eq!(rig.flash.deadline(), Some(2_100));
        for i in 0..64u8 {
            // Status, with DQ7 the complement of the data and DQ5 clear.
            assert_eq!(rig.read(0, 0x40) & 0xa0, 0x80, "{i}");
        }
        rig.settle(2_099);
        assert!(rig.flash.busy(0));
        rig.settle(2_100);
        assert!(!rig.flash.busy(0));
        assert_eq!(rig.read(0, 0x40), 0x00);
    }

    #[test]
    fn every_maker_density_and_select_ends_a_program_that_needs_an_erase() {
        for density in [Density::Mbit4, Density::Mbit8, Density::Mbit16] {
            for manufacturer in [0x98, 0xec] {
                for timing in [Timing::IMMEDIATE, Timing::MEASURED_16M, SCRIPT] {
                    let chip = Some(Chip {
                        manufacturer,
                        ..Chip::toshiba(density)
                    });
                    let mut rig = Rig::new([chip, chip], timing);
                    let cell = density.bytes() - 0x2480;
                    for select in 0..2 {
                        for (at, value) in [(1, 0xaa), (10_000, 0x55)] {
                            rig.command(select, 0xa0, at);
                            rig.put(select, cell, value, at);
                            rig.settle(at + 406);
                            assert!(!rig.flash.busy(select));
                        }
                        assert_eq!(rig.read(select, cell), 0, "{chip:?} {select}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_program_an_older_file_left_without_an_end_is_over_after_a_load() {
        let mut rig = Rig::new([Some(Chip::toshiba(Density::Mbit16)), None], SCRIPT);
        rig.protect(0, 1);
        rig.program(0x1_0040, 0x55, 1);
        let mut old = rig.flash;
        old.chips[0].deadline = STALLED;
        old.check(&rig.profile, Some(1_000_000)).unwrap();
        rig.flash.load_scalars(&old);
        assert!(!rig.flash.busy(0));
        assert_eq!(rig.flash.locks(0), 1);
        assert_eq!(rig.read(0, 0x1_0040), 0xff);
    }

    #[test]
    fn check_rejects_states_the_profile_cannot_reach() {
        let profile = Profile {
            chips: [Some(Chip::toshiba(Density::Mbit4)), None],
            timing: SCRIPT,
        };
        let mut rig = Rig::new(profile.chips, SCRIPT);
        rig.program(0x40, 0x0f, 1);
        let good = rig.flash;
        good.check(&profile, Some(1)).unwrap();
        assert!(good.check(&profile, Some(102)).is_err());
        let mut bad = good;
        bad.chips[1].phase = 1;
        assert!(bad.check(&profile, None).is_err());
        let mut bad = good;
        bad.chips[0].target = 0x8_0000;
        assert!(bad.check(&profile, None).is_err());
        let mut bad = good;
        bad.chips[0].op = 9;
        assert!(bad.check(&profile, None).is_err());
        // A pending operation on a locked block or a read-only chip is refused.
        let mut bad = good;
        bad.chips[0].locks = 1;
        assert!(bad.check(&profile, Some(1)).is_err());
        let read_only = Profile {
            chips: [
                Some(Chip::toshiba(Density::Mbit4)).map(|c| Chip {
                    writable: false,
                    ..c
                }),
                None,
            ],
            timing: SCRIPT,
        };
        assert!(good.check(&read_only, Some(1)).is_err());
        let mut bad = Flash::default();
        bad.chips[0].locks = 1 << 11;
        assert!(bad.check(&profile, None).is_err());
        let mut bad = Flash::default();
        bad.chips[0].flags = ACK;
        assert!(bad.check(&profile, None).is_err());
    }
}
