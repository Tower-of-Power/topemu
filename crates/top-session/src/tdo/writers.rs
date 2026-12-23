// SPDX-License-Identifier: MPL-2.0
//! The last writer of each RAM byte of the playing session.
//!
//! The machine reports the writes of every master that reaches DRAM or VRAM:
//! the ARM60, the CEL engine and the audio, player bus and expansion bus DMA.
//! Host edits, cheats and freezes are in the log too, as the debugger.
//!
//! The coverage starts again when the machine moves in a way that the log did
//! not see, such as a state load or a rewind. Prediction never reaches it.
//!
//! One entry stands for each byte, so the entry is packed: the log of all RAM
//! takes 48 MiB, and only while it is on.

use alloc::{boxed::Box, vec};

use top_core::tdo::{
    DRAM_LEN, VRAM_LEN,
    debug::{RamBlock, RamWrite, RamWriter},
};
use top_host_api::{AppliedWrite, LastWriter, SourceId, Time, WriterOrigin};

use super::debug::{ARM60, AUDIO_DMA, CEL, PLAYER_BUS_DMA, XBUS_DMA};

#[derive(Clone, Copy)]
enum By {
    Nobody,
    /// An ARM60 store whose instruction started before the debugger looked.
    Arm,
    ArmAt,
    Cel,
    AudioDma,
    PlayerBusDma,
    XbusDma,
    Host,
}

#[derive(Clone, Copy)]
struct Entry {
    at: u64,
    pc: u32,
    by: By,
    lanes: u8,
    value: u8,
}

const NOBODY: Entry = Entry {
    at: 0,
    pc: 0,
    by: By::Nobody,
    lanes: 0,
    value: 0,
};

pub(super) struct Writers {
    /// Start of the unbroken coverage. `None` until the next observed run.
    from: Option<Time>,
    dram: Box<[Entry]>,
    vram: Box<[Entry]>,
}

impl Writers {
    pub(super) fn new() -> Self {
        Self {
            from: None,
            dram: vec![NOBODY; DRAM_LEN].into(),
            vram: vec![NOBODY; VRAM_LEN].into(),
        }
    }

    /// The machine goes on, or went on, without the log.
    pub(super) fn interrupt(&mut self) {
        if self.from.take().is_some() {
            self.dram.fill(NOBODY);
            self.vram.fill(NOBODY);
        }
    }

    /// The log sees all writes from `cut` on, if it did not already.
    pub(super) fn cover(&mut self, cut: Time) {
        self.from.get_or_insert(cut);
    }

    pub(super) fn record(&mut self, write: &RamWrite) {
        let by = match (write.writer, write.pc) {
            (RamWriter::Arm, Some(_)) => By::ArmAt,
            (RamWriter::Arm, None) => By::Arm,
            (RamWriter::Cel, _) => By::Cel,
            (RamWriter::AudioDma, _) => By::AudioDma,
            (RamWriter::PlayerBusDma, _) => By::PlayerBusDma,
            (RamWriter::XbusDma, _) => By::XbusDma,
        };
        let ram = self.block(write.block);
        for (index, value) in write.bytes.into_iter().enumerate() {
            if write.lanes & (1 << index) != 0
                && let Some(entry) = ram.get_mut(write.offset as usize + index)
            {
                *entry = Entry {
                    at: write.at,
                    pc: write.pc.unwrap_or_default(),
                    by,
                    lanes: write.lanes,
                    value,
                };
            }
        }
    }

    /// Record bytes that the host put in RAM at `cut`.
    pub(super) fn record_host(&mut self, block: RamBlock, offset: u32, bytes: &[u8], cut: Time) {
        self.cover(cut);
        let entries = self.block(block).iter_mut().skip(offset as usize);
        for (entry, value) in entries.zip(bytes) {
            *entry = Entry {
                at: cut.edge,
                pc: 0,
                by: By::Host,
                lanes: 1,
                value: *value,
            };
        }
    }

