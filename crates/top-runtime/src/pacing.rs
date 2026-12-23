// SPDX-License-Identifier: MPL-2.0
//! Host pacing: the content timer, fixed-refresh vsync and its fallbacks.
//!
//! Every family starts on the timer and moves to fixed vsync when the shell
//! announces a display refresh within 0.2 % of an integer multiple of the
//! declared field rate ([`vsync_interval`]).
//!
//! A session whose field length varies (the Atari 2600, ADR-0020 "Output and
//! pacing") adds one more gate. The driver keeps a [`CadenceWindow`] of the
//! last 16 completed fields and locks to the display only while all of them
//! are aligned and within half a line of the declared length, and the
//! measured rate `16 * H / sum(d)` and the declared rate pick the same
//! multiple ([`cadence_locks`]). The policy when the display does not match:
//!
//! - **No lock.** The timer paces by actual cut edges. A game that changes
//!   its line count, alternates 262 and 263 lines, or runs a 312-line field
//!   on a 50 Hz display that misses by 0.279 % stays on the timer.
//! - **Lock gained.** The emulated timeline is continuous, so the queued
//!   audio stays. The timer paces one more field start, and that field is the
//!   first one presented in sync.
//! - **Lock lost.** An unaligned or off-length field, a failed rate check or a
//!   field without a header returns to the timer in the same step. The queued
//!   audio stays, and the next field starts one period after this one. A
//!   discontinuity (load, resume, rewind), a withdrawn refresh or fast-forward
//!   also ends the lock, with the usual audio flush (a resume after a user
//!   pause keeps what is queued). Sixteen new qualified fields are needed to
//!   lock again.
//! - **Swap does not block.** The shared speed check (`VSYNC_SPEED_LIMIT`)
//!   still drops the refresh and falls back to the timer.
//!
//! Audio is unchanged: the ring takes the actual PCM count of each field and
//! its rate controller absorbs the residual drift of both modes.
use std::{
    collections::VecDeque,
    num::{NonZeroU32, NonZeroU64},
    time::Duration,
};

use top_gfx::{BackendCaps, PresentFeedback, Vsync};
use top_host_api::Ratio;

use crate::session::{FieldCadence, FixedVsyncField};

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
    refresh_multiple(refresh, content)
}

