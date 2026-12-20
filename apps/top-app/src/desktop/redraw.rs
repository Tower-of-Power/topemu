// SPDX-License-Identifier: MPL-2.0
//! Timer-paced redraw coalescing for high-rate pointer motion (issue #1014).

use std::time::Duration;
use top_ui::UiEvent;

/// Minimum interval between input-only (pointer and relative mouse motion)
/// repaints under timer pacing.
///
/// Bounding motion-only repaints near 60 Hz (`16 ms`) stops high-polling mice
/// (for example 1,000 Hz) from triggering a full UI layout and present on every
/// motion event without delaying SDL event pumping, adding a fixed sleep, or
/// busy-spinning.
pub(super) const INPUT_REDRAW_INTERVAL: Duration = Duration::from_millis(16);

/// Separates immediate repaint reasons from coalescable pointer motion so timer
/// pacing can cap input-only redraws while pumping SDL at full rate.
#[derive(Debug, Default)]
pub(super) struct RedrawCoalescer {
    immediate: bool,
    input_only: bool,
    last_paint: Option<Duration>,
}

impl RedrawCoalescer {
    #[must_use]
    pub(super) const fn new() -> Self {
        Self {
            immediate: false,
            input_only: false,
            last_paint: None,
        }
    }

    pub(super) fn request_immediate(&mut self) {
        self.immediate = true;
    }

    #[must_use]
    pub(super) const fn has_immediate(&self) -> bool {
        self.immediate
    }

    #[cfg(test)]
    #[must_use]
    pub(super) const fn has_pending(&self) -> bool {
        self.immediate || self.input_only
    }

    /// Classify and append `incoming` UI events into `pending`.
    ///
    /// Consecutive trailing `PointerMoved` and `MouseMoved` events are
    /// coalesced in place (keeping the latest pointer position and summing
    /// relative deltas) without ever reordering across any non-motion event.
    pub(super) fn push_ui_events(&mut self, pending: &mut Vec<UiEvent>, incoming: Vec<UiEvent>) {
        for event in incoming {
            match event {
                UiEvent::PointerMoved(pos) => {
                    self.input_only = true;
                    coalesce_pointer_moved(pending, pos);
                }
                UiEvent::MouseMoved(delta) => {
                    self.input_only = true;
                    coalesce_mouse_moved(pending, delta);
                }
                UiEvent::Key { .. }
                | UiEvent::MusicOctave(_)
                | UiEvent::PadKey { .. }
                | UiEvent::ModifiersChanged(_)
                | UiEvent::PointerButton { .. }
                | UiEvent::PointerGone
                | UiEvent::Scroll { .. }
                | UiEvent::Text(_)
                | UiEvent::Preedit { .. }
                | UiEvent::Commit(_)
                | UiEvent::Cancel
                | UiEvent::Copy
                | UiEvent::Cut
                | UiEvent::Paste(_)
                | UiEvent::Accessibility(_)
                | UiEvent::MediaKey(_)
                | UiEvent::PadAction(_) => {
                    self.immediate = true;
                    pending.push(event);
                }
            }
        }
    }

    #[must_use]
    #[allow(clippy::fn_params_excessive_bools)] // Independent pacing, ticket and UI deadline flags.
    pub(super) fn should_paint(
        &self,
        now: Duration,
        synced: bool,
        awaiting_field: bool,
        ticket_present: bool,
        deadline_due: bool,
    ) -> bool {
        if ticket_present {
            return true;
        }
        if awaiting_field {
            return false;
        }
        if self.immediate || deadline_due {
            return true;
        }
        if self.input_only {
            return synced
                || self
                    .last_paint
                    .is_none_or(|last| now.saturating_sub(last) >= INPUT_REDRAW_INTERVAL);
        }
        false
    }

    pub(super) fn mark_painted(&mut self, now: Duration) {
        self.immediate = false;
        self.input_only = false;
        self.last_paint = Some(now);
    }

