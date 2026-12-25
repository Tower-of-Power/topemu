// SPDX-License-Identifier: MPL-2.0
//! Confirmed-only, generation-checked writer state machine for Neo Geo durable
//! storage (ADR-0021 "Durable storage", plan D9).
//!
//! Pure state machine: zero wall-clock reads, zero filesystem access, zero
//! threads. Callers capture images from confirmed cuts, offer [`Job`]s to a
//! store (or call [`Writer::pump`]), and report [`Outcome`]s back.
use super::{
    CabinetBody, Capture, CardBody, CardId, CartRamBody, CartRamKey,
    store::{Attempt, Commit, CommitError, Committed, Expected, FileError, Files, Store},
};
use alloc::{collections::BTreeMap, vec::Vec};

/// Relationship between a restored savestate and the writer's confirmed timeline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Lineage {
    /// A private rollback or run-ahead restore back to a cut on this session's
    /// confirmed timeline: speculation is discarded and confirmation continues.
    Retained { cut: u64 },
    /// An old savestate across launches, a replay, or any state with uncertain
    /// provenance (even when bytes happen to match).
    Foreign,
}

/// One-shot user notification from the writer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Notice {
    /// Every durable key is now session-private until the machine is reopened.
    Detached,
    /// The store was corrupt and left untouched; every key is now session-private.
    Refused,
}

/// Why a confirmed cut was not queued.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Skipped {
    Detached,
    /// Cut is not strictly newer than the last confirmed cut.
    Stale,
    /// Guest-visible contents equal the newest accepted image for every key.
    Clean,
}

/// Outcome of [`Writer::confirm`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Confirm {
    Queued,
    Skipped(Skipped),
}

/// Outcome of [`Writer::pump`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pumped {
    Idle,
    Committed,
    /// Conflict or corrupt store: every key of the session is now detached.
    Detached,
}

/// One immutable transaction offered to the host. Re-offered verbatim on retry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Job {
    pub id: u64,
    pub cabinet: Option<CabinetBody>,
    pub card: Option<CardBody>,
    /// Sorted by [`CartRamKey`] with unique keys.
    pub cart_rams: Vec<CartRamBody>,
    pub expected: Expected,
    pub retry: Option<Attempt>,
}

impl Job {
    /// View this job as a [`Commit`] for [`Store::commit`].
    #[must_use]
    pub fn commit(&self) -> Commit<'_> {
        Commit {
            cabinet: self.cabinet.as_ref(),
            card: self.card.as_ref(),
            cart_rams: &self.cart_rams,
            expected: &self.expected,
            retry: self.retry.as_ref(),
        }
    }
}

/// Result reported by the host for an in-flight [`Job`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    Committed(Committed),
    /// Another writer advanced at least one head. Detaches every key.
    Conflict,
    /// Store is corrupt and untouched. Detaches every key with [`Notice::Refused`].
    Refused,
    /// Transient I/O error. Re-offer the exact same captured bytes.
    Failed {
        attempt: Option<Attempt>,
    },
}

impl Outcome {
    /// Translate a [`Store::commit`] result into a writer [`Outcome`].
    #[must_use]
    pub fn of(result: &Result<Committed, CommitError>) -> Self {
        match result {
            Ok(done) => Self::Committed(done.clone()),
            Err(CommitError::Conflict) => Self::Conflict,
            Err(CommitError::Corrupt) => Self::Refused,
            Err(CommitError::Io { attempt, .. }) => Self::Failed {
                attempt: attempt.clone(),
            },
        }
    }
}

/// Last known durable image per key.
#[derive(Clone, Debug, Default)]
pub struct DurableBaseline {
    pub cabinet: Option<CabinetBody>,
    pub cards: BTreeMap<CardId, CardBody>,
    pub cart_rams: BTreeMap<CartRamKey, CartRamBody>,
}

