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
use std::time::Duration;

use crate::input::InputStamp;

/// The newest control change that a field latched.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LatchedChange {
    pub sequence: u64,
    pub dequeued: Duration,
    pub published: Duration,
    /// The start of the first field that latched it.
    pub latched: Duration,
    /// The field before that one latched after the change was read and
    /// before it was published.
    pub missed_latch: bool,
}

/// The input behind one picture, on the runtime's host clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldInput {
    pub publication: u64,
    /// When this picture's field latched its input.
    pub latched: Duration,
    pub posted: Option<Duration>,
    /// When the shell took the picture; the shell fills it in.
    pub taken: Option<Duration>,
    pub change: Option<LatchedChange>,
}

impl FieldInput {
    /// The intervals up to a swap that was submitted and returned at these
    /// times.
    #[must_use]
    pub fn latency(&self, submitted: Option<Duration>, returned: Duration) -> Latency {
        let since = |from: Duration, to: Duration| to.saturating_sub(from).as_secs_f64() * 1000.;
        let change = self.change.as_ref();
        Latency {
            input_publication: Some(self.publication),
            input_change: change.map(|c| c.sequence),
            dequeue_to_publish_ms: change.map(|c| since(c.dequeued, c.published)),
            dequeue_to_latch_ms: change.map(|c| since(c.dequeued, c.latched)),
            dequeue_to_return_ms: change.map(|c| since(c.dequeued, returned)),
            missed_latch: change.map(|c| c.missed_latch),
            latch_to_post_ms: self.posted.map(|at| since(self.latched, at)),
            post_to_take_ms: self.posted.zip(self.taken).map(|(a, b)| since(a, b)),
            latch_to_submit_ms: submitted.map(|at| since(self.latched, at)),
        }
    }
}

/// One presented picture's input latency. Absent values are unknown or do not
/// apply: the `dequeue` ones exist only on the first picture that shows a
/// change, and none on a redraw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Latency {
    pub input_publication: Option<u64>,
    pub input_change: Option<u64>,
    pub dequeue_to_publish_ms: Option<f64>,
    pub dequeue_to_latch_ms: Option<f64>,
    /// To the return of the present call, not to scanout.
    pub dequeue_to_return_ms: Option<f64>,
    pub missed_latch: Option<bool>,
    pub latch_to_post_ms: Option<f64>,
    pub post_to_take_ms: Option<f64>,
    pub latch_to_submit_ms: Option<f64>,
}

/// The driver's side: which field latched a change first.
#[derive(Default)]
pub(crate) struct InputTrace {
    /// Changes read before this belong to a pause or an older timeline.
    since: Duration,
    last_latch: Option<Duration>,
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
        // The controls are sampled just after the start is read, so they can
        // have been published in between.
        let latched = stamp.change.map_or(start, |c| start.max(c.published));
        if let Some(change) = stamp.change.filter(|change| {
            change.dequeued >= self.since
                && self
                    .change
                    .is_none_or(|last| last.sequence != change.sequence)
        }) {
            self.change = Some(LatchedChange {
                sequence: change.sequence,
                dequeued: change.dequeued,
                published: change.published,
                latched,
                missed_latch: self.last_latch.is_some_and(|last| last >= change.dequeued),
            });
        }
        self.last_latch = Some(latched);
        FieldInput {
            publication: stamp.publication,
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