    #[must_use]
    pub(super) fn next_input_deadline(&self, synced: bool) -> Option<Duration> {
        (!synced && self.input_only && !self.immediate).then(|| {
            let last = self.last_paint.unwrap_or(Duration::ZERO);
            last.saturating_add(INPUT_REDRAW_INTERVAL)
        })
    }

    /// Upper bound for the next pacing wait when the window is drawable and
    /// not waiting on a synchronized field ticket.
    #[must_use]
    pub(super) fn wait_cap(
        &self,
        now: Duration,
        synced: bool,
        redraw_in: Duration,
    ) -> Option<Duration> {
        if self.has_immediate() {
            return Some(Duration::ZERO);
        }
        let input_cap = self
            .next_input_deadline(synced)
            .map(|deadline| wait_timeout_cap(deadline.saturating_sub(now)));
        let redraw_cap = (!redraw_in.is_zero()).then(|| wait_timeout_cap(redraw_in));
        input_cap.into_iter().chain(redraw_cap).min()
    }
}

/// Convert a remaining deadline duration into an SDL-safe wait timeout cap.
///
/// An already-expired deadline (`Duration::ZERO`) stays zero so the caller
/// skips waiting and repaints immediately. Any non-zero sub-millisecond
/// remainder is lifted to `1 ms` because `SDL_WaitEventTimeout` takes integer
/// milliseconds and truncating `(0, 1 ms)` to `0` would spin until the
/// deadline passed.
#[must_use]
fn wait_timeout_cap(remaining: Duration) -> Duration {
    if remaining.is_zero() {
        Duration::ZERO
    } else {
        remaining.max(Duration::from_millis(1))
    }
}

fn coalesce_pointer_moved(pending: &mut Vec<UiEvent>, pos: [f32; 2]) {
    for existing in pending.iter_mut().rev() {
        match existing {
            UiEvent::PointerMoved(slot) => {
                *slot = pos;
                return;
            }
            UiEvent::MouseMoved(_) => {}
            _ => break,
        }
    }
    pending.push(UiEvent::PointerMoved(pos));
}