    /// The last writer of a byte, or `None` outside the block.
    pub(super) fn last(&self, block: RamBlock, offset: u32, cut: Time) -> Option<LastWriter> {
        let ram = match block {
            RamBlock::Dram => &self.dram,
            RamBlock::Vram => &self.vram,
        };
        let entry = ram.get(offset as usize)?;
        let from = self.from.unwrap_or(cut);
        let dma = WriterOrigin::Dma { beat: entry.at };
        let (source, origin) = match entry.by {
            By::Nobody => return Some(LastWriter::UnknownBeforeCoverage { from, through: cut }),
            By::Arm => (ARM60, WriterOrigin::Unknown),
            By::ArmAt => (ARM60, WriterOrigin::Instruction { pc: entry.pc }),
            By::Cel => (CEL, dma),
            By::AudioDma => (AUDIO_DMA, dma),
            By::PlayerBusDma => (PLAYER_BUS_DMA, dma),
            By::XbusDma => (XBUS_DMA, dma),
            By::Host => (ARM60, WriterOrigin::DebugMutation),
        };
        Some(covered(from, cut, source, origin, entry))
    }

    fn block(&mut self, block: RamBlock) -> &mut [Entry] {
        match block {
            RamBlock::Dram => &mut self.dram,
            RamBlock::Vram => &mut self.vram,
        }
    }
}

fn covered(
    from: Time,
    through: Time,
    source: SourceId,
    origin: WriterOrigin,
    entry: &Entry,
) -> LastWriter {
    LastWriter::Covered {
        from,
        through,
        write: AppliedWrite {
            origin,
            source,
            lanes: entry.lanes,
            value: u64::from(entry.value),
            at: Time::tdo(entry.at),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(writer: RamWriter, pc: Option<u32>, offset: u32, lanes: u8) -> RamWrite {
        RamWrite {
            writer,
            pc,
            block: RamBlock::Vram,
            offset,
            bytes: [1, 2, 3, 4],
            lanes,
            at: 50,
        }
    }

    fn origin(log: &Writers, offset: u32) -> Option<(SourceId, WriterOrigin, u64)> {
        match log.last(RamBlock::Vram, offset, Time::tdo(90)).unwrap() {
            LastWriter::Covered { write, .. } => Some((write.source, write.origin, write.value)),
            LastWriter::UnknownBeforeCoverage { .. } => None,
        }
    }

    #[test]
    fn each_byte_keeps_the_write_that_reached_it_last() {
        let mut log = Writers::new();
        log.cover(Time::tdo(10));
        log.record(&write(RamWriter::Arm, Some(0x100), 8, 0b1111));
        log.record(&write(RamWriter::Cel, None, 10, 0b0011));
        log.record(&write(RamWriter::XbusDma, None, 12, 0b0100));
        let arm = WriterOrigin::Instruction { pc: 0x100 };
        let dma = WriterOrigin::Dma { beat: 50 };
        assert_eq!(origin(&log, 9), Some((ARM60, arm, 2)));
        assert_eq!(origin(&log, 10), Some((CEL, dma, 1)));
        assert_eq!(origin(&log, 11), Some((CEL, dma, 2)));
        assert_eq!(origin(&log, 12), None);
        assert_eq!(origin(&log, 14), Some((XBUS_DMA, dma, 3)));
        assert!(
            log.last(
                RamBlock::Vram,
                u32::try_from(VRAM_LEN).unwrap(),
                Time::tdo(90)
            )
            .is_none()
        );

        log.record_host(RamBlock::Vram, 9, &[7], Time::tdo(60));
        assert_eq!(
            origin(&log, 9),
            Some((ARM60, WriterOrigin::DebugMutation, 7))
        );

        log.interrupt();
        log.cover(Time::tdo(80));
        assert_eq!(
            log.last(RamBlock::Vram, 9, Time::tdo(90)),
            Some(LastWriter::UnknownBeforeCoverage {
                from: Time::tdo(80),
                through: Time::tdo(90),
            })
        );
    }
}
