// SPDX-License-Identifier: MPL-2.0

use super::{
    address::{Generator, log_bpp, outer_fraction, outer_integer, x_add},
    colour,
    registers::{
        A1_CLIP, A1_FLAGS, A1_FPIXEL, A1_PIXEL, A2_FLAGS, A2_MASK, A2_PIXEL, B_CMD, B_COUNT,
        B_DSTD, B_PATD, B_SRCD, BUSHI, CLIP_A1, DEFERRED, DSTA2, DSTEN, NOGO, Registers, SRCEN,
        SRCENX, UPDA1, UPDA1F, UPDA2, halves,
    },
};

/// An enabled colour memory slot. The board supplies its service time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    ExtraSource,
    Source,
    Destination,
    Colour,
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
    Transfer(Transfer),
    /// A one-Tom-tick internal slot with no external bus effect.
    Tick,
}

/// Most recent attempted command requiring a deferred path or reserved mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsupported {
    pub command: u32,
    pub command_bits: u32,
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
}

impl Phase {
    fn status(self) -> u16 {
        let inner = match self {
            Self::ExtraSource => 1 << 3,
            Self::Source => 1 << 5,
            Self::Destination => 1 << 7,
            Self::Turnaround | Self::Colour => 1 << 9,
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
        };
        op.start_line();
        op
    }

    fn has(&self, bits: u32) -> bool {
        self.regs.0[B_CMD] & bits != 0
    }

    fn generators(&self) -> (Generator, Generator) {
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
        let (_, phrase, _) = self.format();
        let shift = dst.wrapping_sub(src) << log_bpp(destination.flags(&self.regs));
        self.shift = if self.has(SRCEN) {
            shift.to_le_bytes()[0] & if phrase { 63 } else { 7 }
        } else {
            0
        };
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
            let (_, offset) = destination.address(&self.regs, false);
            return if bpp < 8 {
                ((1u64 << bpp) - 1) << (8 - bpp - offset)
            } else {
                low_mask(u32::from(width) * 8)
            };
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

    fn destination_phase(&self, after_read: bool) -> Phase {
        // Packed pixels and partial phrases need a background even without
        // DSTEN. Reuse an explicit D read when one was already requested.
        let (bpp, phrase, _) = self.format();
        let mask = self.colour_mask();
        if self.has(DSTEN) || (mask != 0 && ((phrase && mask != u64::MAX) || bpp < 8)) {
            Phase::Destination
        } else if after_read && mask != 0 {
            Phase::Turnaround
        } else {
            Phase::Colour
        }
    }

    fn action(&self) -> Action {
        let (source, destination) = self.generators();
        let (_, phrase, width) = self.format();
        let (slot, generator, write) = match self.phase {
            Phase::ExtraSource => (Slot::ExtraSource, source, None),
            Phase::Source => (Slot::Source, source, None),
            Phase::Destination => (Slot::Destination, destination, None),
            Phase::Colour => {
                let mask = self.colour_mask();
                if mask == 0 {
                    return Action::Tick;
                }
                let s = colour::align(self.previous, self.current, u32::from(self.shift), phrase);
                let d = if self.has(DSTEN) {
                    self.destination
                } else {
                    self.regs.phrase(B_DSTD)
                };
                let output = colour::select(self.regs.0[B_CMD], s, d, self.regs.phrase(B_PATD));
                let data =
                    colour::merge(output, self.destination, mask) & low_mask(8 * u32::from(width));
                (Slot::Colour, destination, Some(data))
            }
            _ => return Action::Tick,
        };
        let (address, _) = generator.address(&self.regs, phrase);
        // A differently formatted source still feeds a destination-width
        // transfer. Keep the requested byte address, including any skew.
        Action::Transfer(Transfer {
            slot,
            address,
            width,
            write,
        })
    }

    /// Retire the current slot. Return true at final writeback.
    fn finish(&mut self, data: u64) -> bool {
        let (source, destination) = self.generators();
        match self.phase {
            Phase::ExtraSource | Phase::Source => {
                self.previous = self.current;
                self.current = data;
                self.source_clip = source.pixel(&self.regs);
                source.step(&mut self.regs);
                self.phase = if self.phase == Phase::ExtraSource && self.has(SRCEN) {
                    Phase::Source
                } else {
                    self.destination_phase(true)
                };
            }
            Phase::Destination => {
                self.destination = data;
                self.phase = if self.colour_mask() == 0 {
                    Phase::Colour
                } else {
                    Phase::Turnaround
                };
            }
            Phase::Turnaround => self.phase = Phase::Colour,
            Phase::Colour => {
                let (next, end) = self.next_inner();
                self.inner = next;
                destination.step(&mut self.regs);
                if end {
                    if self.has(UPDA1F) {
                        self.phase = Phase::A1Fraction;
                    } else {
                        return self.after_fraction();
                    }
                } else {
                    self.start_iteration(false);
                }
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

    /// Update the enabled bytes of one big-endian MMIO word. Only a
    /// fully strobed low `B_CMD` word can start an operation.
    pub fn write_word(&mut self, offset: u32, data: u16, mask: u16, unlocked: bool) {
        let shift = 8 * (2 - (offset & 2));
        self.programmed.write(
            (offset / 4) as usize,
            u32::from(data) << shift,
            u32::from(mask) << shift,
        );
        if offset != 0x3a || mask != 0xffff || !unlocked || self.active.is_some() {
            return;
        }
        let command = self.programmed.0[B_CMD];
        if command & NOGO != 0 {
            return;
        }
        let unsupported = unsupported(&self.programmed);
        if unsupported.command_bits != 0
            || unsupported.invalid_a1_flags
            || unsupported.invalid_a2_flags
        {
            self.diagnostic = Some(unsupported);
        } else {
            self.active = Some(Operation::new(self.programmed));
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
        self.programmed.0[B_CMD] & BUSHI != 0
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
        if !op.finish(data) {
            return false;
        }
        for index in [A1_PIXEL, A1_FPIXEL, A2_PIXEL] {
            self.programmed.0[index] = op.regs.0[index];
        }
        self.active = None;
        true
    }
}

pub(super) fn unsupported(regs: &Registers) -> Unsupported {
    let a1 = regs.0[A1_FLAGS];
    let a2 = regs.0[A2_FLAGS];
    let command = regs.0[B_CMD];
    Unsupported {
        command,
        command_bits: command & DEFERRED,
        invalid_a1_flags: log_bpp(a1) > 5,
        invalid_a2_flags: log_bpp(a2) > 5 || x_add(a2) == 3,
    }
}
