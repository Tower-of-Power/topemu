// SPDX-License-Identifier: MPL-2.0
//! Interactive desktop observations only (ADR-0076 §6). Pacing waits advance
//! the window clock but never the measured work of a field. No observation,
//! command or decision is a guest event.

use std::{io, sync::mpsc, time::Duration};

use top_host_api::{
    CoreSession, EventError, ExecutionAlternative, ExecutionProfile, ExecutionReport,
};

use super::Driver;
use crate::{AudioBand, Message, PacingMode, Runtime, Status};

#[cfg(test)]
mod tests;

const WARMUP: Duration = Duration::from_secs(5);
const WINDOW: Duration = Duration::from_secs(1);
const REQUIRED: u8 = 7;

/// Only an interactive desktop with an eligible successor opts in.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileWatch {
    pub session: u64,
    pub current: ExecutionReport,
    pub next: ExecutionProfile,
    pub audio_device: Option<u32>,
}

impl ProfileWatch {
    fn candidate(&self, core: &dyn CoreSession) -> Option<ExecutionAlternative> {
        use ExecutionProfile::{Exact, Fast, Play};
        if !matches!(
            (self.current.selected, self.next),
            (Exact, Play | Fast) | (Play, Fast)
        ) || !self.current.valid()
            || core.execution().as_ref() != Some(&self.current)
        {
            return None;
        }
        // Both the declaration (the desktop watch) and the actual board
        // must agree on the immediate successor. Never skip a live Play offer.
        let next = core.lighter_execution()?;
        self.accepts(&next).then_some(next)
    }

    fn accepts(&self, next: &ExecutionAlternative) -> bool {
        next.report.selected == self.next
            && next.report.valid()
            && !next.saving.is_empty()
            && !next.differences.contains(&"")
            && match self.next {
                ExecutionProfile::Fast => {
                    next.differences.is_empty() == (next.report.identity == self.current.identity)
                }
                ExecutionProfile::Play => next.differences.is_empty(),
                ExecutionProfile::Exact => false,
            }
    }
}

/// A copy for the UI. The driver retains the full frozen evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProfileOffer {
    serial: u64,
    pub session: u64,
    pub next: ExecutionProfile,
    pub live: bool,
    pub saving: &'static str,
    pub differences: &'static [&'static str],
}

impl ProfileOffer {
    #[must_use]
    pub const fn serial(self) -> u64 {
        self.serial
    }
}

/// A stale click has no target. A live switch can also be explicitly refused.
pub type ProfileReply = Result<Option<ExecutionReport>, EventError>;

impl Runtime {
    /// Replace the interactive desktop's observation request. None discards
    /// any partial window and any outstanding offer.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn watch_profile(&self, watch: Option<ProfileWatch>) -> io::Result<()> {
        self.send_message(Message::WatchProfile(watch))
    }

    /// Check a click against the live session at a cut. Only a Proved
    /// switch can change it. Other decisions need this same check before
    /// the desktop may restart or write a preference.
    ///
    /// # Errors
    /// Returns an error if the core thread has exited.
    pub fn answer_profile(
        &self,
        offer: ProfileOffer,
        switch_live: bool,
    ) -> io::Result<mpsc::Receiver<ProfileReply>> {
        let (send, receive) = mpsc::channel();
        self.send_message(Message::AnswerProfile(offer, switch_live, send))?;
        Ok(receive)
    }
}

#[derive(Default)]
struct Counts {
    fields: u64,
    over: u64,
    underrun: bool,
}

#[derive(Default)]
struct Detector {
    /// Eligible time already spent warming up, across interruptions.
    warm: Duration,
    last: Option<Duration>,
    elapsed: Duration,
    counts: Counts,
    streak: u8,
    audio: Option<u64>,
}

impl Detector {
    fn interrupt(&mut self) {
        *self = Self {
            warm: self.warm,
            ..Self::default()
        };
    }

    fn close(&mut self) -> bool {
        let counts = std::mem::take(&mut self.counts);
        self.streak = if counts.underrun || counts.over > counts.fields / 4 {
            self.streak + 1
        } else {
            0
        };
        self.streak == REQUIRED
    }

    // Each field belongs to its completion window (start, end]. A long
    // stall contributes once, even when it spans several empty windows.
    fn sample(
        &mut self,
        now: Duration,
        cost: Duration,
        budget: Duration,
        audio: Option<u64>,
    ) -> bool {
        let previous = self
            .last
            .replace(now)
            .unwrap_or_else(|| now.saturating_sub(cost));
        let delta = now.saturating_sub(previous);
        let before = std::mem::replace(&mut self.audio, audio);
        let warming = WARMUP.saturating_sub(self.warm);
        self.warm += warming.min(delta);
        if !warming.is_zero() && delta <= warming {
            return false;
        }
        self.elapsed += delta.saturating_sub(warming);
        if self.elapsed > WINDOW {
            if self.close() {
                return true;
            }
            self.elapsed = self.elapsed.saturating_sub(WINDOW);
            if self.elapsed > WINDOW {
                self.streak = 0;
                // At a whole second the field closes that second's window.
                let fraction = self.elapsed.subsec_nanos();
                self.elapsed = if fraction == 0 {
                    WINDOW
                } else {
                    Duration::from_nanos(u64::from(fraction))
                };
            }
        }
        self.counts.fields += 1;
        self.counts.over += u64::from(cost > budget);
        self.counts.underrun |= warming.is_zero() && before.zip(audio).is_some_and(|(a, b)| b > a);
        if self.elapsed == WINDOW {
            self.elapsed = Duration::ZERO;
            return self.close();
        }
        false
    }
}

