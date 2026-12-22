// SPDX-License-Identifier: MPL-2.0

use super::{
    address::{Generator, log_bpp, outer_fraction, outer_integer, x_add},
    colour, interpolate,
    play::{GENERAL, GOURAUD, PATTERN, SOURCE},
    registers::{
        A1_CLIP, A1_FLAGS, A1_FPIXEL, A1_PIXEL, A2_FLAGS, A2_MASK, A2_PIXEL, ABORT, B_CMD, B_COUNT,
        B_DSTD, B_DSTZ, B_PATD, B_SRCD, B_SRCZ1, B_SRCZ2, B_STOP, BCOMPEN, BKGWREN, BUSHI, CLIP_A1,
        CMPDST, DCOMPEN, DSTA2, DSTEN, DSTENZ, DSTWRZ, GOURD, GOURZ, NOGO, RESUME, Registers,
        SRCEN, SRCENX, SRCENZ, STOPEN, UPDA1, UPDA1F, UPDA2, ZMODE, halves,
    },
};

/// An enabled colour or depth memory slot. The board supplies its service time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    ExtraSource,
    Source,
    Destination,
    Colour,
    ExtraSourceDepth,
    SourceDepth,
    DestinationDepth,
    DepthWrite,
}

/// Big-endian payload, right-justified to the issued width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub slot: Slot,
    pub address: u32,
    pub width: u8,
    /// Present for a write. Reads return a right-justified payload of this width.
    pub write: Option<u64>,
}

/// The next operation is stable until the board completes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Idle,
    /// An active command awaiting a `B_STOP` strobe. It has no scheduled work.
    Stopped,
    Transfer(Transfer),
    /// A one-Tom-tick internal slot with no external bus effect.
    Tick,
}

/// Most recent attempted command using a reserved FLAGS encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsupported {
    pub command: u32,
    pub invalid_a1_flags: bool,
    pub invalid_a2_flags: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Phase {
    ExtraSource = 1,
    Source,
    Destination,
    Turnaround,
    Colour,
    A1Fraction,
    A1Integer,
    A2Integer,
    ExtraSourceDepth,
    SourceDepth,
    DestinationDepth,
    DepthWrite,
    Stopped,
    ResumeColour,
}

