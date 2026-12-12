// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::VecDeque,
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use top_gfx::{BackendCaps, PresentFeedback, Vsync};
use top_host_api::Ratio;

/// Choose fixed-refresh vsync only for a display close to an integer
/// multiple of the content cadence. VRR uses the content timer.
///
/// "Close" is 0.2 % (frontend plan Q84): the audio rate controller's
/// ±0.5 % cap less Q59's 0.3 % clock-error budget. A wider window lets the
/// emulated speed outrun the controller and the ring overflows.
#[must_use]
pub fn vsync_interval(
    caps: BackendCaps,
    refresh: Ratio,
    content: Ratio,
    variable_refresh: bool,
) -> Option<NonZeroU32> {
    if variable_refresh || !caps.present || !caps.vsync.contains(&Vsync::On) {
        return None;
    }
    let display = u128::from(refresh.numerator) * u128::from(content.denominator.get());
    let field = u128::from(content.numerator) * u128::from(refresh.denominator.get());
    let whole = display.checked_div(field)?;
    let remainder = display % field;
    let interval = whole + u128::from(remainder >= field - remainder);
    let interval = NonZeroU32::new(interval.try_into().ok()?)?;
    let expected = field.checked_mul(u128::from(interval.get()))?;
    // 0.2 % inclusive, without multiplying a potentially large ratio.
    if display.abs_diff(expected) > expected / 500 {
        return None;
    }
    Some(interval)
}

const DELAY_SAMPLES: usize = 120;
const DELAY_WARMUP: usize = 16;
const DELAY_MARGIN: Duration = Duration::from_millis(1);
/// A synchronized present that does not block lets the core run unpaced.
/// Above this speed over a full window, fall back to the timer (Q86).
pub(crate) const VSYNC_SPEED_LIMIT: f64 = 1.05;

#[derive(Default)]
pub(crate) struct VsyncPacer {
    pending: Option<(u64, Duration)>,
    pub(crate) ready_at: Option<Duration>,
    costs: VecDeque<Duration>,
}

impl VsyncPacer {
    pub(crate) fn posted(&mut self, ticket: u64, started: Duration) {
        self.pending = Some((ticket, started));
    }

    pub(crate) fn awaiting_present(&self) -> bool {
        self.pending.is_some()
    }

    /// `field` is the content field period. A vblank estimate later than
    /// one field and an eighth after the present cannot be this cadence's
    /// next vblank (Q85), so it delays nothing.
    pub(crate) fn presented(&mut self, ticket: u64, feedback: PresentFeedback, field: Duration) {
        let Some((_, started)) = self.pending.filter(|&(pending, _)| ticket == pending) else {
            return;
        };
        self.pending = None;
        self.ready_at = None;
        let (Some(submitted), Some(vblank)) = (feedback.submitted_ns, feedback.next_vblank_ns)
        else {
            self.costs.clear();
            return;
        };
        let Some(cost) = Duration::from_nanos(submitted).checked_sub(started) else {
            return;
        };
        let shown = feedback.presented_ns.unwrap_or(0).max(submitted);
        let horizon = Duration::from_nanos(shown).saturating_add(field + field / 8);
        if vblank <= shown || Duration::from_nanos(vblank) > horizon {
            return;
        }
        if self.costs.len() == DELAY_SAMPLES {
            self.costs.pop_front();
        }
        self.costs
            .push_back(cost.saturating_add(Duration::from_nanos(feedback.gpu_ns.unwrap_or(0))));
        if self.costs.len() >= DELAY_WARMUP {
            let mut sorted = [Duration::ZERO; DELAY_SAMPLES];
            let samples = &mut sorted[..self.costs.len()];
            for (slot, &cost) in samples.iter_mut().zip(&self.costs) {
                *slot = cost;
            }
            let p99 = samples.len() - samples.len() / 100 - 1;
            let (_, &mut cost, _) = samples.select_nth_unstable(p99);
            self.ready_at = Some(
                Duration::from_nanos(vblank).saturating_sub(cost.saturating_add(DELAY_MARGIN)),
            );
        }
    }
}

const SLIP_LIMIT: Duration = Duration::from_millis(50);
const WINDOW: Duration = Duration::from_secs(1);

/// One pair of host and emulated anchors (frontend plan §4.3).
pub(crate) struct Pacer {
    host: Duration,
    edge: u64,
    hz: NonZeroU64,
    multiplier: u32,
}

impl Pacer {
    pub(crate) const fn new(host: Duration, edge: u64, hz: NonZeroU64) -> Self {
        Self {
            host,
            edge,
            hz,
            multiplier: 1,
        }
    }

    pub(crate) const fn with_multiplier(mut self, multiplier: u32) -> Self {
        self.multiplier = multiplier;
        self
    }

    pub(crate) fn due(&self, edge: u64) -> Duration {
        self.host.saturating_add(elapsed_scaled(
            edge.saturating_sub(self.edge),
            self.hz,
            self.multiplier,
        ))
    }

    /// Returns the deadline to wait for and the lateness if it caused a slip.
    pub(crate) fn after_run(&mut self, now: Duration, edge: u64) -> (Duration, Option<Duration>) {
        let due = self.due(edge);
        let late = now.saturating_sub(due);
        if late > SLIP_LIMIT {
            self.host = now;
            self.edge = edge;
            (now, Some(late))
        } else {
            (due, None)
        }
    }
}