/// Confirmed-only, generation-checked writer covering all durable keys of one
/// Neo Geo session (cabinet, memory cards, and cartridge battery RAMs).
///
/// A conflict, corrupt store, or foreign restore detaches **every** key of the
/// session atomically.
#[derive(Clone, Debug)]
pub struct Writer {
    expected: Expected,
    durable: DurableBaseline,
    queued_cabinet: Option<CabinetBody>,
    queued_cards: BTreeMap<CardId, CardBody>,
    queued_cart_rams: BTreeMap<CartRamKey, CartRamBody>,
    flight: Option<Job>,
    last_cut: u64,
    detached: bool,
    /// The next cabinet is written even if its memory is unchanged.
    cabinet_touched: bool,
    notice: Option<Notice>,
    next_job: u64,
}

impl Writer {
    /// Create a writer seeded with the heads and decoded durable images from load.
    #[must_use]
    pub const fn new(expected: Expected, durable: DurableBaseline) -> Self {
        Self {
            expected,
            durable,
            queued_cabinet: None,
            queued_cards: BTreeMap::new(),
            queued_cart_rams: BTreeMap::new(),
            flight: None,
            last_cut: 0,
            detached: false,
            cabinet_touched: false,
            notice: None,
            next_job: 0,
        }
    }

    #[must_use]
    pub const fn expected(&self) -> &Expected {
        &self.expected
    }

    #[must_use]
    pub const fn durable(&self) -> &DurableBaseline {
        &self.durable
    }

    #[must_use]
    pub const fn detached(&self) -> bool {
        self.detached
    }

    #[must_use]
    pub fn idle(&self) -> bool {
        self.flight.is_none()
            && self.queued_cabinet.is_none()
            && self.queued_cards.is_empty()
            && self.queued_cart_rams.is_empty()
    }

    pub fn take_notice(&mut self) -> Option<Notice> {
        self.notice.take()
    }

    /// Make the cabinet dirty: the guest or the player set its calendar.
    pub const fn touch_cabinet(&mut self) {
        self.cabinet_touched = true;
    }

    /// Register a newly mounted memory card's head generation and optional
    /// durable snapshot (without disturbing any other card's queued writes).
    pub fn track_card(&mut self, id: CardId, head: u64, durable: Option<CardBody>) {
        if self.detached {
            return;
        }
        self.expected.cards.entry(id).or_insert(head);
        if let Some(body) = durable {
            self.durable.cards.entry(id).or_insert(body);
        }
    }

    /// Latest known confirmed, in-flight or durable image for `card`.
    #[must_use]
    pub fn newest_card(&self, card: &CardId) -> Option<&CardBody> {
        self.queued_cards
            .get(card)
            .or_else(|| {
                self.flight
                    .as_ref()?
                    .card
                    .as_ref()
                    .filter(|c| &c.id == card)
            })
            .or_else(|| self.durable.cards.get(card))
    }

    /// Latest known confirmed, in-flight or durable cabinet image.
    #[must_use]
    pub fn newest_cabinet(&self) -> Option<&CabinetBody> {
        self.queued_cabinet
            .as_ref()
            .or_else(|| self.flight.as_ref().and_then(|j| j.cabinet.as_ref()))
            .or(self.durable.cabinet.as_ref())
    }

    /// Latest known confirmed, in-flight or durable image for cartridge RAM `key`.
    #[must_use]
    pub fn newest_cart_ram(&self, key: &CartRamKey) -> Option<&CartRamBody> {
        self.queued_cart_rams
            .get(key)
            .or_else(|| {
                self.flight
                    .as_ref()?
                    .cart_rams
                    .iter()
                    .find(|r| &r.key == key)
            })
            .or_else(|| self.durable.cart_rams.get(key))
    }

    /// Whether a confirmed cut at `cut` would be accepted (used by the session
    /// to avoid cloning unchanged/detached buffers).
    #[must_use]
    pub const fn wants(&self, cut: u64) -> bool {
        !self.detached && cut > self.last_cut
    }

    /// Queue any dirty durable images captured from the confirmed cut `cut`.
    pub fn confirm(&mut self, cut: u64, capture: Capture) -> Confirm {
        if self.detached {
            return Confirm::Skipped(Skipped::Detached);
        }
        if cut <= self.last_cut {
            return Confirm::Skipped(Skipped::Stale);
        }
        self.last_cut = cut;
        self.queue_capture(capture)
    }

