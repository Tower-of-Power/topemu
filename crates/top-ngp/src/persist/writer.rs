// SPDX-License-Identifier: MPL-2.0
//! The publication fence and the writer state machine (quirks 1–5 of the
//! module header of [`super`]). Everything here is a function of the ticks
//! and images it is given. It never reads a clock and never touches a file.
use super::{
    Capture, FENCE_TICKS,
    store::{Attempt, Commit, CommitError, Committed, Expected, FileError, Files, Store},
};

/// Where the publication fence stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    /// Confirmed cuts publish.
    Open,
    /// A BIOS shutdown marker was seen in ordinary play.
    Marker,
    /// A frontend close was requested.
    Close,
}

/// Fences durable publication around a Power-off.
///
/// While fenced, only a cut at or before `entry` may publish: the images of
/// the last such cut stay queued as the fallback, and nothing newer is
/// accepted. All ticks are the machine's scheduler ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fence {
    phase: Phase,
    entry: u64,
    deadline: u64,
    /// Tick + 1 of the last marker that fenced, so a marker whose timeout
    /// lifted the fence cannot fence a second time.
    spent: u64,
}

impl Default for Fence {
    fn default() -> Self {
        Self::new()
    }
}

impl Fence {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            phase: Phase::Open,
            entry: 0,
            deadline: 0,
            spent: 0,
        }
    }

    #[must_use]
    pub const fn phase(&self) -> Phase {
        self.phase
    }

    /// The last tick on which a shutdown still counts, if fenced.
    #[must_use]
    pub const fn deadline(&self) -> Option<u64> {
        match self.phase {
            Phase::Open => None,
            _ => Some(self.deadline),
        }
    }

    /// The first BIOS shutdown marker of powered-on operation, written at
    /// `tick`. Repeated markers and a marker of a lifted fence change nothing.
    pub fn marker(&mut self, tick: u64) {
        if self.phase == Phase::Open && self.spent != tick.saturating_add(1) {
            *self = Self {
                phase: Phase::Marker,
                entry: tick,
                deadline: tick.saturating_add(FENCE_TICKS),
                spent: tick.saturating_add(1),
            };
        }
    }

    /// No marker is pending any more: a `$05` wake write lifts a marker fence.
    pub fn wake(&mut self) {
        if self.phase == Phase::Marker {
            self.phase = Phase::Open;
        }
    }

    /// A frontend close accepted at tick `at`. A marker fence keeps its entry
    /// (and so its fallback) and takes over with the close budget.
    pub fn close(&mut self, at: u64) {
        match self.phase {
            Phase::Open => {
                *self = Self {
                    phase: Phase::Close,
                    entry: at,
                    deadline: at.saturating_add(FENCE_TICKS),
                    spent: self.spent,
                };
            }
            Phase::Marker => {
                self.phase = Phase::Close;
                self.deadline = at.saturating_add(FENCE_TICKS);
            }
            Phase::Close => {}
        }
    }

    /// Advance to the confirmed cut `now`. A marker fence still unconfirmed
    /// after its deadline tick lifts. A close stays fenced.
    pub fn expire(&mut self, now: u64) {
        if self.phase == Phase::Marker && now > self.deadline {
            self.phase = Phase::Open;
        }
    }

    /// A retained restore to the cut `cut`. A close stays fenced, because it is
    /// the session's intent and no state holds it. A marker fence stays unless
    /// the restore went back before its entry: replay then meets the marker
    /// again and fences afresh.
    pub fn rolled_back(&mut self, cut: u64) {
        if self.phase == Phase::Marker && cut < self.entry {
            *self = Self::new();
        }
    }

    /// Whether the images of a cut ending at `cut` may be queued.
    #[must_use]
    pub const fn publishes(&self, cut: u64) -> bool {
        matches!(self.phase, Phase::Open) || cut <= self.entry
    }

    /// Whether a shutdown whose STOP halt happened at `halted` was confirmed
    /// in time. The deadline tick itself counts.
    #[must_use]
    pub const fn accepts_shutdown(&self, halted: u64) -> bool {
        match self.phase {
            Phase::Open => true,
            _ => halted <= self.deadline,
        }
    }

    /// Whether a close ran out of time: no confirmed shutdown by its deadline.
    #[must_use]
    pub const fn abrupt(&self, now: u64) -> bool {
        matches!(self.phase, Phase::Close) && now > self.deadline
    }
}

