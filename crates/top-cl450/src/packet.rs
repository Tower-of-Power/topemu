// SPDX-License-Identifier: MPL-2.0
//! Packet time stamps at dispatch and picture selection. See notes 10–11 and 13–14.

use top_mpeg1::{Reference, Sequence, Skip, Step, Video};

use crate::{Command, Host, HostError, ReferenceClock, clock::PERIOD};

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
    /// for an unstamped packet. For queued commands, use
    /// [`Host::dispatch_with_packets`] instead.
    ///
    /// Returns false without advancing if the byte offset would overflow
    /// or no slot is free. Empty and unstamped packets need no slot.
    #[must_use]
    pub fn new_packet(&mut self, bytes: u16, target: Option<u64>) -> bool {
        self.register(bytes, target, core::convert::identity)
            .is_ok()
    }

    pub(crate) fn register_command(
        &mut self,
        command: &Command,
        decode_target: impl FnOnce(u32) -> u64,
    ) -> Result<(), HostError> {
        let [_, bytes, high, middle, low, ..] = command.words;
        let pts = (high & 0x8000 != 0).then_some(
            (u32::from(high & 3) << 30)
                | (u32::from(middle & 0x7fff) << 15)
                | u32::from(low & 0x7fff),
        );
        self.register(bytes, pts, decode_target)
    }

    fn register<T>(
        &mut self,
        bytes: u16,
        stamp: Option<T>,
        decode_target: impl FnOnce(T) -> u64,
    ) -> Result<(), HostError> {
        let end = self
            .next_offset
            .checked_add(u64::from(bytes))
            .ok_or(HostError::PacketOffsetOverflow)?;
        if let Some(value) = stamp.filter(|_| bytes != 0) {
            let slot = self
                .stamps
                .iter_mut()
                .find(|slot| slot.is_none())
                .ok_or(HostError::PacketStampsFull)?;
            let ticks = decode_target(value);
            *slot = Some(Stamp {
                start: self.next_offset,
                end,
                quarters: (ticks % PERIOD) * QUARTERS,
            });
        }
        self.next_offset = end;
        Ok(())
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
    /// advances the guest clock and registers packets with
    /// [`Self::dispatch_with_packets`] or [`PacketTiming::new_packet`].
    #[must_use]
    pub fn decode_with_packets<const S: usize>(
        &mut self,
        video: &mut Video,
        nearest: Reference,
        clock: &ReferenceClock,
        timing: &mut PacketTiming<S>,
    ) -> Step {
        let step = self.decode_timed(video, nearest, clock, |info| {
            timing.target(info.stream_offset).map(|t| t / QUARTERS)
        });
        timing.advance(step, video);
        step
    }
}

#[test]
fn packet_offset_overflow_keeps_the_command_and_does_not_select_a_stamp() {
    let mut host = Host::<1>::after_load([0; 16], 5, 0).unwrap();
    host.program_ready();
    host.write(0x88, 0).unwrap();
    for word in [0x0408, 2, 0x8000, 0, 1] {
        host.write(0x8c, word).unwrap();
    }
    host.write(0x56, 1).unwrap();
    assert_eq!(host.accept(), Ok(crate::Acceptance::Queued));
    let mut timing = PacketTiming::<1> {
        next_offset: u64::MAX - 1,
        ..PacketTiming::default()
    };
    let before = timing.clone();
    assert_eq!(
        host.dispatch_with_packets(crate::Service::Idle, &mut timing, |_| panic!("overflow")),
        Err(HostError::PacketOffsetOverflow)
    );
    assert_eq!(timing, before);
    assert!(timing.new_packet(1, None));
    assert_eq!(timing.next_offset, u64::MAX);
    assert_eq!(host.dispatch(crate::Service::Idle).unwrap().words[1], 2);
}