    /// After a rewind inside one launch, replace any queued future images with
    /// the restored cut's images and keep the writer attached.
    pub fn confirm_restored(&mut self, cut: u64, capture: Capture) -> Confirm {
        if self.detached {
            return Confirm::Skipped(Skipped::Detached);
        }
        self.last_cut = cut;
        self.queued_cabinet = None;
        self.queued_cards.clear();
        self.queued_cart_rams.clear();
        self.queue_capture(capture)
    }

    fn queue_capture(&mut self, capture: Capture) -> Confirm {
        let mut dirty = false;
        if let Some(cabinet) = capture.cabinet {
            let clean = !self.cabinet_touched
                && self
                    .newest_cabinet()
                    .is_some_and(|prev| prev.same_content(&cabinet));
            if !clean {
                self.cabinet_touched = false;
                self.queued_cabinet = Some(cabinet);
                dirty = true;
            }
        }
        if let Some(card) = capture.card {
            let clean = self.newest_card(&card.id).is_some_and(|prev| prev == &card);
            if !clean {
                self.queued_cards.insert(card.id, card);
                dirty = true;
            }
        }
        for ram in capture.cart_rams {
            let clean = self
                .newest_cart_ram(&ram.key)
                .is_some_and(|prev| prev == &ram);
            if !clean {
                self.queued_cart_rams.insert(ram.key, ram);
                dirty = true;
            }
        }
        if dirty {
            Confirm::Queued
        } else {
            Confirm::Skipped(Skipped::Clean)
        }
    }

    /// Offer the next transaction to publish, or re-offer the in-flight job on retry.
    ///
    /// At most one memory card is carried per transaction; if multiple cards
    /// have queued updates (e.g. after ejecting card A and saving to card B),
    /// the remaining cards stay queued for the following transaction.
    pub fn next_job(&mut self) -> Option<&Job> {
        if self.detached {
            return None;
        }
        if self.flight.is_none() {
            let cabinet = self.queued_cabinet.take();
            let card = self.queued_cards.pop_first().map(|(_, body)| body);
            let cart_rams: Vec<CartRamBody> = core::mem::take(&mut self.queued_cart_rams)
                .into_values()
                .collect();
            if cabinet.is_none() && card.is_none() && cart_rams.is_empty() {
                return None;
            }
            let id = self.next_job;
            self.next_job = self.next_job.wrapping_add(1);
            self.flight = Some(Job {
                id,
                cabinet,
                card,
                cart_rams,
                expected: self.expected.clone(),
                retry: None,
            });
        }
        self.flight.as_ref()
    }

    /// Publish the next job through `store` and acknowledge its outcome.
    ///
    /// # Errors
    /// Returns [`FileError`] on a transient I/O failure (the job stays in
    /// flight with its exact captured bytes for retry).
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

    /// Acknowledge the host's report for job `id`. Returns `false` if `id` does
    /// not match the job currently in flight.
    pub fn complete(&mut self, id: u64, outcome: Outcome) -> bool {
        if self.flight.as_ref().is_none_or(|job| job.id != id) {
            return false;
        }
        match outcome {
            Outcome::Committed(done) => {
                if let Some(job) = self.flight.take() {
                    // Rebase only the keys this job actually committed, so a
                    // card registered while the job was in flight keeps its head.
                    if let Some(cab) = job.cabinet {
                        self.expected.cabinet = Some((cab.id, done.id));
                        self.durable.cabinet = Some(cab);
                    }
                    if let Some(card) = job.card {
                        self.expected.cards.insert(card.id, done.id);
                        self.durable.cards.insert(card.id, card);
                    }
                    for ram in job.cart_rams {
                        self.expected.cart_rams.insert(ram.key, done.id);
                        self.durable.cart_rams.insert(ram.key, ram);
                    }
                }
            }
            Outcome::Conflict => self.detach(),
            Outcome::Refused => {
                self.detach();
                self.notice = Some(Notice::Refused);
            }
            Outcome::Failed { attempt } => {
                if let (Some(job), Some(attempt)) = (self.flight.as_mut(), attempt) {
                    job.retry = Some(attempt);
                }
            }
        }
        true
    }