fn coalesce_mouse_moved(pending: &mut Vec<UiEvent>, delta: [f32; 2]) {
    for existing in pending.iter_mut().rev() {
        match existing {
            UiEvent::MouseMoved(slot) => {
                slot[0] += delta[0];
                slot[1] += delta[1];
                return;
            }
            UiEvent::PointerMoved(_) => {}
            _ => break,
        }
    }
    pending.push(UiEvent::MouseMoved(delta));
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_ui::{Key, Modifiers, PointerButton};

    fn assert_pair_eq(actual: [f32; 2], expected: [f32; 2]) {
        assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
    }

    fn motion_batch(ms: u16) -> Vec<UiEvent> {
        let pos = [f32::from(ms), f32::from(ms) * 2.0];
        let delta = [1.0, -0.5];
        vec![UiEvent::PointerMoved(pos), UiEvent::MouseMoved(delta)]
    }

    fn drain_motion_stats(
        events: Vec<UiEvent>,
        last_pos: &mut Option<[f32; 2]>,
        total_delta: &mut [f32; 2],
    ) {
        for event in events {
            match event {
                UiEvent::PointerMoved(pos) => *last_pos = Some(pos),
                UiEvent::MouseMoved(delta) => {
                    total_delta[0] += delta[0];
                    total_delta[1] += delta[1];
                }
                other => panic!("unexpected non-motion event: {other:?}"),
            }
        }
    }

    #[test]
    fn high_rate_motion_with_60hz_content_bounds_paints_and_flushes_final_state() {
        let mut coalescer = RedrawCoalescer::new();
        let mut pending = Vec::new();
        coalescer.request_immediate();
        assert!(coalescer.should_paint(Duration::ZERO, false, false, false, false));
        coalescer.mark_painted(Duration::ZERO);

        let mut pumps = 0_u32;
        let mut content_frames = 0_u32;
        let mut paints = 0_u32;
        let mut last_painted_pos = None;
        let mut total_delta = [0.0_f32; 2];

        // 60 content frames spread over 1 second (8 ms ..= 991 ms), leaving a
        // trailing burst of motion events after the final content frame.
        let mut next_frame = 0_u32;
        for ms in 1_u16..=1_000_u16 {
            let now = Duration::from_millis(u64::from(ms));
            pumps += 1;
            coalescer.push_ui_events(&mut pending, motion_batch(ms));
            if next_frame < 60 && u32::from(ms) == (next_frame * 1_000 + 500) / 60 {
                coalescer.request_immediate();
                content_frames += 1;
                next_frame += 1;
            }
            if coalescer.should_paint(now, false, false, false, false) {
                coalescer.mark_painted(now);
                paints += 1;
                drain_motion_stats(
                    std::mem::take(&mut pending),
                    &mut last_painted_pos,
                    &mut total_delta,
                );
            }
        }

        assert_eq!(pumps, 1_000);
        assert_eq!(content_frames, 60);
        assert!(
            !pending.is_empty(),
            "trailing motion after final content frame should await input deadline"
        );
        let deadline = coalescer
            .next_input_deadline(false)
            .expect("trailing input-only motion should schedule a deadline");
        let just_before = deadline.saturating_sub(Duration::from_millis(1));
        assert!(!coalescer.should_paint(just_before, false, false, false, false));
        assert!(coalescer.should_paint(deadline, false, false, false, false));
        coalescer.mark_painted(deadline);
        paints += 1;
        let final_batch = std::mem::take(&mut pending);
        assert_eq!(final_batch.len(), 2);
        drain_motion_stats(final_batch, &mut last_painted_pos, &mut total_delta);

        assert!(
            (60..=125).contains(&paints),
            "expected bounded paints well below 1,000, got {paints}"
        );
        assert_pair_eq(last_painted_pos.unwrap(), [1_000.0, 2_000.0]);
        assert_pair_eq(total_delta, [1_000.0, -500.0]);
        assert!(!coalescer.has_pending());
        assert_eq!(coalescer.next_input_deadline(false), None);
    }

    #[test]
    fn high_rate_motion_without_content_frames_bounds_paints_and_flushes_final_state() {
        let mut coalescer = RedrawCoalescer::new();
        let mut pending = Vec::new();
        coalescer.request_immediate();
        assert!(coalescer.should_paint(Duration::ZERO, false, false, false, false));
        coalescer.mark_painted(Duration::ZERO);

        let mut pumps = 0_u32;
        let mut paints = 0_u32;
        let mut last_painted_pos = None;
        let mut total_delta = [0.0_f32; 2];

        for ms in 1_u16..=1_000_u16 {
            let now = Duration::from_millis(u64::from(ms));
            pumps += 1;
            coalescer.push_ui_events(&mut pending, motion_batch(ms));
            assert!(pending.len() <= 2);
            if coalescer.should_paint(now, false, false, false, false) {
                coalescer.mark_painted(now);
                paints += 1;
                drain_motion_stats(
                    std::mem::take(&mut pending),
                    &mut last_painted_pos,
                    &mut total_delta,
                );
            }
        }

        assert_eq!(pumps, 1_000);
        assert_eq!(paints, 62);
        let deadline = Duration::from_millis(1_008);
        assert_eq!(coalescer.next_input_deadline(false), Some(deadline));
        let just_before = Duration::from_millis(1_007);
        assert!(!coalescer.should_paint(just_before, false, false, false, false));
        assert!(coalescer.should_paint(deadline, false, false, false, false));
        coalescer.mark_painted(deadline);
        paints += 1;
        let final_batch = std::mem::take(&mut pending);
        drain_motion_stats(final_batch, &mut last_painted_pos, &mut total_delta);

        assert_eq!(paints, 63);
        assert_pair_eq(last_painted_pos.unwrap(), [1_000.0, 2_000.0]);
        assert_pair_eq(total_delta, [1_000.0, -500.0]);
        assert!(!coalescer.has_pending());
        assert_eq!(coalescer.next_input_deadline(false), None);
    }

    #[test]
    fn non_motion_inputs_and_deadlines_paint_immediately() {
        let mut coalescer = RedrawCoalescer::new();
        let mut pending = Vec::new();
        coalescer.mark_painted(Duration::from_millis(100));

        // Click, text commit, key event and explicit UI deadline each bypass
        // the 16 ms motion coalescing window.
        let immediate_events = [
            UiEvent::PointerButton {
                pos: [10.0, 20.0],
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            UiEvent::Commit("hello".into()),
            UiEvent::Key {
                key: Key::Enter,
                physical_key: Some(Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
        ];
        for (offset, event) in immediate_events.into_iter().enumerate() {
            let now = Duration::from_millis(101 + u64::try_from(offset).unwrap());
            coalescer.push_ui_events(&mut pending, vec![event]);
            assert!(coalescer.has_immediate());
            assert!(coalescer.should_paint(now, false, false, false, false));
            coalescer.mark_painted(now);
            pending.clear();
        }
        let ms = Duration::from_millis;
        assert!(!coalescer.should_paint(ms(104), false, false, false, false));
        assert!(coalescer.should_paint(ms(104), false, false, false, true));
    }

    #[test]
    fn drag_sequence_preserves_event_order_across_button_boundaries() {
        let mut coalescer = RedrawCoalescer::new();
        let mut pending = Vec::new();
        let ms = Duration::from_millis;
        let button = |pos, pressed| UiEvent::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };

        // Motion coalesces before press, between press and release, and after
        // release without ever crossing button boundaries.
        coalescer.mark_painted(ms(200));
        coalescer.push_ui_events(
            &mut pending,
            vec![
                UiEvent::PointerMoved([10.0, 10.0]),
                UiEvent::MouseMoved([1.0, 0.0]),
            ],
        );
        coalescer.push_ui_events(
            &mut pending,
            vec![
                UiEvent::PointerMoved([12.0, 11.0]),
                UiEvent::MouseMoved([2.0, 1.0]),
            ],
        );
        assert!(!coalescer.should_paint(ms(202), false, false, false, false));
        coalescer.push_ui_events(&mut pending, vec![button([12.0, 11.0], true)]);
        assert!(coalescer.should_paint(ms(203), false, false, false, false));
        assert_eq!(pending.len(), 3);
        match pending.as_slice() {
            [
                UiEvent::PointerMoved(pos),
                UiEvent::MouseMoved(delta),
                UiEvent::PointerButton { pressed: true, .. },
            ] => {
                assert_pair_eq(*pos, [12.0, 11.0]);
                assert_pair_eq(*delta, [3.0, 1.0]);
            }
            other => panic!("unexpected pre-press drag sequence: {other:?}"),
        }
        coalescer.mark_painted(ms(203));
        pending.clear();

        coalescer.push_ui_events(
            &mut pending,
            vec![
                UiEvent::PointerMoved([20.0, 15.0]),
                UiEvent::MouseMoved([8.0, 4.0]),
                UiEvent::PointerMoved([40.0, 25.0]),
                UiEvent::MouseMoved([20.0, 10.0]),
            ],
        );
        assert!(!coalescer.should_paint(ms(206), false, false, false, false));
        coalescer.push_ui_events(
            &mut pending,
            vec![
                button([40.0, 25.0], false),
                UiEvent::PointerMoved([42.0, 26.0]),
                UiEvent::MouseMoved([2.0, 1.0]),
                UiEvent::PointerMoved([45.0, 28.0]),
                UiEvent::MouseMoved([3.0, 2.0]),
            ],
        );
        assert!(coalescer.should_paint(ms(207), false, false, false, false));
        match pending.as_slice() {
            [
                UiEvent::PointerMoved(before_pos),
                UiEvent::MouseMoved(before_delta),
                UiEvent::PointerButton {
                    pos: release_pos,
                    pressed: false,
                    ..
                },
                UiEvent::PointerMoved(after_pos),
                UiEvent::MouseMoved(after_delta),
            ] => {
                assert_pair_eq(*before_pos, [40.0, 25.0]);
                assert_pair_eq(*before_delta, [28.0, 14.0]);
                assert_pair_eq(*release_pos, [40.0, 25.0]);
                assert_pair_eq(*after_pos, [45.0, 28.0]);
                assert_pair_eq(*after_delta, [5.0, 3.0]);
            }
            other => panic!("unexpected release drag sequence: {other:?}"),
        }
    }

    #[test]
    fn synchronized_pacing_preserves_ticket_ordering_and_immediate_paints() {
        let mut coalescer = RedrawCoalescer::new();
        let mut pending = Vec::new();
        let ms = Duration::from_millis;
        coalescer.mark_painted(ms(100));

        // While awaiting a field ticket, only a ticket triggers a paint.
        coalescer.push_ui_events(&mut pending, vec![UiEvent::PointerMoved([5.0, 6.0])]);
        assert!(!coalescer.should_paint(ms(101), true, true, false, false));
        assert!(coalescer.should_paint(ms(101), true, true, true, false));

        // Even immediate triggers and UI deadlines wait for the field ticket.
        coalescer.request_immediate();
        assert!(!coalescer.should_paint(ms(101), true, true, false, true));
        assert!(coalescer.should_paint(ms(101), true, true, true, false));

        // When paused under synchronized pacing (`awaiting_field = false`),
        // motion-only events still paint immediately without coalescing delay.
        coalescer.mark_painted(ms(101));
        assert!(!coalescer.should_paint(ms(102), true, false, false, false));
        coalescer.push_ui_events(&mut pending, vec![UiEvent::PointerMoved([7.0, 8.0])]);
        assert!(coalescer.should_paint(ms(102), true, false, false, false));
    }

    #[test]
    fn next_input_deadline_and_wait_cap_follow_coalescer_state() {
        let mut coalescer = RedrawCoalescer::new();
        let mut pending = Vec::new();
        let ms = Duration::from_millis;
        let us = Duration::from_micros;
        let zero = Duration::ZERO;
        let long = Duration::from_secs(60);

        // Idle: no input deadline.
        assert_eq!(coalescer.next_input_deadline(false), None);
        assert_eq!(coalescer.next_input_deadline(true), None);
        assert_eq!(coalescer.wait_cap(zero, false, zero), None);
        assert_eq!(coalescer.wait_cap(zero, false, ms(2)), Some(ms(2)));

        // Before the first paint, input-only events schedule from Duration::ZERO.
        coalescer.push_ui_events(&mut pending, vec![UiEvent::PointerMoved([1.0, 2.0])]);
        let initial = Some(INPUT_REDRAW_INTERVAL);
        assert_eq!(coalescer.next_input_deadline(false), initial);
        assert_eq!(coalescer.next_input_deadline(true), None);

        // After painting at 50 ms, timer-paced motion schedules 66 ms.
        coalescer.mark_painted(ms(50));
        assert_eq!(coalescer.next_input_deadline(false), None);
        coalescer.push_ui_events(&mut pending, vec![UiEvent::MouseMoved([1.0, 0.0])]);
        assert_eq!(coalescer.next_input_deadline(false), Some(ms(66)));
        assert_eq!(coalescer.next_input_deadline(true), None);
        assert_eq!(coalescer.wait_cap(ms(64), false, long), Some(ms(2)));
        // Sub-millisecond remainder lifts to 1 ms so SDL does not spin.
        assert_eq!(coalescer.wait_cap(us(65_500), false, long), Some(ms(1)));
        // Reached deadline returns zero so the loop paints immediately.
        assert_eq!(coalescer.wait_cap(ms(66), false, long), Some(zero));

        // Immediate repaint clears the input deadline and requests zero wait.
        coalescer.request_immediate();
        assert_eq!(coalescer.next_input_deadline(false), None);
        assert_eq!(coalescer.wait_cap(ms(55), false, long), Some(zero));
    }
}