impl Phase {
    fn status(self) -> u16 {
        let inner = match self {
            Self::ExtraSource => 1 << 3,
            Self::ExtraSourceDepth => 1 << 4,
            Self::Source => 1 << 5,
            Self::SourceDepth => 1 << 6,
            Self::Destination => 1 << 7,
            Self::DestinationDepth => 1 << 8,
            Self::DepthWrite => 1 << 10,
            Self::Turnaround | Self::Colour | Self::ResumeColour => 1 << 9,
            Self::Stopped => (1 << 9) | 2,
            _ => 1 << 2,
        };
        let outer = match self {
            Self::A1Fraction => 1 << 13,
            Self::A1Integer => 1 << 14,
            Self::A2Integer => 1 << 15,
            _ => 1 << 12,
        };
        inner | outer
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PendingDepth {
    pub data: Option<u64>,
    pub end: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Operation {
    pub regs: Registers,
    pub previous: u64,
    pub current: u64,
    pub destination: u64,
    pub source_clip: u32,
    pub inner: u16,
    pub outer: u16,
    pub shift: u8,
    pub phase: Phase,
    pub pending_depth: PendingDepth,
}

impl Operation {
    fn new(regs: Registers) -> Self {
        let mut op = Self {
            regs,
            previous: 0,
            current: regs.phrase(B_SRCD),
            destination: 0,
            source_clip: 0,
            inner: 0,
            outer: halves(regs.0[B_COUNT]).0,
            shift: 0,
            phase: Phase::Colour,
            pending_depth: PendingDepth::default(),
        };
        op.start_line();
        op
    }

    pub(super) fn has(&self, bits: u32) -> bool {
        self.regs.0[B_CMD] & bits != 0
    }

    pub(super) fn generators(&self) -> (Generator, Generator) {
        if self.has(DSTA2) {
            (Generator::A1, Generator::A2)
        } else {
            (Generator::A2, Generator::A1)
        }
    }

    pub(super) fn format(&self) -> (u32, bool, u8) {
        let flags = self.generators().1.flags(&self.regs);
        let size = log_bpp(flags);
        let bpp = 1 << size;
        let phrase = x_add(flags) == 0;
        let width = if phrase {
            8
        } else {
            [1, 1, 1, 1, 2, 4][size as usize]
        };
        (bpp, phrase, width)
    }

    fn start_line(&mut self) {
        let (source, destination) = self.generators();
        let dst = destination.pixel(&self.regs);
        let src = source.pixel(&self.regs);
        let (bpp, phrase, _) = self.format();
        let shift = dst.wrapping_sub(src) << log_bpp(destination.flags(&self.regs));
        self.shift = if self.has(SRCEN) {
            shift.to_le_bytes()[0] & if phrase { 63 } else { 7 }
        } else {
            0
        };
        if phrase && self.has(BCOMPEN) {
            let low = if bpp < 8 { 0 } else { dst & (64 / bpp - 1) };
            self.shift = (self.shift & 0x38) | low.to_le_bytes()[0];
        }
        self.inner = halves(self.regs.0[B_COUNT]).1;
        self.source_clip = src;
        self.start_iteration(self.has(SRCENX));
    }

    fn start_iteration(&mut self, extra: bool) {
        self.destination = self.regs.phrase(B_DSTD);
        self.phase = if extra {
            Phase::ExtraSource
        } else if self.has(SRCEN) {
            Phase::Source
        } else {
            self.destination_phase(false)
        };
    }

    fn next_inner(&self) -> (u16, bool) {
        let (bpp, phrase, _) = self.format();
        let x = halves(self.generators().1.pixel(&self.regs)).1;
        let pixels = 64_u16 >> bpp.trailing_zeros();
        let dec = if !phrase {
            1
        } else if bpp < 8 {
            x & 1
        } else {
            pixels - (x & (pixels - 1))
        };
        let next = self.inner.wrapping_sub(dec);
        (
            next,
            self.inner == 0 || next == 0 || (!self.inner & next & 0x8000 != 0),
        )
    }

    fn colour_mask(&self) -> u64 {
        let (source, destination) = self.generators();
        let (bpp, phrase, width) = self.format();
        let clip = self.has(CLIP_A1);
        let x = destination.pixel(&self.regs) & 0xffff;
        let bounds = self.regs.0[A1_CLIP] & 0x7fff_7fff;
        let right = bounds & 0xffff;
        let bottom = bounds >> 16;
        let a1 = if source == Generator::A1 {
            self.source_clip
        } else {
            destination.pixel(&self.regs)
        };
        if clip && ((a1 & 0xffff) >= right || (a1 >> 16) >= bottom) {
            return 0;
        }
        if !phrase {
            return self.pixel_mask(bpp, width);
        }
        let pixels = 64 / bpp;
        let first = x & (pixels - 1);
        let (count, final_slot) = self.next_inner();
        let lane_end = |value: u32| ((value.wrapping_sub(1)) & (pixels - 1)) + 1;
        let mut end = if final_slot {
            lane_end(u32::from(count))
        } else {
            pixels
        };
        let edge_mask = match bpp {
            32 => 0x7ffe,
            16 => 0x7ffc,
            _ => 0x7ff8,
        };
        if clip && (x ^ right) & edge_mask == 0 {
            end = end.min(lane_end(right));
        }
        if first >= end {
            return 0;
        }
        low_mask((pixels - first) * bpp) & !low_mask((pixels - end) * bpp)
    }

    fn pixel_mask(&self, bpp: u32, width: u8) -> u64 {
        if bpp < 8 {
            let (_, offset) = self.generators().1.address(&self.regs, false);
            low_mask(bpp) << (8 - bpp - offset)
        } else {
            low_mask(u32::from(width) * 8)
        }
    }

    fn source_depth(&self) -> u64 {
        let current = self.regs.phrase(B_SRCZ1);
        let shift = if self.has(SRCENZ | DSTWRZ) {
            self.shift & 0x30
        } else {
            0
        };
        colour::align(self.regs.phrase(B_SRCZ2), current, u32::from(shift), true)
    }

    fn source_colour(&self) -> u64 {
        colour::align(
            self.previous,
            self.current,
            u32::from(self.shift),
            self.format().1,
        )
    }

    fn destination_colour(&self) -> u64 {
        if self.has(DSTEN) {
            self.destination
        } else {
            self.regs.phrase(B_DSTD)
        }
    }

    fn inhibit_mask(&self) -> u64 {
        let (bpp, phrase, _) = self.format();
        let mut mask = 0;
        if self.has(BCOMPEN) {
            mask |= colour::expansion_inhibit(self.source_colour(), phrase, self.next_inner().0);
        }
        if self.has(DCOMPEN) {
            let compare_source = !self.has(CMPDST);
            let operand = if compare_source {
                self.source_colour()
            } else {
                self.destination_colour()
            };
            mask |= colour::compare_inhibit(
                operand,
                self.regs.phrase(B_PATD),
                bpp,
                phrase,
                compare_source,
            );
        }
        if bpp == 16 && self.has(ZMODE) {
            mask |= !interpolate::depth_mask(
                self.source_depth(),
                self.regs.phrase(B_DSTZ),
                self.regs.0[B_CMD],
            );
        }
        mask
    }

    pub(super) fn collision(&self) -> bool {
        let (bpp, _, width) = self.format();
        x_add(self.generators().1.flags(&self.regs)) == 1
            && !self.has(BKGWREN)
            && self.inhibit_mask() & self.pixel_mask(bpp, width) != 0
    }

    fn colour_write_mask(&self) -> Option<u64> {
        let (bpp, phrase, width) = self.format();
        let coverage = self.colour_mask();
        let background = self.has(BKGWREN);
        let coverage = if coverage == 0 && !phrase && background {
            self.pixel_mask(bpp, width)
        } else {
            coverage
        };
        let mask = coverage & !self.inhibit_mask();
        if (coverage == 0 && phrase) || (mask == 0 && !phrase && !background) {
            return None;
        }
        Some(mask)
    }

    fn colour_write(&self, mask: u64) -> u64 {
        let (_, _, width) = self.format();
        let output = colour::select(&self.regs, self.source_colour(), self.destination_colour());
        colour::merge(output, self.destination, mask) & low_mask(8 * u32::from(width))
    }

    fn depth_write(&self) -> Option<u64> {
        let coverage = self.colour_mask();
        let mask = coverage & !self.inhibit_mask();
        let (bpp, phrase, _) = self.format();
        let source = self.source_depth();
        if phrase && coverage != 0 {
            let mask = if bpp == 16 {
                mask
            } else {
                // Outside 16bpp, preserve any whole Z lane that no colour bit covers.
                interpolate::lanes(mask, |lane, _| if lane == 0 { 0 } else { u16::MAX })
            };
            Some(colour::merge(source, self.regs.phrase(B_DSTZ), mask))
        } else if mask != 0 {
            Some(source & 0xffff)
        } else {
            None
        }
    }

    fn destination_phase(&self, after_read: bool) -> Phase {
        // A phrase comparator may mask lanes even with full span coverage.
        let (bpp, phrase, _) = self.format();
        let coverage = self.colour_mask();
        let compare = self.has(BCOMPEN | DCOMPEN) || (bpp == 16 && self.has(ZMODE));
        let merge = if phrase {
            coverage != u64::MAX || compare
        } else {
            bpp < 8
        };
        let implicit_read = !self.has(BKGWREN) && coverage != 0 && merge;
        if self.has(DSTEN) || implicit_read {
            Phase::Destination
        } else {
            self.after_destination(after_read)
        }
    }

    fn after_destination(&self, after_read: bool) -> Phase {
        if self.has(DSTENZ) {
            Phase::DestinationDepth
        } else {
            self.before_colour(after_read)
        }
    }

    fn before_colour(&self, after_read: bool) -> Phase {
        if after_read && self.colour_write_mask().is_some() {
            Phase::Turnaround
        } else {
            Phase::Colour
        }
    }

    fn action(&self) -> Action {
        let (_, phrase, width) = self.format();
        self.action_with_ink::<GENERAL>(self.generators(), phrase, width)
    }

    pub(super) fn action_with_ink<const INK: u8>(
        &self,
        (source, destination): (Generator, Generator),
        phrase: bool,
        width: u8,
    ) -> Action {
        let (slot, generator, write, depth) = match self.phase {
            Phase::ExtraSource => (Slot::ExtraSource, source, None, false),
            Phase::Source => (Slot::Source, source, None, false),
            Phase::Destination => (Slot::Destination, destination, None, false),
            Phase::ExtraSourceDepth => (Slot::ExtraSourceDepth, source, None, true),
            Phase::SourceDepth => (Slot::SourceDepth, source, None, true),
            Phase::DestinationDepth => (Slot::DestinationDepth, destination, None, true),
            Phase::Colour => {
                let Some(mask) = self.colour_write_mask() else {
                    return Action::Tick;
                };
                (
                    Slot::Colour,
                    destination,
                    Some(self.play_colour::<INK>(mask, phrase, width)),
                    false,
                )
            }
            Phase::DepthWrite => {
                let Some(data) = self.pending_depth.data else {
                    return Action::Tick;
                };
                (Slot::DepthWrite, destination, Some(data), true)
            }
            Phase::Stopped => return Action::Stopped,
            _ => return Action::Tick,
        };
        // A differently formatted source still feeds a destination-width
        // transfer. Keep the requested byte address, including any skew.
        let font = self.has(BCOMPEN) && matches!(slot, Slot::ExtraSource | Slot::Source);
        let (address, width) = if depth {
            (
                generator.depth_address(&self.regs, phrase),
                if phrase { 8 } else { 2 },
            )
        } else {
            (
                generator.address(&self.regs, phrase && !font).0,
                if font && !phrase { 1 } else { width },
            )
        };
        Action::Transfer(Transfer {
            slot,
            address,
            width,
            write,
        })
    }

    fn play_colour<const INK: u8>(&self, mask: u64, phrase: bool, width: u8) -> u64 {
        let value = match INK {
            PATTERN => self.regs.phrase(B_PATD),
            SOURCE => colour::align(self.previous, self.current, u32::from(self.shift), phrase),
            GOURAUD => interpolate::intensity(&self.regs).0,
            _ => return self.colour_write(mask),
        };
        colour::merge(value, self.destination, mask) & low_mask(u32::from(width) * 8)
    }

    /// Retire the current slot. Return true at final writeback.
    pub(super) fn finish(&mut self, data: u64, stop_enabled: bool) -> bool {
        let (source, _) = self.generators();
        match self.phase {
            Phase::ExtraSource | Phase::Source => {
                self.previous = self.current;
                self.current = data;
                self.source_clip = source.pixel(&self.regs);
                if self.has(SRCENZ) {
                    self.phase = if self.phase == Phase::ExtraSource {
                        Phase::ExtraSourceDepth
                    } else {
                        Phase::SourceDepth
                    };
                } else {
                    self.finish_source(self.phase == Phase::ExtraSource && self.has(SRCEN));
                }
            }
            Phase::ExtraSourceDepth | Phase::SourceDepth => {
                self.regs.set_phrase(B_SRCZ2, self.regs.phrase(B_SRCZ1));
                self.regs.set_phrase(B_SRCZ1, data);
                self.finish_source(self.phase == Phase::ExtraSourceDepth);
            }
            Phase::Destination => {
                self.destination = data;
                self.phase = self.after_destination(true);
            }
            Phase::DestinationDepth => {
                self.regs.set_phrase(B_DSTZ, data);
                self.phase = self.before_colour(true);
            }
            Phase::Turnaround => self.phase = Phase::Colour,
            Phase::Colour if stop_enabled && self.collision() => self.phase = Phase::Stopped,
            Phase::Colour | Phase::ResumeColour => return self.finish_colour(),
            Phase::Stopped => {}
            Phase::DepthWrite => {
                let pending = core::mem::take(&mut self.pending_depth);
                return self.finish_iteration(pending.end);
            }
            Phase::A1Fraction => {
                outer_fraction(&mut self.regs);
                return self.after_fraction();
            }
            Phase::A1Integer => {
                outer_integer(&mut self.regs, Generator::A1);
                return self.after_a1();
            }
            Phase::A2Integer => {
                outer_integer(&mut self.regs, Generator::A2);
                return self.end_line();
            }
        }
        false
    }

    fn finish_source(&mut self, another_source: bool) {
        self.generators().0.step(&mut self.regs);
        self.phase = if another_source {
            Phase::Source
        } else {
            self.destination_phase(true)
        };
    }

    fn finish_colour(&mut self) -> bool {
        let (next, end) = self.next_inner();
        if self.has(DSTWRZ) {
            // Sample depth and coverage at the same pointer and count as colour.
            self.pending_depth = PendingDepth {
                data: self.depth_write(),
                end,
            };
        }
        self.inner = next;
        if self.has(GOURD) {
            let (integer, fraction) = interpolate::intensity(&self.regs);
            self.regs.set_phrase(B_PATD, integer);
            self.regs.set_phrase(B_SRCD, fraction);
        }
        if self.has(GOURZ) {
            interpolate::advance_depth(&mut self.regs);
        }
        if self.has(DSTWRZ) {
            self.phase = Phase::DepthWrite;
            false
        } else {
            self.finish_iteration(end)
        }
    }

    fn finish_iteration(&mut self, end: bool) -> bool {
        self.generators().1.step(&mut self.regs);
        if !end {
            self.start_iteration(false);
            false
        } else if self.has(UPDA1F) {
            self.phase = Phase::A1Fraction;
            false
        } else {
            self.after_fraction()
        }
    }

    fn after_fraction(&mut self) -> bool {
        if self.has(UPDA1 | UPDA1F) {
            self.phase = Phase::A1Integer;
            false
        } else {
            self.after_a1()
        }
    }

    fn after_a1(&mut self) -> bool {
        if self.has(UPDA2) {
            self.phase = Phase::A2Integer;
            false
        } else {
            self.end_line()
        }
    }

    fn end_line(&mut self) -> bool {
        self.outer = self.outer.wrapping_sub(1);
        if self.outer == 0 {
            true
        } else {
            self.start_line();
            false
        }
    }
}

fn low_mask(bits: u32) -> u64 {
    match bits {
        0 => 0,
        _ => u64::MAX >> (64 - bits),
    }
}

/// Tom's register file and single resumable blitter schedule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Blitter {
    pub(super) programmed: Registers,
    pub(super) active: Option<Operation>,
    pub(super) diagnostic: Option<Unsupported>,
}

impl Blitter {
    /// Read one big-endian MMIO word at an even byte offset.
    #[must_use]
    pub fn read_word(&self, offset: u32) -> u16 {
        let live = self.active.as_ref().map_or(&self.programmed, |op| &op.regs);
        let index = (offset / 4) as usize;
        let value = match index {
            A1_FLAGS => live.0[A1_PIXEL],
            A2_MASK => live.0[A2_PIXEL],
            B_CMD => self.status(),
            _ => self.programmed.read(index),
        };
        let (high, low) = halves(value);
        if offset & 2 == 0 { high } else { low }
    }

    /// Whether a programming change targets an owned blit (note 3).
    /// `B_STOP` is a live control and unimplemented offsets are ignored.
    #[must_use]
    pub fn debug_active_write(&self, offset: u32, data: u16, mask: u16) -> bool {
        let index = (offset / 4) as usize;
        if self.active.is_none() || mask == 0 || index == B_STOP || index > 38 {
            return false;
        }
        if offset == 0x3a && mask == 0xffff {
            let high = self.programmed.read(index) & 0xffff_0000;
            return (high | u32::from(data)) & NOGO == 0;
        }
        let (high, low) = halves(self.programmed.read(index));
        let current = if offset & 2 == 0 { high } else { low };
        (data ^ current) & mask != 0
    }

    /// Update the enabled bytes of one big-endian MMIO word. Only a
    /// fully strobed low `B_CMD` word can start an operation.
    pub fn write_word(&mut self, offset: u32, data: u16, mask: u16) {
        self.write::<true>(offset, data, mask);
    }

    /// Keep programming strobes while Play holds IDLE low after a burst.
    pub fn write_while_busy(&mut self, offset: u32, data: u16, mask: u16) {
        self.write::<false>(offset, data, mask);
    }

    fn write<const LAUNCH: bool>(&mut self, offset: u32, data: u16, mask: u16) {
        let shift = 8 * (2 - (offset & 2));
        let index = (offset / 4) as usize;
        self.programmed
            .write(index, u32::from(data) << shift, u32::from(mask) << shift);
        if index == B_STOP {
            self.stop_control(u32::from(data & mask) << shift);
            return;
        }
        if !LAUNCH || offset != 0x3a || mask != 0xffff || self.active.is_some() {
            return;
        }
        let command = self.programmed.0[B_CMD];
        if command & NOGO != 0 {
            return;
        }
        let unsupported = unsupported(&self.programmed);
        if unsupported.invalid_a1_flags || unsupported.invalid_a2_flags {
            self.diagnostic = Some(unsupported);
        } else {
            self.active = Some(Operation::new(self.programmed));
        }
    }

    fn stop_control(&mut self, strobes: u32) {
        let Some(op) = self.active.as_mut().filter(|op| op.phase == Phase::Stopped) else {
            return;
        };
        if strobes & ABORT != 0 {
            self.writeback();
        } else if strobes & RESUME != 0 {
            op.phase = Phase::ResumeColour;
        }
    }

    #[must_use]
    pub fn status(&self) -> u32 {
        self.active.as_ref().map_or(0x805, |op| {
            (u32::from(op.inner) << 16) | u32::from(op.phase.status())
        })
    }

    #[must_use]
    pub fn bushi(&self) -> bool {
        self.active.as_ref().is_some_and(|op| op.has(BUSHI))
    }

    /// A command owns the engine, including one held at a collision stop.
    #[must_use]
    pub fn active(&self) -> bool {
        self.active.is_some()
    }

    /// The programmed registers by longword offset from `$F02200`, for
    /// observers. At launch these are the running command's settings.
    #[must_use]
    pub fn programmed(&self) -> &[u32; 31] {
        &self.programmed.0
    }

    /// Sticky through later commands, cleared by reset.
    #[must_use]
    pub fn unsupported(&self) -> Option<Unsupported> {
        self.diagnostic
    }

    #[must_use]
    pub fn action(&self) -> Action {
        self.active.as_ref().map_or(Action::Idle, Operation::action)
    }

    /// Retire a completed bus transfer or the due internal tick. Only
    /// transfer reads use `data`. Return true when the command completes.
    pub fn complete(&mut self, data: u64) -> bool {
        let Some(op) = &mut self.active else {
            return false;
        };
        if !op.finish(data, self.programmed.0[B_STOP] & STOPEN != 0) {
            return false;
        }
        self.writeback();
        true
    }

    pub(super) fn writeback(&mut self) {
        if let Some(op) = self.active.take() {
            for index in [A1_PIXEL, A1_FPIXEL, A2_PIXEL] {
                self.programmed.0[index] = op.regs.0[index];
            }
        }
    }
}

pub(super) fn unsupported(regs: &Registers) -> Unsupported {
    let a1 = regs.0[A1_FLAGS];
    let a2 = regs.0[A2_FLAGS];
    let command = regs.0[B_CMD];
    Unsupported {
        command,
        invalid_a1_flags: log_bpp(a1) > 5,
        invalid_a2_flags: log_bpp(a2) > 5 || x_add(a2) == 3,
    }
}

#[cfg(test)]
mod fault_tests {
    use super::*;

    #[test]
    fn active_blitter_programming_excludes_live_control_and_ignored_lanes() {
        let mut blitter = Blitter::default();
        assert!(!blitter.debug_active_write(0, 0x1000, 0xffff));
        blitter.write_word(0x3a, 0, 0xffff);
        assert!(blitter.debug_active_write(0, 0x1000, 0xffff));
        assert!(blitter.debug_active_write(0x3a, 0, 0xffff));
        assert!(!blitter.debug_active_write(0x7a, 1, 0xffff));
        assert!(!blitter.debug_active_write(0, 0x1000, 0x00ff));
    }
}