    /// Detach every key of the session permanently and drop pending authority.
    pub fn detach(&mut self) {
        if !self.detached {
            self.detached = true;
            self.notice = Some(Notice::Detached);
        }
        self.queued_cabinet = None;
        self.queued_cards.clear();
        self.queued_cart_rams.clear();
        self.flight = None;
    }

    /// Notify the writer of a savestate restore.
    ///
    /// A [`Lineage::Foreign`] restore detaches every key permanently. A
    /// [`Lineage::Retained`] rollback or run-ahead restore preserves ordinary
    /// confirmation from `cut`.
    pub fn restore(&mut self, lineage: Lineage) {
        match lineage {
            Lineage::Foreign => self.detach(),
            Lineage::Retained { cut } => {
                if self.detached {
                    return;
                }
                self.last_cut = cut;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::neogeo_persist::{
        CabinetId, CartRamKey,
        tests::{cabinet, card},
    };
    use alloc::vec;

    fn cap(cab_fill: u8, card_id: u8, card_fill: u8) -> Capture {
        Capture {
            cabinet: Some(cabinet(1, 0xaa, cab_fill)),
            card: Some(card(card_id, card_fill, false)),
            cart_rams: Vec::new(),
        }
    }

    #[test]
    fn only_newer_dirty_confirmed_cuts_queue_and_rebase_on_commit() {
        let mut w = Writer::new(Expected::default(), DurableBaseline::default());
        assert_eq!(w.confirm(10, cap(1, 2, 1)), Confirm::Queued);
        assert_eq!(
            w.confirm(10, cap(2, 2, 2)),
            Confirm::Skipped(Skipped::Stale)
        );
        assert_eq!(w.confirm(9, cap(2, 2, 2)), Confirm::Skipped(Skipped::Stale));
        assert_eq!(
            w.confirm(11, cap(1, 2, 1)),
            Confirm::Skipped(Skipped::Clean)
        );
        assert_eq!(w.confirm(12, cap(2, 2, 2)), Confirm::Queued);

        let job = w.next_job().unwrap().clone();
        assert_eq!(job.cabinet.as_ref().unwrap().backup[0], 2);
        assert_eq!(job.card.as_ref().unwrap().bytes[0], 2);

        // Stale ack is ignored.
        assert!(!w.complete(job.id + 99, Outcome::Conflict));
        assert!(!w.detached());

        // Newer cut queues behind the in-flight job.
        assert_eq!(w.confirm(13, cap(3, 2, 3)), Confirm::Queued);
        assert_eq!(w.next_job().unwrap().id, job.id);

        let mut next_exp = Expected {
            cabinet: Some((CabinetId([1; 16]), 5)),
            cards: BTreeMap::new(),
            cart_rams: BTreeMap::new(),
        };
        next_exp.cards.insert(CardId([2; 16]), 5);
        assert!(w.complete(
            job.id,
            Outcome::Committed(Committed {
                id: 5,
                expected: next_exp.clone(),
            })
        ));
        assert_eq!(w.expected(), &next_exp);
        let next = w.next_job().unwrap();
        assert_eq!(next.expected, next_exp);
        assert_eq!(next.cabinet.as_ref().unwrap().backup[0], 3);
    }

    #[test]
    fn transient_failure_re_offers_captured_bytes_and_preserves_attempt() {
        let mut w = Writer::new(Expected::default(), DurableBaseline::default());
        let mut first = cap(1, 2, 1);
        first.cabinet.as_mut().unwrap().anchor = 1_000;
        assert_eq!(w.confirm(1, first.clone()), Confirm::Queued);
        let id = w.next_job().unwrap().id;
        let mut newer = cap(9, 2, 9);
        newer.cabinet.as_mut().unwrap().anchor = 2_000;
        assert_eq!(w.confirm(2, newer), Confirm::Queued);

        let attempt = Attempt {
            id: 4,
            cabinet: Some((CabinetId([1; 16]), [1; 32])),
            card: Some((CardId([2; 16]), [2; 32])),
            cart_rams: Vec::new(),
        };
        assert!(w.complete(
            id,
            Outcome::Failed {
                attempt: Some(attempt.clone())
            }
        ));
        let retry = w.next_job().unwrap();
        assert_eq!(retry.id, id);
        assert_eq!(retry.retry, Some(attempt.clone()));
        assert_eq!(
            retry.cabinet.as_ref().unwrap().anchor,
            1_000,
            "anchor is never re-sampled on retry"
        );
        assert!(w.complete(id, Outcome::Failed { attempt: None }));
        assert_eq!(
            w.next_job().unwrap().retry,
            Some(attempt),
            "unknown outcome is retained"
        );
    }

    #[test]
    fn conflict_and_foreign_restore_detach_every_key_permanently() {
        let mut w = Writer::new(Expected::default(), DurableBaseline::default());
        let mut c = cap(1, 2, 1);
        c.cart_rams.push(CartRamBody {
            key: CartRamKey([7; 32]),
            bytes: vec![0xaa; 8],
        });
        assert_eq!(w.confirm(1, c), Confirm::Queued);
        let id = w.next_job().unwrap().id;
        assert!(w.complete(id, Outcome::Conflict));
        assert!(w.detached() && w.idle());
        assert_eq!(w.take_notice(), Some(Notice::Detached));
        assert_eq!(w.take_notice(), None);
        w.restore(Lineage::Retained { cut: 0 });
        assert!(w.detached(), "nothing reattaches");
        assert_eq!(
            w.confirm(2, cap(2, 2, 2)),
            Confirm::Skipped(Skipped::Detached)
        );
        assert!(w.next_job().is_none());
    }

    #[test]
    fn retained_restore_discards_speculation_and_keeps_confirmation() {
        let mut w = Writer::new(Expected::default(), DurableBaseline::default());
        assert_eq!(w.confirm(10, cap(1, 2, 1)), Confirm::Queued);
        w.restore(Lineage::Retained { cut: 5 });
        assert!(!w.detached());
        assert_eq!(w.confirm(6, cap(2, 2, 2)), Confirm::Queued);
        assert_eq!(w.next_job().unwrap().cabinet.as_ref().unwrap().backup[0], 2);
    }

    #[test]
    fn confirm_restored_handles_queued_future_in_flight_and_matching_cuts() {
        let committed = |id: u64| {
            let mut expected = Expected {
                cabinet: Some((CabinetId([1; 16]), id)),
                cards: BTreeMap::new(),
                cart_rams: BTreeMap::new(),
            };
            expected.cards.insert(CardId([2; 16]), id);
            Outcome::Committed(Committed { id, expected })
        };

        // 1. Queued future save is dropped when rewinding back to durable.
        let mut w = Writer::new(Expected::default(), DurableBaseline::default());
        assert_eq!(w.confirm(10, cap(1, 2, 1)), Confirm::Queued);
        let id = w.next_job().unwrap().id;
        assert!(w.complete(id, committed(1)));
        assert_eq!(w.confirm(20, cap(2, 2, 2)), Confirm::Queued);
        assert_eq!(
            w.confirm_restored(10, cap(1, 2, 1)),
            Confirm::Skipped(Skipped::Clean)
        );
        assert!(w.next_job().is_none());

        // 2. Rewind to a cut equal to the queued image writes it once.
        assert_eq!(w.confirm(20, cap(2, 2, 2)), Confirm::Queued);
        assert_eq!(w.confirm_restored(20, cap(2, 2, 2)), Confirm::Queued);
        let job = w.next_job().unwrap();
        assert_eq!(job.cabinet.as_ref().unwrap().backup[0], 2);
        let id = job.id;
        assert!(w.complete(id, committed(2)));
        assert!(w.next_job().is_none());

        // 3. In-flight offer stays in flight; restored image queues behind it.
        assert_eq!(w.confirm(30, cap(3, 2, 3)), Confirm::Queued);
        let flight_id = w.next_job().unwrap().id;
        assert_eq!(w.confirm_restored(20, cap(2, 2, 2)), Confirm::Queued);
        assert_eq!(w.next_job().unwrap().id, flight_id);
        assert!(w.complete(flight_id, committed(3)));
        let restored = w.next_job().unwrap();
        assert_eq!(restored.cabinet.as_ref().unwrap().backup[0], 2);
        let restored_id = restored.id;
        assert!(w.complete(restored_id, committed(4)));
        assert!(w.next_job().is_none());
    }
}
