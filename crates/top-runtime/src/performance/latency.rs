// SPDX-License-Identifier: MPL-2.0
//! Input latency: from the event queue to the swap that shows the field.
//!
//! Host-only bookkeeping. The numbers travel beside a picture and never reach
//! a session, its state or its digests, so emulated output does not depend on
//! whether anything is measured. No key or button value is kept.
//!
//! 1. The shell numbers each change of a game control as it reads it from the
//!    event queue, and each publication of the controls
//!    (`InputStamp`).
//! 2. The driver notes the first field that latched the newest change
//!    (`InputTrace`) and attaches it to that field's picture.
//! 3. The receiver keeps a change only on the first picture that can show it.
//!    An overtaken picture hands its change to the picture that replaced it.
//! 4. The shell adds its own times and makes the [`Latency`] row.
//!
//! Only the newest change of a publication is followed. Sticks, pointer
//! devices and captured keyboards are not numbered.
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, time::Duration};

use crate::input::InputStamp;

/// The newest control change that a field latched.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LatchedChange {
    pub sequence: u64,
    pub dequeued: Duration,
    pub published: Duration,
    /// The first field poll that latched it.
    pub latched: Duration,
    /// The field before that one latched after the change was read and
    /// before it was published.
    pub missed_latch: bool,
    /// Absent if the dequeue predates the bounded latch history.
    pub missed_latches: Option<usize>,
}

/// The input behind one picture, on the runtime's host clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldInput {
    pub publication: u64,
    pub published: Option<Duration>,
    /// When this picture's field latched its input.
    pub latched: Duration,
    pub posted: Option<Duration>,
    /// When the shell took the picture from the mailbox.
    pub taken: Option<Duration>,
    pub change: Option<LatchedChange>,
}

impl FieldInput {
    /// The intervals up to a swap that was submitted and returned at these
    /// times.
    #[must_use]
    pub fn latency(&self, submitted: Option<Duration>, returned: Duration) -> Latency {
        let ns = |time: Duration| u64::try_from(time.as_nanos()).ok();
        let change = self.change.as_ref();
        Latency {
            input_publication: Some(self.publication),
            input_published_ns: self.published.and_then(ns),
            field_latched_ns: ns(self.latched),
            mailbox_posted_ns: self.posted.and_then(ns),
            mailbox_taken_ns: self.taken.and_then(ns),
            input_change: change.map(|c| c.sequence),
            change_dequeued_ns: change.and_then(|c| ns(c.dequeued)),
            change_published_ns: change.and_then(|c| ns(c.published)),
            change_latched_ns: change.and_then(|c| ns(c.latched)),
            missed_latch: change.map(|c| c.missed_latch),
            missed_latches: change.and_then(|c| c.missed_latches),
            ..Latency::default()
        }
        .intervals(submitted.and_then(ns), ns(returned))
    }
}

/// One presented picture's input latency. Absent values are unknown or do not
/// apply: the `dequeue` ones exist only on the first picture that shows a
/// change, and none on a redraw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Latency {
    pub input_publication: Option<u64>,
    pub input_change: Option<u64>,
    pub input_published_ns: Option<u64>,
    pub field_latched_ns: Option<u64>,
    pub mailbox_posted_ns: Option<u64>,
    pub mailbox_taken_ns: Option<u64>,
    pub change_dequeued_ns: Option<u64>,
    pub change_published_ns: Option<u64>,
    pub change_latched_ns: Option<u64>,
    /// Age of the controls sampled by this picture, including idle pumps.
    pub publish_to_return_ms: Option<f64>,
    pub missed_latches: Option<usize>,
    pub dequeue_to_publish_ms: Option<f64>,
    pub dequeue_to_latch_ms: Option<f64>,
    /// To the return of the present call, not to scanout.
    pub dequeue_to_return_ms: Option<f64>,
    pub missed_latch: Option<bool>,
    pub latch_to_post_ms: Option<f64>,
    pub post_to_take_ms: Option<f64>,
    pub latch_to_submit_ms: Option<f64>,
}

