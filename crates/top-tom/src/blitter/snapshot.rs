// SPDX-License-Identifier: MPL-2.0

use super::{
    registers::{B_CMD, DEFERRED, DSTENZ, DSTWRZ, NOGO, Registers, SRCEN, SRCENX, SRCENZ, halves},
    schedule::{Blitter, Operation, PendingDepth, Phase, Unsupported, unsupported},
};

/// Canonical blitter continuation words. The board owns the independent
/// clock deadline and transfer receipt in its savestate.
pub type Image = [u32; 76];

impl Blitter {
    #[must_use]
    pub fn image(&self) -> Image {
        let mut words = [0; 76];
        words[..31].copy_from_slice(&self.programmed.0);
        if let Some(op) = self.active {
            words[31..62].copy_from_slice(&op.regs.0);
            store(&mut words[62..64], op.previous);
            store(&mut words[64..66], op.current);
            store(&mut words[66..68], op.destination);
            words[68] = op.source_clip;
            words[69] = u32::from(op.outer) << 16 | u32::from(op.inner);
            words[70] = u32::from(op.phase as u8) << 8 | u32::from(op.shift);
            if op.phase == Phase::DepthWrite {
                words[73] = u32::from(op.pending_depth.end)
                    | (u32::from(op.pending_depth.data.is_some()) << 1);
                store(
                    &mut words[74..76],
                    op.pending_depth.data.unwrap_or_default(),
                );
            }
        }
        if let Some(diagnostic) = self.diagnostic {
            words[71] = diagnostic.command;
            words[72] = 1
                | (u32::from(diagnostic.invalid_a1_flags) << 1)
                | (u32::from(diagnostic.invalid_a2_flags) << 2);
        }
        words
    }

    /// Rejects reserved phases, flags or noncanonical inactive fields.
    #[must_use]
    pub fn from_image(words: &Image) -> Option<Self> {
        let mut programmed = Registers::default();
        programmed.0.copy_from_slice(&words[..31]);
        let depth_data = load(&words[74..76]);
        let depth_flags = words[73];
        if depth_flags > 3
            || (depth_flags & 2 == 0 && depth_data != 0)
            || (words[70] >> 8 != Phase::DepthWrite as u32 && depth_flags != 0)
        {
            return None;
        }
        let active = if words[70] == 0 {
            if words[31..70].iter().any(|&word| word != 0) {
                return None;
            }
            None
        } else {
            let phase = match words[70] >> 8 {
                1 => Phase::ExtraSource,
                2 => Phase::Source,
                3 => Phase::Destination,
                4 => Phase::Turnaround,
                5 => Phase::Colour,
                6 => Phase::A1Fraction,
                7 => Phase::A1Integer,
                8 => Phase::A2Integer,
                9 => Phase::ExtraSourceDepth,
                10 => Phase::SourceDepth,
                11 => Phase::DestinationDepth,
                12 => Phase::DepthWrite,
                _ => return None,
            };
            let mut regs = Registers::default();
            regs.0.copy_from_slice(&words[31..62]);
            let features = unsupported(&regs);
            let command = features.command;
            if command & (DEFERRED | NOGO) != 0
                || features.invalid_a1_flags
                || features.invalid_a2_flags
                || words[70] & 0xff > 63
                || (regs.0[B_CMD] & SRCEN == 0 && words[70] & 0xff != 0)
            {
                return None;
            }
            let source = command & SRCEN != 0 || command & (SRCENX | SRCENZ) == SRCENX | SRCENZ;
            let phase_enabled = match phase {
                Phase::ExtraSourceDepth => command & (SRCENX | SRCENZ) == SRCENX | SRCENZ,
                Phase::SourceDepth => source && command & SRCENZ != 0,
                Phase::DestinationDepth => command & DSTENZ != 0,
                Phase::DepthWrite => command & DSTWRZ != 0,
                _ => true,
            };
            if !phase_enabled {
                return None;
            }
            let op = Operation {
                regs,
                previous: load(&words[62..64]),
                current: load(&words[64..66]),
                destination: load(&words[66..68]),
                source_clip: words[68],
                inner: halves(words[69]).1,
                outer: halves(words[69]).0,
                shift: words[70].to_le_bytes()[0],
                phase,
                pending_depth: PendingDepth {
                    data: (depth_flags & 2 != 0).then_some(depth_data),
                    end: depth_flags & 1 != 0,
                },
            };
            if (!op.format().1 && (op.shift > 7 || depth_data > 0xffff))
                || (phase == Phase::DepthWrite && op.inner == 0 && !op.pending_depth.end)
            {
                return None;
            }
            Some(op)
        };
        let diagnostic = match words[72] {
            0 if words[71] == 0 => None,
            flags if flags <= 7 && flags & 1 != 0 && words[71] & NOGO == 0 => {
                let command = words[71];
                let command_bits = command & DEFERRED;
                if command_bits == 0 && flags == 1 {
                    return None;
                }
                Some(Unsupported {
                    command,
                    command_bits,
                    invalid_a1_flags: flags & 2 != 0,
                    invalid_a2_flags: flags & 4 != 0,
                })
            }
            _ => return None,
        };
        Some(Self {
            programmed,
            active,
            diagnostic,
        })
    }
}

fn store(words: &mut [u32], value: u64) {
    let bytes = value.to_be_bytes();
    words[0] = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    words[1] = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
}

fn load(words: &[u32]) -> u64 {
    (u64::from(words[0]) << 32) | u64::from(words[1])
}