/// How a restore relates to the writer's timeline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Lineage {
    /// A private rollback or run-ahead back to a cut this writer confirmed:
    /// speculation is discarded and ordinary confirmation continues from
    /// `cut`.
    Retained { cut: u64 },
    /// An old File, a replay or a state of uncertain provenance, even when its
    /// bytes happen to match.
    Foreign,
}

/// Something the user should be told, once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Notice {
    /// Saves are private to this session until the console is reopened.
    Detached,
    /// The store is unusable and was left untouched.
    Refused,
}

/// Why a confirmed cut was not queued.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Skipped {
    Detached,
    /// The shutdown was committed, or the close deadline passed.
    Ended,
    Fenced,
    /// Not newer than the last confirmed cut.
    Stale,
    /// The guest-visible bytes equal the newest accepted images.
    Clean,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Confirm {
    Queued,
    Skipped(Skipped),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Terminal {
    Queued,
    /// The shutdown was confirmed but nothing differs from what is durable.
    Unchanged,
    /// The shutdown came after the close deadline: only the fallback stands.
    Late,
    Skipped(Skipped),
}

/// What [`Writer::pump`] did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pumped {
    /// Nothing was queued.
    Idle,
    Committed,
    /// The store refused or another writer won: the writer is detached.
    Detached,
}

/// One transaction for the host to publish. Re-offered until it completes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Job {
    pub id: u64,
    pub capture: Capture,
    pub expected: Expected,
    pub retry: Option<Attempt>,
    /// The flash member changed since the last durable images. Otherwise the
    /// transaction carries only the profile and leaves the cartridge head.
    pub write_cart: bool,
    /// The final images of a confirmed BIOS shutdown.
    pub terminal: bool,
}

impl Job {
    /// The store transaction for this job.
    #[must_use]
    pub fn commit(&self) -> Commit<'_> {
        Commit {
            profile: &self.capture.profile,
            cart: self.capture.cart.as_ref().filter(|_| self.write_cart),
            expected: self.expected,
            retry: self.retry,
        }
    }
}

/// What the host reports for a job.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Committed(Committed),
    /// Another writer advanced a head.
    Conflict,
    /// The store is corrupt and was not touched.
    Refused,
    /// A transient error. Offer the same bytes again.
    Failed {
        attempt: Option<Attempt>,
    },
}

impl Outcome {
    /// The outcome of one store transaction.
    #[must_use]
    pub fn of(result: &Result<Committed, CommitError>) -> Self {
        match result {
            Ok(done) => Self::Committed(*done),
            Err(CommitError::Conflict) => Self::Conflict,
            Err(CommitError::Corrupt) => Self::Refused,
            Err(CommitError::Io { attempt, .. }) => Self::Failed { attempt: *attempt },
        }
    }
}

#[derive(Clone, Debug)]
struct Queued {
    capture: Capture,
    terminal: bool,
}

/// Confirmed-only, generation-checked publication state of one session.
#[derive(Clone, Debug)]
pub struct Writer {
    fence: Fence,
    expected: Expected,
    durable: Option<Capture>,
    queued: Option<Queued>,
    flight: Option<Job>,
    last_cut: u64,
    detached: bool,
    ended: bool,
    notice: Option<Notice>,
    next_job: u64,
}

impl Writer {
    /// Start from what a load returned: the head ids and the decoded images
    /// that are durable now (`None` for a virgin profile).
    #[must_use]
    pub fn new(expected: Expected, durable: Option<Capture>) -> Self {
        Self {
            fence: Fence::new(),
            expected,
            durable,
            queued: None,
            flight: None,
            last_cut: 0,
            detached: false,
            ended: false,
            notice: None,
            next_job: 0,
        }
    }

    #[must_use]
    pub const fn fence(&self) -> &Fence {
        &self.fence
    }

    #[must_use]
    pub const fn expected(&self) -> Expected {
        self.expected
    }

    #[must_use]
    pub const fn detached(&self) -> bool {
        self.detached
    }

    /// The shutdown was confirmed (or abandoned) and nothing more is accepted.
    #[must_use]
    pub const fn ended(&self) -> bool {
        self.ended
    }

    /// Everything accepted is durable.
    #[must_use]
    pub const fn idle(&self) -> bool {
        self.queued.is_none() && self.flight.is_none()
    }

    /// The writer ended and has nothing left to write.
    #[must_use]
    pub const fn finished(&self) -> bool {
        self.ended && self.idle()
    }

    /// The newest images known to be durable.
    #[must_use]
    pub const fn durable(&self) -> Option<&Capture> {
        self.durable.as_ref()
    }

    pub fn take_notice(&mut self) -> Option<Notice> {
        self.notice.take()
    }