impl Latency {
    /// Prefer the original clock readings. Interval-only v1 rows keep
    /// their values. A backwards pair is unavailable, never a zero sample.
    pub(super) fn intervals(mut self, submitted: Option<u64>, returned: Option<u64>) -> Self {
        let elapsed = |from: Option<u64>, to: Option<u64>, legacy| {
            let Some((from, to)) = from.zip(to) else {
                return legacy;
            };
            to.checked_sub(from)
                .map(|ns| Duration::from_nanos(ns).as_secs_f64() * 1000.)
        };
        let read = self.change_dequeued_ns;
        self.dequeue_to_publish_ms =
            elapsed(read, self.change_published_ns, self.dequeue_to_publish_ms);
        self.dequeue_to_latch_ms = elapsed(read, self.change_latched_ns, self.dequeue_to_latch_ms);
        self.dequeue_to_return_ms = elapsed(read, returned, self.dequeue_to_return_ms);
        self.publish_to_return_ms =
            elapsed(self.input_published_ns, returned, self.publish_to_return_ms);
        self.latch_to_post_ms = elapsed(
            self.field_latched_ns,
            self.mailbox_posted_ns,
            self.latch_to_post_ms,
        );
        self.post_to_take_ms = elapsed(
            self.mailbox_posted_ns,
            self.mailbox_taken_ns,
            self.post_to_take_ms,
        );
        self.latch_to_submit_ms =
            elapsed(self.field_latched_ns, submitted, self.latch_to_submit_ms);
        self
    }
}

/// The driver's side: which field latched a change first.
#[derive(Default)]
pub(crate) struct InputTrace {
    /// Changes read before this belong to a pause or an older timeline.
    since: Duration,
    latches: VecDeque<Duration>,
    evicted: Option<Duration>,
    change: Option<LatchedChange>,
}

impl InputTrace {
    /// Playback was interrupted at `now`: nothing read earlier has a latency
    /// worth reporting.
    pub(crate) fn reset(&mut self, now: Duration) {
        *self = Self {
            since: now,
            ..Self::default()
        };
    }

    /// Record the latch of a field that started at `start`.
    pub(crate) fn latch(&mut self, start: Duration, stamp: InputStamp) -> FieldInput {
        // SDL reads the clock while holding the same lock as the controls.
        // Older providers only give a lower bound at field start.
        const HISTORY: usize = 64;
        let latched = stamp
            .sampled
            .unwrap_or_else(|| stamp.change.map_or(start, |c| start.max(c.published)));
        if stamp.change.is_none() {
            self.change = None;
        }
        if let Some(change) = stamp.change.filter(|change| {
            change.dequeued >= self.since
                && self
                    .change
                    .is_none_or(|last| last.sequence != change.sequence)
        }) {
            let missed = self
                .latches
                .iter()
                .rev()
                .take_while(|&&at| at >= change.dequeued)
                .filter(|&&at| at < change.published)
                .count();
            self.change = Some(LatchedChange {
                sequence: change.sequence,
                dequeued: change.dequeued,
                published: change.published,
                latched,
                missed_latch: missed != 0,
                missed_latches: self
                    .evicted
                    .is_none_or(|at| at < change.dequeued)
                    .then_some(missed),
            });
        }
        if self.latches.len() == HISTORY {
            self.evicted = self.latches.pop_front();
        }
        self.latches.push_back(latched);
        FieldInput {
            publication: stamp.publication,
            published: stamp.published,
            latched,
            posted: None,
            taken: None,
            change: self.change,
        }
    }
}

/// The receiver's side: what the pictures taken so far have shown.
#[derive(Default)]
pub(crate) struct ShownInput(Option<Duration>);

