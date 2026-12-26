// SPDX-License-Identifier: MPL-2.0
use std::sync::atomic::{
    AtomicU32, AtomicU64, AtomicUsize,
    Ordering::{Relaxed, SeqCst},
};

use super::StereoFrame;

const MODE_MASK: u64 = 3;
pub(super) const QUIET: u64 = 0;
pub(super) const PRIMING: u64 = 1;
pub(super) const PLAYING: u64 = 2;
// Play queued samples out after a user pause, without counting silence as underrun.
pub(super) const DRAINING: u64 = 3;

pub(super) struct Ring {
    samples: Box<[AtomicU32]>,
    read: AtomicU64,
    write: AtomicU64,
    floor: AtomicU64,
    gate: AtomicU64,
    /// Queued frames at which playback resumes after a shortage. Zero
    /// resumes at once.
    pub(super) resume: AtomicU64,
    /// Most recent callback size for devices without a reported buffer.
    pub(super) pull_frames: AtomicUsize,
    pub(super) underruns: AtomicU64,
    pub(super) volume: AtomicU32,
}

impl Ring {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            samples: (0..capacity).map(|_| AtomicU32::new(0)).collect(),
            read: AtomicU64::new(0),
            write: AtomicU64::new(0),
            floor: AtomicU64::new(0),
            gate: AtomicU64::new(QUIET),
            resume: AtomicU64::new(0),
            pull_frames: AtomicUsize::new(0),
            underruns: AtomicU64::new(0),
            volume: AtomicU32::new(100),
        }
    }

    pub(super) fn gate(&self) -> u64 {
        self.gate.load(SeqCst)
    }

    pub(super) const fn mode(gate: u64) -> u64 {
        gate & MODE_MASK
    }

    pub(super) const fn epoch(gate: u64) -> u64 {
        gate & !MODE_MASK
    }

    pub(super) const fn next_epoch(gate: u64) -> u64 {
        (gate | MODE_MASK).wrapping_add(1)
    }

    pub(super) fn flush(&self, mode: u64) {
        // Invalidate any in-flight pull before releasing its slots for reuse.
        let epoch = Self::next_epoch(self.gate());
        self.gate.store(epoch | QUIET, SeqCst);
        self.floor.store(self.write.load(SeqCst), SeqCst);
        if mode == PRIMING {
            self.gate.store(epoch | PRIMING, SeqCst);
        }
    }

    pub(super) fn set_mode(&self, mode: u64) {
        self.gate.store(Self::epoch(self.gate()) | mode, SeqCst);
    }

    pub(super) fn unmute(&self) {
        self.set_mode(PLAYING);
    }

    fn head(&self) -> u64 {
        self.read.load(SeqCst).max(self.floor.load(SeqCst))
    }

    pub(super) fn frames_delivered(&self) -> u64 {
        self.head().saturating_sub(self.floor.load(SeqCst))
    }

    pub(super) fn observed_fill(&self) -> usize {
        usize::try_from(self.write.load(SeqCst).saturating_sub(self.head()))
            .unwrap_or(self.samples.len())
            .min(self.samples.len())
    }

    /// Whether the queue holds enough to resume playback after a shortage.
    pub(super) fn resumable(&self) -> bool {
        self.write.load(SeqCst).saturating_sub(self.head()) >= self.resume.load(Relaxed)
    }

    pub(super) fn fill(&self) -> usize {
        usize::try_from(self.write.load(SeqCst) - self.head()).unwrap()
    }

    pub(super) fn discard_pending(&self) {
        self.read.store(self.write.load(SeqCst), SeqCst);
    }

    pub(super) fn writer(&self) -> Writer<'_> {
        Writer {
            ring: self,
            next: self.write.load(SeqCst),
            end: self.head() + self.samples.len() as u64,
        }
    }

    pub(super) fn pop(&self, gate: u64, output: &mut [StereoFrame]) -> usize {
        let start = self.head();
        let write = self.write.load(SeqCst);
        if Self::epoch(self.gate()) != Self::epoch(gate) {
            return 0;
        }
        let count = output.len().min(usize::try_from(write - start).unwrap());
        for (index, frame) in output[..count].iter_mut().enumerate() {
            let bytes = self.slot(start + index as u64).load(Relaxed).to_ne_bytes();
            *frame = [
                i16::from_ne_bytes([bytes[0], bytes[1]]),
                i16::from_ne_bytes([bytes[2], bytes[3]]),
            ];
        }
        // A stale pull can commit its old cursor, but can never lower the
        // discard floor. Atomic slots allow reuse while it reads.
        self.read.store(start + count as u64, SeqCst);
        count
    }

    fn slot(&self, index: u64) -> &AtomicU32 {
        &self.samples[usize::try_from(index % self.samples.len() as u64).unwrap()]
    }
}

pub(super) struct Writer<'a> {
    ring: &'a Ring,
    next: u64,
    end: u64,
}

impl Writer<'_> {
    pub(super) fn push(&mut self, [left, right]: StereoFrame) -> bool {
        if self.next == self.end {
            return false;
        }
        let [a, b] = left.to_ne_bytes();
        let [c, d] = right.to_ne_bytes();
        self.ring
            .slot(self.next)
            .store(u32::from_ne_bytes([a, b, c, d]), Relaxed);
        self.next += 1;
        true
    }
}

impl Drop for Writer<'_> {
    fn drop(&mut self) {
        self.ring.write.store(self.next, SeqCst);
    }
}