    /// The device state at the confirmed cut `cut`: `marker` is the tick of a
    /// qualified BIOS shutdown marker not yet followed by a wake, if any.
    /// Call before [`Self::confirm`] for the same cut.
    pub fn observe(&mut self, cut: u64, marker: Option<u64>) {
        if self.detached || self.ended {
            return;
        }
        match marker {
            Some(tick) => self.fence.marker(tick),
            None => self.fence.wake(),
        }
        self.fence.expire(cut);
    }

    /// A frontend close accepted at the confirmed cut `at`.
    pub fn close(&mut self, at: u64) {
        if !self.detached && !self.ended {
            self.fence.close(at);
        }
    }

    /// Whether a close ran out of time at the confirmed cut `now`.
    /// The session warns of an abrupt close; the fallback stays queued.
    #[must_use]
    pub const fn abrupt(&self, now: u64) -> bool {
        self.fence.abrupt(now)
    }

    /// The newest image the writer holds: queued, in flight or durable. A
    /// restore compares its own cut against it to tell a rollback inside the
    /// confirmed timeline from a divergent one.
    #[must_use]
    pub fn newest(&self) -> Option<&Capture> {
        self.queued
            .as_ref()
            .map(|q| &q.capture)
            .or_else(|| self.flight.as_ref().map(|j| &j.capture))
            .or(self.durable.as_ref())
    }

    /// Whether [`Self::confirm`] could queue the cut ending at `cut`, so the
    /// session skips building images that would be dropped.
    #[must_use]
    pub fn wants(&self, cut: u64) -> bool {
        !self.detached && !self.ended && cut > self.last_cut && self.fence.publishes(cut)
    }

    /// Queue the images of the confirmed cut ending at `cut`.
    pub fn confirm(&mut self, cut: u64, capture: Capture) -> Confirm {
        if self.detached {
            return Confirm::Skipped(Skipped::Detached);
        }
        if self.ended {
            return Confirm::Skipped(Skipped::Ended);
        }
        if cut <= self.last_cut {
            return Confirm::Skipped(Skipped::Stale);
        }
        self.last_cut = cut;
        if !self.fence.publishes(cut) {
            return Confirm::Skipped(Skipped::Fenced);
        }
        if self
            .newest()
            .is_some_and(|newest| newest.same_content(&capture))
        {
            return Confirm::Skipped(Skipped::Clean);
        }
        // The newest image supersedes a queued one: every image is complete.
        self.queued = Some(Queued {
            capture,
            terminal: false,
        });
        Confirm::Queued
    }

    /// After a rewind inside one launch, stay attached, drop any queued future
    /// image, and queue the restored cut's images at once if they differ from
    /// the latest in-flight or durable image.
    pub fn confirm_restored(&mut self, cut: u64, capture: Capture) -> Confirm {
        if self.detached {
            return Confirm::Skipped(Skipped::Detached);
        }
        self.last_cut = cut;
        self.ended = false;
        self.fence.rolled_back(cut);
        if !self.fence.publishes(cut) {
            if self.queued.as_ref().is_some_and(|q| q.terminal) {
                self.queued = None;
            }
            return Confirm::Skipped(Skipped::Fenced);
        }
        let prev_queued = self.queued.take();
        if self
            .newest()
            .is_some_and(|newest| newest.same_content(&capture))
        {
            return Confirm::Skipped(Skipped::Clean);
        }
        if let Some(prev) = prev_queued
            && !prev.terminal
            && prev.capture.same_content(&capture)
        {
            self.queued = Some(prev);
            return Confirm::Skipped(Skipped::Clean);
        }
        self.queued = Some(Queued {
            capture,
            terminal: false,
        });
        Confirm::Queued
    }

    /// The terminal cut of a confirmed BIOS shutdown: the STOP halt happened
    /// at `halted` and `capture` holds everything up to the cut ending at
    /// `cut`, completed flash writes included. The writer ends here.
    pub fn terminal(&mut self, halted: u64, cut: u64, capture: Capture) -> Terminal {
        if self.detached {
            return Terminal::Skipped(Skipped::Detached);
        }
        if self.ended {
            return Terminal::Skipped(Skipped::Ended);
        }
        if !self.fence.accepts_shutdown(halted) {
            self.ended = true;
            return Terminal::Late;
        }
        self.ended = true;
        self.last_cut = self.last_cut.max(cut);
        if self.newest().is_some_and(|newest| newest == &capture) {
            return Terminal::Unchanged;
        }
        self.queued = Some(Queued {
            capture,
            terminal: true,
        });
        Terminal::Queued
    }