#[derive(Default)]
pub(super) struct Observer {
    watch: Option<ProfileWatch>,
    detector: Detector,
    serial: u64,
    pending: Option<(ProfileOffer, ExecutionAlternative)>,
}

impl Observer {
    pub(super) fn interrupt(&mut self) {
        self.detector.interrupt();
        self.pending = None;
    }

    pub(super) fn watch(&mut self, watch: Option<ProfileWatch>) {
        self.interrupt();
        if self
            .watch
            .as_ref()
            .zip(watch.as_ref())
            .is_some_and(|(old, new)| old.session != new.session || old.current != new.current)
        {
            self.detector = Detector::default();
        }
        self.watch = watch;
    }

    fn answer(
        &mut self,
        core: &mut dyn CoreSession,
        offer: ProfileOffer,
        switch_live: bool,
    ) -> ProfileReply {
        let Some((current, promised)) = self.pending.as_ref() else {
            return Ok(None);
        };
        if *current != offer || (switch_live && !offer.live) {
            return Ok(None);
        }
        let fresh = self.watch.as_ref().and_then(|watch| watch.candidate(core));
        let verified = fresh.filter(|next| next == promised);
        self.interrupt();
        let Some(next) = verified else {
            return Ok(None);
        };
        if switch_live {
            core.switch_proved(offer.next)?;
            if core.execution().as_ref() != Some(&next.report) {
                return Err(EventError::Refused);
            }
            self.detector = Detector::default();
            self.watch = None;
        }
        Ok(Some(next.report))
    }
}

impl Driver<'_> {
    fn profile_eligible(&self) -> bool {
        self.status.profile_play()
            && self.stepping.is_none()
            && self.live_gdb.is_none()
            && self.movie.idle()
            && normal_rate(self.pacer.requested_rate())
    }

    /// Recheck also between fields. A pause and a resume in the same drain
    /// must still break the streak and revoke the previous click.
    pub(super) fn refresh_offer(&mut self) {
        if self.slowdown.watch.is_some() && !self.profile_eligible() {
            self.slowdown.interrupt();
        }
        self.status.profile_offer = self.slowdown.pending.as_ref().map(|(offer, _)| *offer);
    }

    pub(super) fn observe_field(&mut self) {
        let Some(watch) = &self.slowdown.watch else {
            return;
        };
        if self.slowdown.pending.is_some() || !self.profile_eligible() {
            return;
        }
        let now = self.clock.now();
        let cost = now.saturating_sub(self.field_start.0);
        let audio = self.status.audio;
        let underruns = watch
            .audio_device
            .filter(|_| audio.primed && audio.band != AudioBand::Muted)
            .map(|_| audio.underruns);
        if self
            .slowdown
            .detector
            .sample(now, cost, self.field_period, underruns)
        {
            self.slowdown.detector.interrupt();
            if let Some(next) = watch.candidate(self.session.core()) {
                self.slowdown.serial += 1;
                let offer = ProfileOffer {
                    session: watch.session,
                    serial: self.slowdown.serial,
                    next: watch.next,
                    live: watch.current.identity == next.report.identity,
                    saving: next.saving,
                    differences: next.differences,
                };
                self.slowdown.pending = Some((offer, next));
            }
        }
    }

    pub(super) fn answer_profile(
        &mut self,
        offer: ProfileOffer,
        switch_live: bool,
    ) -> ProfileReply {
        self.debug_status();
        self.refresh_offer();
        self.slowdown
            .answer(self.session.core(), offer, switch_live)
    }
}

fn normal_rate(rate: top_host_api::Ratio) -> bool {
    rate.numerator == rate.denominator.get()
}

impl Status {
    /// Normal 1× requested playback. Measured speed may be much lower.
    #[must_use]
    pub fn profile_play(&self) -> bool {
        !self.paused
            && !self.rewinding
            && self.fast_forward.is_none()
            && matches!(self.pacing, PacingMode::Timer | PacingMode::Vsync)
            && !self.integrity
            && self.movie.is_none()
            && !self.debugger_armed
            && self.gdb_addr.is_none()
            && self.content_rate.is_some_and(|rate| rate.numerator > 0)
    }
}
