// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use sha2::{Digest, Sha256};
use top_core::jag::SaveImage;
use top_host_api::ExecutionPhase;

use crate::WriteAck;

/// The device owns its working copy. A writer only sees a snapshot after
/// the session confirms a completed field, and submits it against the durable
/// generation observed when that store opened (ADR-0035).
pub(super) struct Journal {
    pub initial_digest: [u8; 32],
    /// The image that the machine started with.
    pub initial: Vec<u8>,
    generation: u64,
    confirmed: Vec<u8>,
    durable: Vec<u8>,
    detached: bool,
    pending: Option<(u64, Vec<u8>)>,
}

impl Journal {
    pub fn new(image: SaveImage<'_>) -> Self {
        Self {
            initial_digest: Sha256::digest(image.bytes).into(),
            initial: image.bytes.to_vec(),
            generation: image.generation,
            confirmed: image.bytes.to_vec(),
            durable: image.bytes.to_vec(),
            detached: false,
            pending: None,
        }
    }

    pub fn completed(&mut self, phase: ExecutionPhase, image: SaveImage<'_>) {
        if phase != ExecutionPhase::Retained || self.detached || self.generation == image.generation
        {
            return;
        }
        self.generation = image.generation;
        self.confirmed.copy_from_slice(image.bytes);
    }

    pub fn restored(&mut self, image: SaveImage<'_>) {
        self.detached |= self.generation != image.generation || self.confirmed != image.bytes;
    }

    pub const fn is_detached(&self) -> bool {
        self.detached
    }

    pub fn detach(&mut self) {
        self.detached = true;
    }

    pub fn offer(&mut self) -> Option<SaveImage<'_>> {
        if self.detached {
            return None;
        }
        if self.pending.is_none() && self.confirmed != self.durable {
            self.pending = Some((self.generation, self.confirmed.clone()));
        }
        let (generation, bytes) = self.pending.as_ref()?;
        Some(SaveImage {
            generation: *generation,
            bytes,
        })
    }

    pub fn acknowledge(&mut self, generation: u64, ack: WriteAck) {
        if let Some((_, bytes)) = self.pending.take_if(|(id, _)| *id == generation)
            && ack == WriteAck::Complete
        {
            self.durable = bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ExecutionPhase::{Replay, Retained, Speculative};

    struct Fake {
        cells: [u8; 2],
        generation: u64,
    }

    impl Fake {
        fn set(&mut self, cells: [u8; 2]) {
            self.generation += 1;
            self.cells = cells;
        }

        fn image(&self) -> SaveImage<'_> {
            SaveImage {
                generation: self.generation,
                bytes: &self.cells,
            }
        }
    }

    #[test]
    fn only_a_confirmed_generation_is_offered_and_acknowledged() {
        let mut device = Fake {
            cells: [0xff; 2],
            generation: 0,
        };
        let mut journal = Journal::new(device.image());
        device.set([1, 2]);
        journal.completed(Speculative, device.image());
        journal.completed(Replay, device.image());
        assert!(journal.offer().is_none());

        // Restore the retained prefix before continuing on its timeline.
        device.cells = [0xff; 2];
        device.generation = 0;
        journal.restored(device.image());
        device.set([3, 4]);
        journal.completed(Retained, device.image());
        let offered = journal.offer().unwrap();
        assert_eq!((offered.generation, offered.bytes), (1, &[3, 4][..]));
        journal.acknowledge(0, WriteAck::Complete);
        assert!(journal.offer().is_some());
        journal.acknowledge(1, WriteAck::Complete);
        assert!(journal.offer().is_none());

        // Both a stale generation and a divergent image are private restores.
        for (generation, cells) in [(0, [3, 4]), (1, [9, 9])] {
            let mut writer = Journal::new(device.image());
            writer.restored(Fake { cells, generation }.image());
            device.set([5, 6]);
            writer.completed(Retained, device.image());
            assert!(writer.offer().is_none());
        }
    }
}
