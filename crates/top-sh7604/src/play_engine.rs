// SPDX-License-Identifier: MPL-2.0
//! An engine of the host that runs the cached code of a stretch.
//!
//! [`StretchEngine`] stands in for the interpreter of `Sh7604::stretch` from one
//! instruction boundary to another. It has the registers, and it reaches the
//! cache and the lent memory through [`StretchMemory`] only, so this crate knows
//! no host code. The stretch takes over where the engine stops.
//!
//! # Guard
//!
//! An engine follows the clock rules of a stretch: every instruction is judged
//! alone, and one that cannot be paid does not happen. Each method of
//! [`StretchMemory`] makes the same changes, in the same order and for the same
//! clocks, as the interpreter does for that access. What it refuses has changed
//! nothing, and the interpreter then meets it at the same clock.
//!
//! An engine runs only where a stretch runs. Accurate has no stretch. An engine
//! is never saved or hashed, and a result never depends on whether one is there.
use super::super::{Direct, FetchLine, Operand, read};
use super::{Waits, direct_access};
use crate::cache::{self, CacheControl, CodeLines};
use crate::isa::Registers;
use crate::master::{CycleKind, Sh7604, Size};
use alloc::boxed::Box;
use top_state::MemBlock;

/// Not the address of any instruction or operand of the cached space.
const NO_PC: u32 = u32::MAX;

/// Runs the cached code of one CPU inside a stretch. It moves with the CPU when a
/// board goes to another thread.
pub trait StretchEngine: core::fmt::Debug + Send {
    /// Runs instructions from `regs.pc`, which is not a slot, for at most
    /// `clocks`. It can stop at any instruction, also before the first.
    fn run(
        &mut self,
        regs: &mut Registers,
        memory: &mut StretchMemory<'_, '_>,
        clocks: u32,
    ) -> StretchRun;
}

/// What an engine did.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StretchRun {
    /// Clocks used, never more than were given.
    pub clocks: u32,
    /// Instructions retired.
    pub retired: u32,
    /// Where the last branch goes if its slot is the next instruction.
    pub slot: Option<u32>,
    /// The last instruction that retired.
    pub word: Option<u16>,
}

/// A line that was looked up for the code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StretchLine {
    pub bytes: [u8; 16],
    /// Clocks of the fill, 0 without one.
    pub clocks: u32,
}

/// An access that happened.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StretchAccess {
    /// What a load read, in the low bits. 0 for a store.
    pub value: u32,
    /// Clocks on top of the issue.
    pub clocks: u32,
    /// The line that the code runs from has to be looked up again before the
    /// next instruction: it changed, it may be gone, or the lookup would change
    /// the LRU order.
    pub refetch: bool,
}

/// The cache of the CPU and the memory lent to its stretch.
///
/// `clocks` is always what is left of the clocks given to the engine. A method
/// that returns `None` has changed nothing.
pub struct StretchMemory<'a, 'm> {
    pub(super) cache: &'a mut CacheControl,
    pub(super) code: &'a mut CodeLines,
    pub(super) data: &'a mut MemBlock,
    pub(super) mem: &'a mut Direct<'m>,
    pub(super) line: &'a mut FetchLine,
    pub(super) waits: &'a mut Waits,
    /// Where the clocks of the stretch end.
    pub(super) limit: u16,
}

impl StretchMemory<'_, '_> {
    /// The code of `line` as a fetch would see it, without a change.
    #[must_use]
    pub fn peek_line(&self, line: u32) -> Option<[u8; 16]> {
        if line >> 29 != 0 || self.cache.ccr & 1 == 0 {
            return None;
        }
        if let Some(way) = self.cache.lookup(line) {
            return Some(self.resident(cache::index(way, line & !15)));
        }
        let (bytes, _) = self.mem.read(line & !15, 16, true)?;
        bytes.try_into().ok()
    }

    /// Makes `line`, an aligned address of the cached space, the current line of
    /// the code. Needs the clocks of its fill and one more.
    pub fn fetch_line(&mut self, line: u32, clocks: u32) -> Option<StretchLine> {
        if let Some(index) = self.line.get(line) {
            return Some(StretchLine {
                bytes: self.resident(index),
                clocks: 0,
            });
        }
        if line >> 29 != 0 || self.cache.ccr & 1 == 0 {
            return None;
        }
        let (way, paid) = if let Some(way) = self.cache.play_hit(line) {
            (way, 0)
        } else {
            let way = self.cache.play_replaces(line, line)?;
            let (bytes, fill) = self.mem.read(line, 16, true)?;
            if u32::from(fill) >= clocks {
                return None;
            }
            cache::put_line(self.code, self.data, way, line, bytes.try_into().ok()?);
            self.cache.play_fill(line, way);
            self.pay(clocks, fill);
            (way, fill)
        };
        let index = cache::index(way, line);
        *self.line = FetchLine { base: line, index };
        Some(StretchLine {
            bytes: self.resident(index),
            clocks: paid.into(),
        })
    }

    /// Reads an aligned operand. The issue of its instruction is paid.
    #[inline]
    pub fn load(&mut self, address: u32, size: Size, clocks: u32) -> Option<StretchAccess> {
        if address >> 29 == 0
            && self.cache.ccr & 1 != 0
            && let Some(way) = self.cache.play_hit(address)
        {
            return Some(StretchAccess {
                value: cache::get(self.data, cache::index(way, address), size),
                clocks: 0,
                refetch: self.leaves_line(address, false),
            });
        }
        self.access(read(address, size), clocks)
    }

    /// Writes the low bits of `value` to an aligned operand. The issue of its
    /// instruction is paid.
    pub fn store(
        &mut self,
        address: u32,
        size: Size,
        value: u32,
        clocks: u32,
    ) -> Option<StretchAccess> {
        let operand = Operand {
            address,
            size,
            kind: CycleKind::Write,
            data: value,
        };
        self.access(operand, clocks)
    }

    fn access(&mut self, operand: Operand, clocks: u32) -> Option<StretchAccess> {
        // The line of a running instruction is resident, so a miss is never at
        // its own address.
        let room = u16::try_from(clocks).unwrap_or(u16::MAX);
        let (value, paid) = direct_access(
            self.cache, self.code, self.data, self.mem, operand, NO_PC, room,
        )?;
        // The issue is already out of `clocks`, and `pay` counts from before it.
        self.pay(clocks + 1, paid);
        Some(StretchAccess {
            value,
            clocks: paid.into(),
            refetch: operand.address >> 29 == 0
                && self.leaves_line(operand.address, operand.kind.is_write()),
        })
    }

    /// Records clocks other than an issue, with `left` clocks before them.
    fn pay(&mut self, left: u32, clocks: u16) {
        let left = u16::try_from(left).unwrap_or(self.limit);
        let mut used = self.limit.saturating_sub(left);
        self.waits.pay(&mut used, clocks);
    }

    /// Whether the code has to look its line up again after an access to the
    /// cached `address`. A load from the line itself touches what is newest.
    fn leaves_line(&mut self, address: u32, store: bool) -> bool {
        let base = self.line.base;
        if address & !15 == base && !store {
            return false;
        }
        self.line.cached_access(address);
        self.line.base != base
    }

    fn resident(&self, index: usize) -> [u8; 16] {
        self.data.bytes()[index..][..16]
            .try_into()
            .expect("a cache line")
    }
}

impl Sh7604 {
    /// Lets `engine` run the cached code of stretches, or only the interpreter
    /// without one. No result changes.
    pub fn set_stretch_engine(&mut self, engine: Option<Box<dyn StretchEngine>>) {
        self.engine = engine;
    }
}