    /// A close that never saw its shutdown by the deadline tick: stop
    /// accepting images. The fallback already queued or durable stands.
    pub fn abandon(&mut self) {
        self.ended = true;
    }

    /// The next job to publish, or the one in flight again for a retry.
    pub fn next_job(&mut self) -> Option<&Job> {
        if self.flight.is_none() {
            let queued = self.queued.take()?;
            self.flight = Some(Job {
                id: self.next_job,
                expected: self.expected,
                retry: None,
                write_cart: queued.capture.cart.as_ref()
                    != self.durable.as_ref().and_then(|d| d.cart.as_ref()),
                capture: queued.capture,
                terminal: queued.terminal,
            });
            self.next_job += 1;
        }
        self.flight.as_ref()
    }

    /// Publish the next job through `store` and report its outcome. A failed
    /// write returns its error and leaves the job to be offered again.
    ///
    /// # Errors
    /// The file error of a transient failure.
    pub fn pump<F: Files>(&mut self, store: &mut Store<F>) -> Result<Pumped, FileError> {
        let Some(job) = self.next_job().cloned() else {
            return Ok(Pumped::Idle);
        };
        let result = store.commit(&job.commit());
        let error = match &result {
            Err(CommitError::Io { error, .. }) => Some(error.clone()),
            _ => None,
        };
        self.complete(job.id, Outcome::of(&result));
        match error {
            Some(error) => Err(error),
            None if self.detached => Ok(Pumped::Detached),
            None => Ok(Pumped::Committed),
        }
    }

    /// The host's report on job `id`. Returns whether it was the job in flight.
    pub fn complete(&mut self, id: u64, outcome: Outcome) -> bool {
        if self.flight.as_ref().is_none_or(|job| job.id != id) {
            return false;
        }
        match outcome {
            Outcome::Committed(done) => {
                if let Some(job) = self.flight.take() {
                    self.durable = Some(job.capture);
                }
                // Rebase successors only on this writer's own commit.
                self.expected = done.expected;
            }
            Outcome::Conflict => self.detach(),
            Outcome::Refused => {
                self.detach();
                self.notice = Some(Notice::Refused);
            }
            Outcome::Failed { attempt } => {
                if let Some(job) = self.flight.as_mut() {
                    job.retry = attempt.or(job.retry);
                }
            }
        }
        true
    }

    /// Keep both images private from now on, revoking queued authority.
    pub fn detach(&mut self) {
        if !self.detached {
            self.detached = true;
            self.notice = Some(Notice::Detached);
        }
        self.queued = None;
        self.flight = None;
    }

