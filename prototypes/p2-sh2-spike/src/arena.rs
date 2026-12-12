// SPDX-License-Identifier: MPL-2.0

pub const BLOCK_BYTES: usize = 1504 * 1024;
pub const SCALAR_BYTES: usize = 72 * 1024;
#[cfg(test)]
const STATE_BYTES: usize = BLOCK_BYTES + SCALAR_BYTES;

struct Slot {
    blocks: Vec<u8>,
    scalars: Vec<u8>,
    synced: u64,
}

pub struct Arena<const PAGE: usize> {
    blocks: Vec<u8>,
    scalars: Vec<u8>,
    stamps: Vec<u64>,
    // A single in-process lineage. A slot begins invalid (synced == 0).
    epoch: u64,
    slots: Vec<Slot>,
}

impl<const PAGE: usize> Arena<PAGE> {
    pub fn new(slots: usize) -> Self {
        Self {
            blocks: vec![0; BLOCK_BYTES],
            scalars: vec![0; SCALAR_BYTES],
            stamps: vec![0; BLOCK_BYTES / PAGE],
            epoch: 1,
            slots: (0..slots)
                .map(|_| Slot {
                    blocks: vec![0; BLOCK_BYTES],
                    scalars: vec![0; SCALAR_BYTES],
                    synced: 0,
                })
                .collect(),
        }
    }

    pub fn write_scalar(&mut self, frame: usize) {
        self.scalars[0] = frame as u8;
    }

    pub fn write<const STAMP: bool>(&mut self, offset: usize, len: usize, value: u8) {
        self.blocks[offset..offset + len].fill(value);
        if STAMP {
            self.stamps[offset / PAGE..=(offset + len - 1) / PAGE].fill(self.epoch);
        }
    }

    pub fn save(&mut self, id: usize, full: bool) -> usize {
        let slot = &mut self.slots[id];
        slot.scalars.copy_from_slice(&self.scalars);
        let copied = if full || slot.synced == 0 {
            slot.blocks.copy_from_slice(&self.blocks);
            BLOCK_BYTES
        } else {
            copy_dirty::<PAGE>(&self.blocks, &mut slot.blocks, &self.stamps, slot.synced)
        };
        self.epoch = self.epoch.checked_add(1).expect("benchmark epoch");
        slot.synced = self.epoch;
        copied + SCALAR_BYTES
    }

    pub fn load(&mut self, id: usize, full: bool) -> usize {
        let slot = &mut self.slots[id];
        assert_ne!(slot.synced, 0, "load before initial save");
        self.epoch = self.epoch.checked_add(1).expect("benchmark epoch");
        let copied = if full {
            self.blocks.copy_from_slice(&slot.blocks);
            self.stamps.fill(self.epoch);
            BLOCK_BYTES
        } else {
            let mut copied = 0;
            for ((from, to), stamp) in slot
                .blocks
                .as_chunks::<PAGE>()
                .0
                .iter()
                .zip(self.blocks.as_chunks_mut::<PAGE>().0)
                .zip(&mut self.stamps)
            {
                if *stamp >= slot.synced {
                    to.copy_from_slice(from);
                    *stamp = self.epoch;
                    copied += PAGE;
                }
            }
            copied
        };
        self.scalars.copy_from_slice(&slot.scalars);
        self.epoch = self.epoch.checked_add(1).expect("benchmark epoch");
        slot.synced = self.epoch;
        copied + SCALAR_BYTES
    }
}

fn copy_dirty<const PAGE: usize>(src: &[u8], dst: &mut [u8], stamps: &[u64], synced: u64) -> usize {
    let mut copied = 0;
    for ((from, to), &stamp) in src
        .as_chunks::<PAGE>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<PAGE>().0)
        .zip(stamps)
    {
        if stamp >= synced {
            to.copy_from_slice(from);
            copied += PAGE;
        }
    }
    copied
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check<const PAGE: usize>() {
        let mut arena = Arena::<PAGE>::new(2);
        assert_eq!(arena.save(0, false), STATE_BYTES);
        arena.write::<true>(PAGE - 1, 2, 0x42);
        arena.write_scalar(6);
        assert_eq!(arena.save(1, false), STATE_BYTES);
        assert_eq!(arena.load(0, false), SCALAR_BYTES + 2 * PAGE);
        assert_eq!(arena.blocks[PAGE - 1..=PAGE], [0, 0]);
        assert_eq!(arena.scalars[0], 0);
        // Restoring slot 0 dirties pages relative to slot 1.
        assert_eq!(arena.load(1, false), SCALAR_BYTES + 2 * PAGE);
        assert_eq!(arena.blocks[PAGE - 1..=PAGE], [0x42, 0x42]);
        assert_eq!(arena.scalars[0], 6);
        assert_eq!(arena.save(1, false), SCALAR_BYTES);
    }

    #[test]
    fn restore_restamps_for_other_consumers() {
        check::<1024>();
        check::<4096>();
    }
}