impl ShownInput {
    /// Account for a picture the shell takes. `None` when it shows no newer
    /// field than the last one. The change stays only if no earlier picture
    /// could show it.
    pub(crate) fn take(&mut self, mut input: FieldInput) -> Option<FieldInput> {
        let shown = self.0;
        if shown.is_some_and(|shown| input.latched <= shown) {
            return None;
        }
        self.0 = Some(input.latched);
        input.change = input
            .change
            .filter(|change| shown.is_none_or(|shown| change.latched > shown));
        Some(input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::InputChange;

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn stamp(publication: u64, sequence: u64, dequeued: u64, published: u64) -> InputStamp {
        InputStamp {
            publication,
            published: Some(ms(published)),
            sampled: None,
            change: Some(InputChange {
                sequence,
                dequeued: ms(dequeued),
                published: ms(published),
            }),
        }
    }

    #[test]
    fn a_change_is_reported_once_with_exact_intervals() {
        let (mut trace, mut shown) = (InputTrace::default(), ShownInput::default());
        let quiet = trace.latch(ms(0), InputStamp::default());
        assert_eq!(shown.take(quiet).unwrap().change, None);

        let mut first = trace.latch(ms(16), stamp(2, 1, 10, 12));
        first.posted = Some(ms(19));
        first.taken = Some(ms(20));
        let first = shown.take(first).unwrap();
        assert_eq!(
            first.latency(Some(ms(23)), ms(32)),
            Latency {
                input_publication: Some(2),
                input_change: Some(1),
                input_published_ns: Some(12_000_000),
                field_latched_ns: Some(16_000_000),
                mailbox_posted_ns: Some(19_000_000),
                mailbox_taken_ns: Some(20_000_000),
                change_dequeued_ns: Some(10_000_000),
                change_published_ns: Some(12_000_000),
                change_latched_ns: Some(16_000_000),
                publish_to_return_ms: Some(20.),
                missed_latches: Some(0),
                dequeue_to_publish_ms: Some(2.),
                dequeue_to_latch_ms: Some(6.),
                dequeue_to_return_ms: Some(22.),
                missed_latch: Some(false),
                latch_to_post_ms: Some(3.),
                post_to_take_ms: Some(1.),
                latch_to_submit_ms: Some(7.),
            }
        );

        // The next field latches the same change: a new picture, no change.
        let second = shown
            .take(trace.latch(ms(32), stamp(3, 1, 10, 12)))
            .unwrap();
        let latency = second.latency(None, ms(50));
        assert_eq!(latency.input_publication, Some(3));
        assert_eq!(latency.dequeue_to_return_ms, None);
        assert_eq!(latency.latch_to_submit_ms, None, "unknown, not zero");
        // The same field shown again reports nothing.
        assert_eq!(shown.take(second), None);
    }

    #[test]
    fn an_overtaken_picture_hands_its_change_to_the_next_one() {
        let (mut trace, mut shown) = (InputTrace::default(), ShownInput::default());
        shown.take(trace.latch(ms(0), InputStamp::default()));
        let _overtaken = trace.latch(ms(16), stamp(2, 1, 10, 12));
        let taken = shown
            .take(trace.latch(ms(32), stamp(3, 1, 10, 12)))
            .unwrap();
        let change = taken.change.unwrap();
        assert_eq!(change.latched, ms(16), "latched by the overtaken field");
        assert_eq!(taken.latched, ms(32));
    }

    #[test]
    fn a_latch_between_the_read_and_the_publication_is_a_miss() {
        let mut trace = InputTrace::default();
        trace.latch(ms(16), InputStamp::default());
        let input = trace.latch(ms(32), stamp(2, 1, 15, 17));
        assert!(input.change.unwrap().missed_latch);
        let input = trace.latch(ms(48), stamp(3, 2, 33, 34));
        assert!(!input.change.unwrap().missed_latch);
    }

    #[test]
    fn latency_counts_only_latches_between_dequeue_and_publication() {
        let mut trace = InputTrace::default();
        for at in [1, 16, 32, 48] {
            trace.latch(ms(at), InputStamp::default());
        }
        let mut sample = stamp(9, 1, 12, 42);
        sample.published = Some(ms(49));
        sample.sampled = Some(ms(51));
        let input = trace.latch(ms(50), sample);
        let row = input.latency(Some(ms(52)), ms(60));
        assert_eq!(row.missed_latches, Some(2));
        assert_eq!(row.input_published_ns, Some(49_000_000));
        assert_eq!(row.change_published_ns, Some(42_000_000));
        assert_eq!(row.publish_to_return_ms, Some(11.));
        assert_eq!(row.dequeue_to_latch_ms, Some(39.));
        assert_eq!(row.latch_to_submit_ms, Some(1.));
        assert_eq!(row.dequeue_to_return_ms, Some(48.));
        assert_eq!(input.latency(Some(ms(49)), ms(60)).latch_to_submit_ms, None);
    }

    #[test]
    fn latency_marks_a_truncated_latch_history_unavailable() {
        let mut trace = InputTrace::default();
        for at in 0..100 {
            trace.latch(ms(at), InputStamp::default());
        }
        let input = trace.latch(ms(101), stamp(1, 1, 10, 100));
        let row = input.latency(None, ms(102));
        assert_eq!(row.missed_latch, Some(true));
        assert_eq!(row.missed_latches, None);
        assert_eq!(row.latch_to_submit_ms, None);
        assert_eq!(row.post_to_take_ms, None);
    }

    #[test]
    fn a_change_from_before_an_interruption_is_never_reported() {
        let mut trace = InputTrace::default();
        trace.latch(ms(16), stamp(1, 1, 10, 12));
        trace.reset(ms(5_000));
        for publication in 2..4 {
            let input = trace.latch(ms(5_000), stamp(publication, 2, 900, 901));
            assert_eq!(input.change, None);
        }
        let input = trace.latch(ms(5_016), stamp(4, 3, 5_001, 5_002));
        assert_eq!(input.change.unwrap().sequence, 3);
    }

    #[test]
    fn controls_published_after_the_start_was_read_never_go_backwards() {
        let mut trace = InputTrace::default();
        let input = trace.latch(ms(16), stamp(1, 1, 15, 17));
        assert_eq!(input.latched, ms(17));
        assert_eq!(input.change.unwrap().latched, ms(17));
    }
}