    /// A state was restored. Retained timelines keep ordinary confirmation.
    pub fn restore(&mut self, lineage: Lineage) {
        match lineage {
            Lineage::Foreign => self.detach(),
            Lineage::Retained { cut } => {
                if self.detached {
                    return;
                }
                // Only a queued terminal image is dropped. Confirmed images
                // stay queued: the deterministic timeline reproduces their
                // bytes and the next confirmed cut supersedes them.
                self.last_cut = cut;
                if self.queued.as_ref().is_some_and(|q| q.terminal) {
                    self.queued = None;
                }
                self.ended = false;
                self.fence.rolled_back(cut);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::{CartBody, tests::profile};
    use alloc::vec;

    fn cap(fill: u8) -> Capture {
        Capture {
            profile: profile(1, fill),
            cart: Some(CartBody {
                key: [3; 32],
                body: vec![fill],
            }),
        }
    }

    fn writer() -> Writer {
        Writer::new(Expected::default(), None)
    }

    fn done(w: &mut Writer, id: u64) -> Committed {
        let c = Committed {
            id: id + 1,
            expected: Expected {
                profile: id + 1,
                cart: id + 1,
            },
        };
        assert!(w.complete(id, Outcome::Committed(c)));
        c
    }

    #[test]
    fn only_newer_confirmed_dirty_cuts_queue_and_the_newest_wins() {
        let mut w = writer();
        assert_eq!(w.confirm(10, cap(1)), Confirm::Queued);
        assert_eq!(w.confirm(10, cap(2)), Confirm::Skipped(Skipped::Stale));
        assert_eq!(w.confirm(9, cap(2)), Confirm::Skipped(Skipped::Stale));
        assert_eq!(w.confirm(11, cap(1)), Confirm::Skipped(Skipped::Clean));
        assert_eq!(w.confirm(12, cap(2)), Confirm::Queued);
        // Nothing was written, so the queue holds only the newest image.
        assert_eq!(w.next_job().unwrap().capture, cap(2));
        assert_eq!(w.confirm(13, cap(2)), Confirm::Skipped(Skipped::Clean));
        // A clock-only change is clean, a RAM change is not.
        let mut moved = cap(2);
        moved.profile.rtc.phase += 5;
        moved.profile.anchor += 1;
        assert_eq!(w.confirm(14, moved), Confirm::Skipped(Skipped::Clean));
        let mut dirty = cap(2);
        dirty.profile.work[0] ^= 1;
        assert_eq!(w.confirm(15, dirty), Confirm::Queued);
    }

    #[test]
    fn a_job_carries_the_expected_heads_and_rebases_only_on_its_own_commit() {
        let mut w = Writer::new(
            Expected {
                profile: 4,
                cart: 2,
            },
            None,
        );
        w.confirm(1, cap(1));
        let job = w.next_job().unwrap().clone();
        assert_eq!(
            job.expected,
            Expected {
                profile: 4,
                cart: 2
            }
        );
        // A newer image queues behind the one in flight.
        w.confirm(2, cap(2));
        assert_eq!(w.next_job().unwrap().id, job.id, "still the same job");
        let c = done(&mut w, job.id);
        assert_eq!(w.durable().unwrap(), &cap(1));
        let next = w.next_job().unwrap();
        assert_eq!(next.expected, c.expected);
        assert_eq!(next.capture, cap(2));
        assert!(
            !w.complete(99, Outcome::Conflict),
            "an unknown job is ignored"
        );
        assert!(!w.detached());
    }

    #[test]
    fn a_transient_failure_re_offers_the_same_bytes_with_the_attempt() {
        let mut w = writer();
        w.confirm(1, cap(1));
        let id = w.next_job().unwrap().id;
        w.confirm(2, cap(2));
        let attempt = Attempt {
            id: 7,
            profile: [1; 32],
            cart: None,
        };
        assert!(w.complete(
            id,
            Outcome::Failed {
                attempt: Some(attempt)
            }
        ));
        let again = w.next_job().unwrap();
        assert_eq!((again.id, again.retry), (id, Some(attempt)));
        assert_eq!(
            again.capture,
            cap(1),
            "the captured bytes, not the newer cut"
        );
        assert!(w.complete(id, Outcome::Failed { attempt: None }));
        assert_eq!(
            w.next_job().unwrap().retry,
            Some(attempt),
            "the unknown outcome is kept"
        );
    }

    #[test]
    fn a_conflict_detaches_for_good_and_notifies_once() {
        let mut w = writer();
        w.confirm(1, cap(1));
        let id = w.next_job().unwrap().id;
        w.confirm(2, cap(2));
        assert!(w.complete(id, Outcome::Conflict));
        assert!(w.detached() && w.idle());
        assert_eq!(w.take_notice(), Some(Notice::Detached));
        assert_eq!(w.take_notice(), None);
        assert_eq!(w.confirm(3, cap(3)), Confirm::Skipped(Skipped::Detached));
        assert_eq!(
            w.terminal(4, 5, cap(4)),
            Terminal::Skipped(Skipped::Detached)
        );
        w.restore(Lineage::Retained { cut: 1 });
        assert!(w.detached(), "nothing reattaches");
        assert!(w.next_job().is_none());
    }

    #[test]
    fn a_refused_store_detaches_with_its_own_notice() {
        let mut w = writer();
        w.confirm(1, cap(1));
        let id = w.next_job().unwrap().id;
        assert!(w.complete(id, Outcome::Refused));
        assert!(w.detached());
        assert_eq!(w.take_notice(), Some(Notice::Refused));
    }

    #[test]
    fn a_foreign_restore_detaches_and_a_retained_one_discards_speculation() {
        let mut w = writer();
        w.confirm(10, cap(1));
        w.restore(Lineage::Retained { cut: 5 });
        assert!(!w.detached());
        // Ordinary confirmation continues from the restored cut.
        assert_eq!(w.confirm(6, cap(2)), Confirm::Queued);
        assert_eq!(w.next_job().unwrap().capture, cap(2));
        let mut w = writer();
        w.confirm(10, cap(1));
        w.restore(Lineage::Foreign);
        assert!(w.detached() && w.idle());
        assert_eq!(w.take_notice(), Some(Notice::Detached));
    }

    #[test]
    fn a_retained_restore_keeps_an_active_fence_unless_it_went_back_before_the_entry() {
        let mut w = writer();
        w.observe(100, Some(100));
        assert_eq!(w.fence().phase(), Phase::Marker);
        w.restore(Lineage::Retained { cut: 120 });
        assert_eq!(w.fence().phase(), Phase::Marker, "after the entry: kept");
        w.restore(Lineage::Retained { cut: 50 });
        assert_eq!(w.fence().phase(), Phase::Open, "before the entry: replayed");
        let mut w = writer();
        w.close(100);
        w.restore(Lineage::Retained { cut: 50 });
        assert_eq!(w.fence().phase(), Phase::Close, "a close is the session's");
    }

    #[test]
    fn a_marker_fences_and_keeps_the_last_cut_before_it_as_the_fallback() {
        let mut w = writer();
        w.observe(100, None);
        assert_eq!(w.confirm(100, cap(1)), Confirm::Queued);
        // The marker was written at tick 150; the cut at 200 has seen it.
        w.observe(200, Some(150));
        assert_eq!(w.fence().phase(), Phase::Marker);
        assert_eq!(w.confirm(200, cap(2)), Confirm::Skipped(Skipped::Fenced));
        assert_eq!(w.confirm(300, cap(3)), Confirm::Skipped(Skipped::Fenced));
        assert_eq!(w.next_job().unwrap().capture, cap(1), "the fallback stands");
        // A cut at the marker tick is still strictly before its effects.
        let mut edge = writer();
        edge.observe(150, Some(150));
        assert_eq!(edge.confirm(150, cap(1)), Confirm::Queued);
        assert_eq!(edge.confirm(151, cap(2)), Confirm::Skipped(Skipped::Fenced));
    }

    #[test]
    fn a_wake_write_or_the_timeout_lifts_the_marker_fence() {
        let mut w = writer();
        w.observe(200, Some(150));
        assert_eq!(w.confirm(300, cap(1)), Confirm::Skipped(Skipped::Fenced));
        w.observe(400, None);
        assert_eq!(w.fence().phase(), Phase::Open);
        assert_eq!(w.confirm(400, cap(1)), Confirm::Queued);
        // The timeout includes the deadline tick.
        let mut w = writer();
        let deadline = 150 + FENCE_TICKS;
        w.observe(200, Some(150));
        w.observe(deadline, Some(150));
        assert_eq!(w.fence().phase(), Phase::Marker);
        assert_eq!(
            w.confirm(deadline, cap(1)),
            Confirm::Skipped(Skipped::Fenced)
        );
        w.observe(deadline + 1, Some(150));
        assert_eq!(w.fence().phase(), Phase::Open);
        assert_eq!(w.confirm(deadline + 1, cap(2)), Confirm::Queued);
        // The same marker cannot fence again, a new one can.
        w.observe(deadline + 2, Some(150));
        assert_eq!(w.fence().phase(), Phase::Open);
        w.observe(deadline + 3, Some(deadline + 2));
        assert_eq!(w.fence().phase(), Phase::Marker);
    }

    #[test]
    fn a_confirmed_shutdown_queues_the_terminal_cut_and_ends_the_writer() {
        let mut w = writer();
        w.confirm(100, cap(1));
        w.observe(300, Some(150));
        assert_eq!(w.terminal(250, 300, cap(2)), Terminal::Queued);
        assert!(w.ended());
        assert_eq!(w.confirm(400, cap(3)), Confirm::Skipped(Skipped::Ended));
        let job = w.next_job().unwrap().clone();
        assert!(job.terminal);
        assert_eq!(job.capture, cap(2));
        assert!(!w.finished());
        done(&mut w, job.id);
        assert!(w.finished());
    }

    #[test]
    fn the_terminal_cut_always_writes_a_moved_clock_but_skips_identical_images() {
        let mut w = Writer::new(Expected::default(), Some(cap(1)));
        let mut moved = cap(1);
        moved.profile.anchor += 90;
        assert_eq!(w.terminal(10, 20, moved), Terminal::Queued);
        let mut same = Writer::new(Expected::default(), Some(cap(1)));
        assert_eq!(same.terminal(10, 20, cap(1)), Terminal::Unchanged);
        assert!(same.finished());
    }

    #[test]
    fn a_close_confirmed_on_the_deadline_tick_commits_and_one_tick_later_does_not() {
        for (offset, expect) in [(0, Terminal::Queued), (1, Terminal::Late)] {
            let mut w = writer();
            w.confirm(100, cap(1));
            w.observe(200, None);
            w.close(200);
            assert_eq!(w.fence().phase(), Phase::Close);
            assert_eq!(w.fence().deadline(), Some(200 + FENCE_TICKS));
            // Cuts after the request are fenced even if the guest ignores the press.
            assert_eq!(w.confirm(300, cap(2)), Confirm::Skipped(Skipped::Fenced));
            // Repeated requests and presses cannot move the deadline.
            w.close(500);
            assert_eq!(w.fence().deadline(), Some(200 + FENCE_TICKS));
            assert_eq!(
                w.terminal(
                    200 + FENCE_TICKS + offset,
                    200 + FENCE_TICKS + 1 + offset,
                    cap(3)
                ),
                expect
            );
            if expect == Terminal::Late {
                // Only the confirmed fallback reaches the disk.
                assert_eq!(w.next_job().unwrap().capture, cap(1));
                assert!(w.ended());
            }
        }
    }

    #[test]
    fn an_unconfirmed_close_is_abrupt_after_the_deadline_and_keeps_its_fallback() {
        let mut w = writer();
        w.confirm(100, cap(1));
        w.close(200);
        let deadline = 200 + FENCE_TICKS;
        assert!(!w.abrupt(deadline));
        assert!(w.abrupt(deadline + 1));
        w.observe(deadline + 5, None);
        assert_eq!(w.fence().phase(), Phase::Close, "a close never lifts");
        assert_eq!(
            w.confirm(deadline + 5, cap(2)),
            Confirm::Skipped(Skipped::Fenced)
        );
        w.abandon();
        assert_eq!(w.next_job().unwrap().capture, cap(1));
    }

    #[test]
    fn a_close_during_a_marker_fence_keeps_its_entry_and_takes_the_close_budget() {
        let mut w = writer();
        w.confirm(100, cap(1));
        w.observe(300, Some(150));
        w.close(400);
        assert_eq!(w.fence().phase(), Phase::Close);
        assert_eq!(w.fence().deadline(), Some(400 + FENCE_TICKS));
        // A wake write does not lift a close.
        w.observe(500, None);
        assert_eq!(w.fence().phase(), Phase::Close);
        assert_eq!(w.confirm(500, cap(2)), Confirm::Skipped(Skipped::Fenced));
        // The shutdown after the old marker deadline still counts under the close.
        let halted = 150 + FENCE_TICKS + 10;
        assert!(halted <= 400 + FENCE_TICKS);
        assert_eq!(w.terminal(halted, halted + 1, cap(3)), Terminal::Queued);
    }

    #[test]
    fn ordinary_presses_and_a_press_while_off_never_fence() {
        // Neither is reported to the writer: only a marker or a close is.
        let mut w = writer();
        w.observe(100, None);
        assert_eq!(w.fence().phase(), Phase::Open);
        assert_eq!(w.confirm(100, cap(1)), Confirm::Queued);
        assert_eq!(w.confirm(200, cap(2)), Confirm::Queued);
    }

    #[test]
    fn an_old_state_restored_after_another_game_saved_cannot_write() {
        // The writer of game A has the heads from its load. Game B advanced
        // the profile; A's next publication conflicts and detaches both.
        let mut a = Writer::new(
            Expected {
                profile: 1,
                cart: 1,
            },
            Some(cap(1)),
        );
        a.confirm(10, cap(2));
        let id = a.next_job().unwrap().id;
        assert!(a.complete(id, Outcome::Conflict));
        assert!(a.detached() && a.idle());
        // Detached, the durable images stay the last known good ones.
        assert_eq!(a.durable().unwrap(), &cap(1));
    }

    #[test]
    fn pump_commits_pairs_leaves_the_cart_head_for_profile_only_changes() {
        use crate::persist::{MemFiles, Store};
        let mut store = Store::new(MemFiles::default());
        let mut w = writer();
        assert_eq!(w.pump(&mut store), Ok(Pumped::Idle));
        w.confirm(1, cap(1));
        assert_eq!(w.pump(&mut store), Ok(Pumped::Committed));
        assert_eq!(
            w.expected(),
            Expected {
                profile: 1,
                cart: 1
            }
        );
        // Only the work RAM changed: a profile-only transaction.
        let mut ram = cap(1);
        ram.profile.work[0] ^= 1;
        w.confirm(2, ram);
        assert!(w.next_job().unwrap().capture.cart.is_some());
        assert!(!w.next_job().unwrap().write_cart);
        assert_eq!(w.pump(&mut store), Ok(Pumped::Committed));
        assert_eq!(
            w.expected(),
            Expected {
                profile: 2,
                cart: 1
            }
        );
        // A flash change writes both.
        w.confirm(3, cap(5));
        assert!(w.next_job().unwrap().write_cart);
        assert_eq!(w.pump(&mut store), Ok(Pumped::Committed));
        assert_eq!(
            w.expected(),
            Expected {
                profile: 3,
                cart: 3
            }
        );
        assert_eq!(w.pump(&mut store), Ok(Pumped::Idle));
    }

    #[test]
    fn pump_retries_a_failed_publication_and_detaches_on_a_competing_writer() {
        use crate::persist::{MemFiles, Store};
        let mut store = Store::new(MemFiles::default());
        let mut w = writer();
        w.confirm(1, cap(1));
        // The manifest write is lost after it landed: the retry recognizes it.
        store.files().fail_at = Some(3);
        store.files().lose_ack = true;
        assert!(w.pump(&mut store).is_err());
        assert!(!w.detached());
        store.files().fail_at = None;
        assert_eq!(w.pump(&mut store), Ok(Pumped::Committed));
        assert_eq!(
            w.expected(),
            Expected {
                profile: 1,
                cart: 1
            }
        );
        // A second session that loaded before this commit is stale.
        let mut stale = writer();
        stale.confirm(1, cap(9));
        let before = store.files().files.clone();
        assert_eq!(stale.pump(&mut store), Ok(Pumped::Detached));
        assert!(stale.detached() && stale.idle());
        assert_eq!(stale.take_notice(), Some(Notice::Detached));
        assert_eq!(store.files().files, before, "nothing was replaced");
        assert_eq!(
            stale.confirm(2, cap(8)),
            Confirm::Skipped(Skipped::Detached)
        );
        // A corrupt store is refused with its own notice and left alone.
        let mut refused = writer();
        refused.confirm(1, cap(7));
        store.files().files.insert(
            super::super::store::MANIFEST_NAME.into(),
            alloc::vec![1, 2, 3],
        );
        assert_eq!(refused.pump(&mut store), Ok(Pumped::Detached));
        assert_eq!(refused.take_notice(), Some(Notice::Refused));
    }

    #[test]
    fn confirm_restored_handles_queued_future_in_flight_and_matching_cuts() {
        // 1. Queued future save replaced when rewinding to durable or an earlier image.
        let mut w = writer();
        assert_eq!(w.confirm(10, cap(1)), Confirm::Queued);
        let id = w.next_job().unwrap().id;
        done(&mut w, id);
        assert_eq!(w.confirm(20, cap(2)), Confirm::Queued);
        assert_eq!(
            w.confirm_restored(10, cap(1)),
            Confirm::Skipped(Skipped::Clean)
        );
        assert!(w.next_job().is_none());

        assert_eq!(w.confirm(20, cap(2)), Confirm::Queued);
        assert_eq!(w.confirm_restored(15, cap(3)), Confirm::Queued);
        let job = w.next_job().unwrap();
        assert_eq!(job.capture.profile.work[0], 3);
        let id = job.id;
        done(&mut w, id);
        assert!(w.next_job().is_none());

        // 2. Rewind to a cut equal to the queued image does not write twice.
        assert_eq!(w.confirm(30, cap(4)), Confirm::Queued);
        assert_eq!(
            w.confirm_restored(30, cap(4)),
            Confirm::Skipped(Skipped::Clean)
        );
        let job = w.next_job().unwrap();
        assert_eq!(job.capture.profile.work[0], 4);
        let id = job.id;
        done(&mut w, id);
        assert!(w.next_job().is_none());

        // 3. In-flight offer stays in flight; restored image queues behind it.
        assert_eq!(w.confirm(40, cap(5)), Confirm::Queued);
        let flight_id = w.next_job().unwrap().id;
        assert_eq!(w.confirm_restored(30, cap(4)), Confirm::Queued);
        // Same in-flight offer keeps its id until acknowledged.
        assert_eq!(w.next_job().unwrap().id, flight_id);
        done(&mut w, flight_id);
        let restored = w.next_job().unwrap();
        assert_eq!(restored.capture.profile.work[0], 4);
        let restored_id = restored.id;
        done(&mut w, restored_id);
        assert!(w.next_job().is_none());

        // Rewinding to the same image already in flight queues nothing extra.
        assert_eq!(w.confirm(50, cap(6)), Confirm::Queued);
        let flight_id = w.next_job().unwrap().id;
        assert_eq!(
            w.confirm_restored(50, cap(6)),
            Confirm::Skipped(Skipped::Clean)
        );
        done(&mut w, flight_id);
        assert!(w.next_job().is_none());
    }
}