fn elapsed(edges: u64, hz: NonZeroU64) -> Duration {
    elapsed_scaled(edges, hz, 1)
}

fn elapsed_scaled(edges: u64, hz: NonZeroU64, multiplier: u32) -> Duration {
    let ns = u128::from(edges) * 1_000_000_000 / (u128::from(hz.get()) * u128::from(multiplier));
    Duration::new(
        u64::try_from(ns / 1_000_000_000).unwrap(),
        u32::try_from(ns % 1_000_000_000).unwrap(),
    )
}

#[derive(Default)]
pub(crate) struct SpeedMeter(VecDeque<(Duration, u64)>);

impl SpeedMeter {
    pub(crate) fn reset(&mut self, now: Duration, edge: u64) {
        self.0.clear();
        self.0.push_back((now, edge));
    }

    /// Advance over the trailing host second. Interpolate the emulated cut
    /// at the window boundary to avoid rounding the window to whole fields.
    pub(crate) fn sample(&mut self, now: Duration, edge: u64, hz: NonZeroU64) -> f64 {
        let start = now.saturating_sub(WINDOW);
        while self.0.get(1).is_some_and(|&(host, _)| host <= start) {
            self.0.pop_front();
        }
        if let Some((_, last)) = self.0.back_mut().filter(|(host, _)| *host == now) {
            *last = edge;
        } else {
            self.0.push_back((now, edge));
        }
        let (first, origin) = self.0[0];
        let span = now.saturating_sub(first.max(start));
        if span.is_zero() {
            return 0.0;
        }
        let mut advanced = elapsed(edge - origin, hz).as_secs_f64();
        if first < start {
            let (second, next) = self.0[1];
            let fraction = start.saturating_sub(first).as_secs_f64()
                / second.saturating_sub(first).as_secs_f64();
            advanced -= fraction * elapsed(next - origin, hz).as_secs_f64();
        }
        advanced / span.as_secs_f64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELD: Duration = Duration::from_micros(16_667);
    const VBLANK: u64 = 1_000_000_000;

    /// One field: started at `VBLANK - FIELD`, submitted after `cost`.
    fn sample(pacer: &mut VsyncPacer, ticket: u64, cost: u64, vblank: bool) {
        let started = Duration::from_nanos(VBLANK).checked_sub(FIELD).unwrap();
        pacer.posted(ticket, started);
        let submitted = u64::try_from((started + Duration::from_millis(cost)).as_nanos()).unwrap();
        pacer.presented(
            ticket,
            PresentFeedback {
                presented_ns: None,
                next_vblank_ns: vblank.then_some(VBLANK),
                submitted_ns: Some(submitted),
                gpu_ns: None,
            },
            FIELD,
        );
    }

    fn delay(pacer: &VsyncPacer) -> Option<Duration> {
        pacer.ready_at.map(|ready| {
            Duration::from_nanos(VBLANK)
                .checked_sub(ready + DELAY_MARGIN)
                .unwrap()
        })
    }

    #[test]
    fn frame_delay_uses_the_p99_of_the_latest_120_costs() {
        let mut pacer = VsyncPacer::default();
        let mut ticket = 0;
        let mut push = |pacer: &mut VsyncPacer, cost| {
            ticket += 1;
            sample(pacer, ticket, cost, true);
        };
        for _ in 0..3 {
            push(&mut pacer, 10);
        }
        for _ in 0..117 {
            push(&mut pacer, 2);
        }
        // 120 samples: the second largest. Three outliers reach it.
        assert_eq!(delay(&pacer), Some(Duration::from_millis(10)));
        push(&mut pacer, 2);
        push(&mut pacer, 2);
        // The first two outliers left the window; one is not the p99.
        assert_eq!(delay(&pacer), Some(Duration::from_millis(2)));
        for _ in 0..118 {
            push(&mut pacer, 2);
        }
        push(&mut pacer, 9);
        push(&mut pacer, 2);
        assert_eq!(delay(&pacer), Some(Duration::from_millis(2)));
    }

    #[test]
    fn frame_delay_warms_up_again_after_feedback_without_a_vblank() {
        let mut pacer = VsyncPacer::default();
        for ticket in 1..DELAY_WARMUP as u64 {
            sample(&mut pacer, ticket, 2, true);
        }
        assert_eq!(delay(&pacer), None);
        sample(&mut pacer, 99, 2, false);
        sample(&mut pacer, 100, 2, true);
        assert_eq!(delay(&pacer), None);
        for ticket in 101..100 + DELAY_WARMUP as u64 {
            sample(&mut pacer, ticket, 2, true);
        }
        assert_eq!(delay(&pacer), Some(Duration::from_millis(2)));
    }
}

#[cfg(test)]
#[test]
fn desktop_paces_pal_sms_from_the_resolved_master_clock() {
    use crate::RuntimeSession;

    let mut session = top_session::SmsSettings::new(top_session::SmsBoard::Sms2ExportPal)
        .load([0x76].as_slice().into(), None, None, NonZeroU64::MIN)
        .unwrap();
    let pacer = Pacer::new(
        Duration::ZERO,
        0,
        RuntimeSession::ticks_per_second(&session),
    );
    let fps = session.core().av_info().fps;
    for fields in [1, 2, 100] {
        let nanos = fields * 1_000_000_000 * fps.denominator.get() / fps.numerator;
        assert_eq!(pacer.due(fields * 3_211_380), Duration::from_nanos(nanos));
    }
}
