// SPDX-License-Identifier: MPL-2.0
//! Packet time stamps at the picture selection boundary. See notes 10–11.

use top_mpeg1::{Reference, Sequence, Skip, Step, Video};

use crate::{Host, ReferenceClock, clock::PERIOD};

// All MPEG-1 picture periods are integral in quarters of a 90 kHz tick.
const QUARTERS: u64 = 4;
const TIME_BASE: u64 = 90_000 * QUARTERS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    start: u64,
    end: u64,
    quarters: u64,
}

/// One elementary stream's decode timeline, starting at byte zero.
/// `N` bounds outstanding stamps in the model (U-3750). Start a fresh
/// timeline when resetting the stream's byte offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PacketTiming<const N: usize> {
    next_offset: u64,
    stamps: [Option<Stamp>; N],
    predicted: Option<u64>,
}

impl<const N: usize> Default for PacketTiming<N> {
    fn default() -> Self {
        Self {
            next_offset: 0,
            stamps: [None; N],
            predicted: None,
        }
    }
}

impl<const N: usize> PacketTiming<N> {
    /// Describe each video packet in stream order, before decoding its
    /// payload. Count only the elementary bytes delivered to the decoder.
    /// Supply the selected 33-bit decode target in MPEG ticks, or `None`
    /// for an unstamped packet. Argument unpacking is separate (U-3750).
    ///
    /// Returns false without advancing if the byte offset would overflow
    /// or no slot is free. Empty and unstamped packets need no slot.
    #[must_use]
    pub fn new_packet(&mut self, bytes: u16, target: Option<u64>) -> bool {
        let Some(end) = self.next_offset.checked_add(u64::from(bytes)) else {
            return false;
        };
        if let Some(ticks) = target.filter(|_| bytes != 0) {
            let Some(slot) = self.stamps.iter_mut().find(|slot| slot.is_none()) else {
                return false;
            };
            *slot = Some(Stamp {
                start: self.next_offset,
                end,
                quarters: (ticks % PERIOD) * QUARTERS,
            });
        }
        self.next_offset = end;
        true
    }

    fn target(&self, offset: u64) -> Option<u64> {
        self.stamps
            .iter()
            .flatten()
            .find(|stamp| (stamp.start..stamp.end).contains(&offset))
            .map(|stamp| stamp.quarters)
            .or(self.predicted)
    }

    fn advance(&mut self, step: Step, video: &Video) {
        // A rejected picture can bypass the selection callback. Its start
        // still owns the packet stamp. A rejected sequence header does not.
        let picture = match step {
            Step::Picture { decoded, .. } => Some(decoded.stream_offset),
            Step::Deferred { .. }
            | Step::NeedInput
            | Step::Sequence
            | Step::Flush
            | Step::Skipped {
                reason: Skip::UnsupportedSize | Skip::TooLarge,
                ..
            } => None,
            Step::Skipped { stream_offset, .. } => Some(stream_offset),
            Step::End => {
                self.predicted = None;
                None
            }
        };
        if let Some(offset) = picture {
            let rate = video.sequence().and_then(Sequence::picture_rate);
            self.predicted = self.target(offset).zip(rate).map(|(target, (num, den))| {
                let duration = TIME_BASE * u64::from(den) / u64::from(num);
                (target + duration) % (PERIOD * QUARTERS)
            });
        }
        // Retire packets with no picture start as soon as the decoder
        // passes their last byte, even while looking for more input.
        for slot in &mut self.stamps {
            if slot.is_some_and(|stamp| {
                stamp.end <= video.stream_offset()
                    || picture.is_some_and(|start| start >= stamp.start)
            }) {
                *slot = None;
            }
        }
    }
}

impl<const N: usize> Host<N> {
    /// Like [`Self::decode_timed`], matching the first picture of each
    /// stamped packet and extrapolating in coded order (notes 10–11).
    /// Use the same timeline for every step, including retries. The caller
    /// advances the guest clock and registers packets with [`PacketTiming::new_packet`].
    #[must_use]
    pub fn decode_with_packets<const S: usize>(
        &mut self,
        video: &mut Video,
        nearest: Reference,
        enabled_events: u16,
        clock: &ReferenceClock,
        timing: &mut PacketTiming<S>,
    ) -> Step {
        let step = self.decode_timed(video, nearest, enabled_events, clock, |info| {
            timing.target(info.stream_offset).map(|t| t / QUARTERS)
        });
        timing.advance(step, video);
        step
    }
}