/// The integer number of display refreshes per content field when the
/// display runs within 0.2 % of that multiple, whatever the backend offers.
pub(crate) fn refresh_multiple(refresh: Ratio, content: Ratio) -> Option<NonZeroU32> {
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

/// Fields the cadence window spans before a fixed refresh may be used.
pub(crate) const CADENCE_FIELDS: usize = 16;

/// Rolling record of the last [`CADENCE_FIELDS`] completed fields of a
/// session whose field length varies (Atari 2600, ADR-0020). The driver
/// starts on the timer and locks to the display only while every field in
/// the window is aligned and of the declared length.
#[derive(Default)]
pub(crate) struct CadenceWindow {
    ticks: [u64; CADENCE_FIELDS],
    next: usize,
    len: usize,
    sum: u64,
}

impl CadenceWindow {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Record one completed field. A field that is unaligned, or farther
    /// from the declared length than the tolerance, empties the window.
    /// Returns the total ticks of a full window of qualified fields.
    pub(crate) fn observe(&mut self, nominal: FixedVsyncField, field: FieldCadence) -> Option<u64> {
        if !field.aligned || field.ticks.abs_diff(nominal.ticks) > nominal.tolerance {
            self.clear();
            return None;
        }
        self.sum = self.sum - self.ticks[self.next] + field.ticks;
        self.ticks[self.next] = field.ticks;
        self.next = (self.next + 1) % CADENCE_FIELDS;
        self.len = (self.len + 1).min(CADENCE_FIELDS);
        (self.len == CADENCE_FIELDS).then_some(self.sum)
    }
}

const fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Whether a full window that took `sum` ticks of the `hz` clock allows a
/// fixed refresh: the measured cadence and the declared rate must both fit
/// the same integer multiple of the display refresh.
pub(crate) fn cadence_locks(refresh: Ratio, declared: Ratio, hz: Ratio, sum: u64) -> bool {
    let Some(fields) = u128::try_from(CADENCE_FIELDS).ok() else {
        return false;
    };
    let num = u128::from(hz.numerator) * fields;
    let den = u128::from(sum) * u128::from(hz.denominator.get());
    if num == 0 || den == 0 {
        return false;
    }
    let divisor = gcd_u128(num, den);
    let Some(measured) = u64::try_from(num / divisor)
        .ok()
        .zip(u64::try_from(den / divisor).ok().and_then(NonZeroU64::new))
        .map(|(numerator, denominator)| Ratio {
            numerator,
            denominator,
        })
    else {
        return false;
    };
    let multiple = refresh_multiple(refresh, measured);
    multiple.is_some() && multiple == refresh_multiple(refresh, declared)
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
    hz: Ratio,
    multiplier: u32,
}

impl Pacer {
    pub(crate) const fn new(host: Duration, edge: u64, hz: Ratio) -> Self {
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

fn elapsed(edges: u64, hz: Ratio) -> Duration {
    elapsed_scaled(edges, hz, 1)
}

fn elapsed_scaled(edges: u64, hz: Ratio, multiplier: u32) -> Duration {
    let den = u128::from(hz.numerator) * u128::from(multiplier);
    if den == 0 {
        return Duration::MAX;
    }
    let Some(num) = u128::from(edges)
        .checked_mul(1_000_000_000)
        .and_then(|v| v.checked_mul(u128::from(hz.denominator.get())))
    else {
        return Duration::MAX;
    };
    let ns = num / den;
    let Ok(secs) = u64::try_from(ns / 1_000_000_000) else {
        return Duration::MAX;
    };
    let nanos = u32::try_from(ns % 1_000_000_000).unwrap_or(0);
    Duration::new(secs, nanos)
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
    pub(crate) fn sample(&mut self, now: Duration, edge: u64, hz: Ratio) -> f64 {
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

    const NOMINAL: FixedVsyncField = FixedVsyncField {
        ticks: 10_260 * 262,
        tolerance: 5_129,
    };

    fn field(ticks: u64, aligned: bool) -> FieldCadence {
        FieldCadence { ticks, aligned }
    }

    const fn ratio(numerator: u64, denominator: u64) -> Ratio {
        Ratio {
            numerator,
            denominator: NonZeroU64::new(denominator).unwrap(),
        }
    }

    #[test]
    fn cadence_window_fills_after_sixteen_qualified_fields_and_then_rolls() {
        let mut window = CadenceWindow::default();
        for index in 1..CADENCE_FIELDS {
            assert_eq!(
                window.observe(NOMINAL, field(NOMINAL.ticks, true)),
                None,
                "{index}"
            );
        }
        let full = 16 * NOMINAL.ticks;
        assert_eq!(
            window.observe(NOMINAL, field(NOMINAL.ticks, true)),
            Some(full)
        );
        // A half-line slip stays inside the tolerance and rolls the oldest out.
        assert_eq!(
            window.observe(NOMINAL, field(NOMINAL.ticks + 5_129, true)),
            Some(full + 5_129)
        );
        assert_eq!(
            window.observe(NOMINAL, field(NOMINAL.ticks - 5_129, true)),
            Some(full + 5_129 - 5_129)
        );
    }

    /// The 3DO's NTSC field is 262.5 lines and its fields alternate between
    /// 262 and 263, each exactly half a line away.
    #[test]
    fn cadence_window_holds_alternating_fields_and_refuses_a_line_off_the_pattern() {
        const LINE: u64 = 16_816_800;
        const NTSC: FixedVsyncField = FixedVsyncField {
            ticks: 262 * LINE + LINE / 2,
            tolerance: LINE / 2,
        };
        for off in [261, 264] {
            let mut window = CadenceWindow::default();
            let mut lines = [262, 263].into_iter().cycle();
            let mut next = || field(lines.next().unwrap() * LINE, true);
            for index in 1..=3 * CADENCE_FIELDS {
                let full = (index >= CADENCE_FIELDS).then_some(16 * NTSC.ticks);
                assert_eq!(window.observe(NTSC, next()), full, "field {index}");
            }
            assert_eq!(window.observe(NTSC, field(off * LINE, true)), None);
            for index in 1..CADENCE_FIELDS {
                assert_eq!(window.observe(NTSC, next()), None, "{off}: {index}");
            }
            assert_eq!(window.observe(NTSC, next()), Some(16 * NTSC.ticks));
        }
    }

    #[test]
    fn cadence_window_restarts_on_a_length_or_alignment_miss() {
        for miss in [
            field(NOMINAL.ticks, false),
            field(NOMINAL.ticks + 5_130, true),
            field(NOMINAL.ticks - 5_130, true),
            field(NOMINAL.ticks + 10_260, true),
        ] {
            let mut window = CadenceWindow::default();
            for _ in 0..CADENCE_FIELDS {
                window.observe(NOMINAL, field(NOMINAL.ticks, true));
            }
            assert_eq!(window.observe(NOMINAL, miss), None);
            for index in 1..CADENCE_FIELDS {
                assert_eq!(
                    window.observe(NOMINAL, field(NOMINAL.ticks, true)),
                    None,
                    "{miss:?} {index}"
                );
            }
            assert!(
                window
                    .observe(NOMINAL, field(NOMINAL.ticks, true))
                    .is_some()
            );
        }
    }

    #[test]
    fn cadence_locks_only_when_measured_and_declared_rates_fit_one_multiple() {
        const NTSC: u64 = 161_079_525;
        const PAL: u64 = 159_610_272;
        let hz = |hz| ratio(hz, 1);
        let declared = |hz, lines: u64| ratio(hz, 10_260 * lines);
        let window = |lines: u64| 16 * 10_260 * lines;
        // 262 lines at 59.923 Hz fits a 60 Hz display, 263 lines does not.
        assert!(cadence_locks(
            ratio(60, 1),
            declared(NTSC, 262),
            hz(NTSC),
            window(262)
        ));
        assert!(!cadence_locks(
            ratio(60, 1),
            declared(NTSC, 262),
            hz(NTSC),
            window(263)
        ));
        assert!(cadence_locks(
            ratio(120, 1),
            declared(NTSC, 262),
            hz(NTSC),
            window(262)
        ));
        // 312 lines on a PAL console is 49.86 Hz: 0.279 % off a 50 Hz display.
        assert!(!cadence_locks(
            ratio(50, 1),
            declared(PAL, 312),
            hz(PAL),
            window(312)
        ));
        // Fields half a line short on average keep the multiple.
        assert!(cadence_locks(
            ratio(60, 1),
            declared(NTSC, 262),
            hz(NTSC),
            window(262) - 8 * 5_129
        ));
        // A measured rate that fits another multiple than the declared one
        // does not lock.
        assert!(!cadence_locks(
            ratio(60, 1),
            declared(NTSC, 262),
            hz(NTSC),
            window(131)
        ));
        assert!(!cadence_locks(
            ratio(60, 1),
            declared(NTSC, 262),
            hz(NTSC),
            0
        ));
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

    #[test]
    fn rational_ntsc_nes_pacing_and_vsync_lock_are_exact() {
        let nes_hz = ratio(472_500_000, 11);
        let pacer = Pacer::new(Duration::ZERO, 0, nes_hz);
        // Exact full-frame period: 714,736 * 1e9 * 11 / 472,500,000 ns.
        let one_frame_ns = u64::try_from(714_736u128 * 1_000_000_000 * 11 / 472_500_000).unwrap();
        assert_eq!(pacer.due(714_736), Duration::from_nanos(one_frame_ns));
        // Long-horizon pacing over 10,000 full frames keeps zero rounding drift.
        let ten_k_ns =
            u64::try_from(10_000u128 * 714_736 * 1_000_000_000 * 11 / 472_500_000).unwrap();
        assert_eq!(pacer.due(10_000 * 714_736), Duration::from_nanos(ten_k_ns));
        // Fast-forward 2x halves the elapsed duration.
        let fast = Pacer::new(Duration::ZERO, 0, nes_hz).with_multiplier(2);
        let half_ns = u64::try_from(714_736u128 * 1_000_000_000 * 11 / (472_500_000 * 2)).unwrap();
        assert_eq!(fast.due(714_736), Duration::from_nanos(half_ns));

        // NTSC mean rendering rate (39,375,000 / 655,171 ≈ 60.0988 Hz) is within
        // 0.2 % of 60 Hz and 120 Hz and locks across 8 full + 8 short frames.
        let declared = ratio(39_375_000, 655_171);
        let window_sum = 8 * 714_736 + 8 * 714_728;
        assert!(cadence_locks(ratio(60, 1), declared, nes_hz, window_sum));
        assert!(cadence_locks(ratio(120, 1), declared, nes_hz, window_sum));
        assert!(!cadence_locks(ratio(50, 1), declared, nes_hz, window_sum));
        // SpeedMeter reports ~1.0x over 1 exact NTSC second (472,500,000 ticks = 11 s).
        let mut meter = SpeedMeter::default();
        meter.reset(Duration::ZERO, 0);
        let speed = meter.sample(Duration::from_secs(11), 472_500_000, nes_hz);
        assert!((speed - 1.0).abs() < 1e-9, "got speed {speed}");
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
        RuntimeSession::ticks_per_second_ratio(&session),
    );
    let fps = session.core().av_info().fps;
    for fields in [1, 2, 100] {
        let nanos = fields * 1_000_000_000 * fps.denominator.get() / fps.numerator;
        assert_eq!(pacer.due(fields * 3_211_380), Duration::from_nanos(nanos));
    }
}
