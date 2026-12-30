// SPDX-License-Identifier: MPL-2.0
//! Physical join for the atomic start in `dma.rs` §§5.2–5.3. Only the last
//! lap survives a multi-lap replacement. Report the overwritten prefix as
//! loss instead of reading its values back from a later lap. Work is bounded
//! by one target bank, including the composed program-copy fast path.

use super::{Controls, DmaTarget, Memory, Mode, PROGRAM, Start, Transfer};
use crate::ngcd::NgcdDebugMemory as Store;
use top_bus::{
    CycleKind, CycleRole, CycleStatus, Observer, Size,
    observe::{
        EvidenceBacking, EvidenceKey, EvidenceKind, EvidencePart, EvidenceRecord, PhysicalSpan,
        ProducerId, StoreId,
    },
};
use top_time::Time;

pub(in crate::ngcd) struct Receipt {
    transfer: Transfer,
    program: u32,
    dac: u16,
    mask: u16,
}

impl Start {
    pub(in crate::ngcd) fn receipt(&self, c: &Controls) -> Option<Receipt> {
        let Self::Transfer(transfer) = self else {
            return None;
        };
        Some(Receipt {
            transfer: *transfer,
            program: c.dma.addresses[0] & !1,
            dac: c.decoder.transfer.dac,
            mask: c.decoder.mask(),
        })
    }
}

#[derive(Clone, Copy)]
struct Byte {
    store: StoreId,
    offset: u64,
    logical: u64,
}

impl Byte {
    fn range(self, size: Size) -> (PhysicalSpan, u64) {
        (
            PhysicalSpan {
                store: self.store,
                start: self.offset,
                end: self.offset + size as u64,
            },
            self.logical,
        )
    }
}

impl Receipt {
    /// Source bytes in output order, before masking the high strobe.
    /// Memory modes always sample underlying aligned program RAM.
    fn lanes(&self, iteration: u32, beat: usize) -> [Option<Byte>; 2] {
        let advance = iteration.wrapping_mul(2);
        let mut lanes = match self.transfer.mode {
            Mode::Copy | Mode::Expand => [0, 1].map(|lane| {
                let logical = u64::from(self.program.wrapping_add(advance) + lane);
                Some(Byte {
                    store: Store::Program.cycle_store(),
                    offset: logical % Store::Program.cycle_len() as u64,
                    logical,
                })
            }),
            Mode::DecoderCopy | Mode::DecoderExpand => [0, 1].map(|lane| {
                let [lo, hi, ..] = advance.to_le_bytes();
                let logical = self
                    .dac
                    .wrapping_add(u16::from_le_bytes([lo, hi]))
                    .wrapping_add(lane);
                Some(Byte {
                    store: StoreId(11),
                    offset: u64::from(logical & self.mask),
                    logical: u64::from(logical),
                })
            }),
            Mode::Fill | Mode::AddressWords | Mode::AddressBytes => [None; 2],
        };
        if beat == 0 {
            match self.transfer.mode {
                Mode::Expand => lanes.reverse(),
                Mode::DecoderExpand => lanes = [None, lanes[0]],
                _ => {}
            }
        }
        lanes
    }

    /// For an overlapping Program copy, count backwards from the next
    /// destination to the most recent store of the sampled word. A distance
    /// of one lap means the read precedes this iteration's own overwrite.
    fn reads_skipped_word(&self, target: &DmaTarget, iteration: u32, skip: u32) -> bool {
        if skip == 0 || target.block != Some(PROGRAM) || !self.transfer.mode.uses_memory_source() {
            return false;
        }
        let capacity = target.capacity() as u64;
        let source = (u64::from(self.program / 2) + u64::from(iteration)) % capacity;
        let next = (target.offset / 2) as u64;
        let distance = (next + capacity - 1 - source) % capacity + 1;
        let width = self.transfer.mode.stores() as u64;
        distance <= u64::from(iteration) * width && distance > u64::from(iteration - skip) * width
    }

    pub(in crate::ngcd) fn capture(self, memory: &Memory, obs: &mut impl Observer, at: Time) {
        let Transfer {
            mut target,
            mode,
            count,
            address,
        } = self.transfer;
        let width = mode.stores();
        let skip = count.saturating_sub(u32::try_from(target.capacity() / width).unwrap());
        target.skip((skip as usize).wrapping_mul(width));
        let mut skipped = u64::from(skip) * width as u64;
        let mut logical =
            (address & !1).wrapping_add(skip.wrapping_mul(2 * u32::try_from(width).unwrap()));
        for iteration in skip..count {
            // All output strobes of an expansion use one source sample.
            // Keep them under one key even when they overwrite that source.
            let source_lost = self.reads_skipped_word(&target, iteration, skip);
            let mut output = Output::new(at, logical, iteration);
            for beat in 0..width {
                let (store, index, bytes) = target.committed(memory);
                output.append(store, index as u64, bytes, self.lanes(iteration, beat));
                target.skip(1);
                logical = logical.wrapping_add(2);
            }
            obs.ngcd_dma(
                &output.rows[..output.len],
                &output.sources[..output.len],
                skipped,
                source_lost,
            );
            skipped = 0;
        }
    }
}

// At most four address words or two expanded words split into bytes.
struct Output {
    rows: [EvidenceRecord; 4],
    sources: [Option<(PhysicalSpan, u64)>; 4],
    len: usize,
    byte: u32,
}

impl Output {
    fn new(at: Time, logical: u32, ordinal: u32) -> Self {
        let row = EvidenceRecord {
            part: EvidencePart {
                event: EvidenceKey {
                    producer: ProducerId(2),
                    at,
                    ordinal,
                },
                byte: 0,
            },
            logical: u64::from(logical),
            kind: EvidenceKind::Cycle {
                kind: CycleKind::Write,
                role: CycleRole::Data,
                status: CycleStatus::Ok,
            },
            backing: EvidenceBacking::Unknown,
            size: Size::Byte,
            data: 0,
        };
        Self {
            rows: [row; 4],
            sources: [None; 4],
            len: 0,
            byte: 0,
        }
    }

    fn append(&mut self, store: Store, start: u64, bytes: &[u8], lanes: [Option<Byte>; 2]) {
        let mut part = |lane: u32, offset: u64, size: Size, data: u32, source: Option<Byte>| {
            let row = &mut self.rows[self.len];
            row.part.byte = self.byte + lane;
            row.size = size;
            row.data = data;
            row.backing = EvidenceBacking::Physical(PhysicalSpan {
                store: store.cycle_store(),
                start: offset,
                end: offset + size as u64,
            });
            self.sources[self.len] = source.map(|b| b.range(size));
            self.len += 1;
        };
        let linear = match lanes {
            [None, None] => true,
            [Some(a), Some(b)] => a.offset + 1 == b.offset,
            _ => false,
        };
        match bytes {
            [lo] => part(1, start, Size::Byte, u32::from(*lo), lanes[1]),
            [hi, lo] if linear => part(
                0,
                start,
                Size::Word,
                u32::from(u16::from_le_bytes([*hi, *lo])),
                lanes[0],
            ),
            [hi, lo] => {
                part(0, start, Size::Byte, u32::from(*hi), lanes[0]);
                part(1, start + 1, Size::Byte, u32::from(*lo), lanes[1]);
            }
            _ => unreachable!("DMA width"),
        }
        self.byte += 2;
    }
}
