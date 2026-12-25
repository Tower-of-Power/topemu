// SPDX-License-Identifier: MPL-2.0
//! The rewind history of a native session (ADR-0071 §3): one mirror of the
//! newest cut, and one record for each step back from it. A capture costs what
//! the field changed, whatever the size of the machine.
use alloc::{boxed::Box, collections::VecDeque, sync::Arc, vec::Vec};

use top_core::{Composition, Slot, System, UndoRecord};
use top_host_api::{StateError, Time};
use top_state::{PAGE, Stateful};

use crate::{
    RewindCapture, RewindCounters, RewindResult,
    rewind::{Payload, RewindPicture},
    sealed::SealedPicture,
    state::positional_error,
};

/// A kept cut. The mark tells a worker's result which cut it belongs to.
struct Cut<P> {
    at: Time,
    /// The session's number for it.
    index: u64,
    picture: Option<Arc<P>>,
    mark: Arc<()>,
}

/// Every so many cuts there is also one joined record that leads back over all
/// of them, so that going back far takes few records. Longest first, and each a
/// multiple of the next.
const LEAPS: [usize; 3] = [64, 16, 4];

/// A record, with its bytes apart so that they can be packed.
#[derive(Clone)]
struct Way {
    record: Arc<UndoRecord>,
    payload: Payload,
}

impl Way {
    fn len(&self) -> usize {
        size_of::<UndoRecord>() + self.record.retained_bytes() + self.payload.len()
    }

    /// The record with its bytes packed.
    fn closed(mut record: UndoRecord) -> Self {
        let raw = record.take_bytes().into_boxed_slice();
        let len = raw.len();
        let payload = match pack(&raw) {
            Some(packed) => Payload::Packed(Arc::new(packed), len),
            None => Payload::Raw(Arc::new(raw)),
        };
        let record = Arc::new(record);
        Self { record, payload }
    }

    /// The record with its bytes in place.
    fn open(self) -> Result<UndoRecord, StateError> {
        let bytes = match self.payload {
            Payload::Raw(bytes) => {
                Arc::try_unwrap(bytes).unwrap_or_else(|shared| (*shared).clone())
            }
            Payload::Packed(bytes, len) => unpack(&bytes, len)?,
        };
        let mut record = Arc::unwrap_or_clone(self.record);
        record
            .put_bytes(bytes.into_vec())
            .map_err(positional_error)?;
        Ok(record)
    }
}

/// One record in place of the `span` newest ones up to a cut.
pub(crate) struct Leap {
    span: usize,
    way: Way,
}

/// The records that make the leaps of one cut, newest first, each with the
/// number of cuts it leads back. The worker joins them.
pub(crate) struct LeapJob(Vec<(usize, Way)>);

impl LeapJob {
    /// Shortest first. A record that does not unpack ends the work.
    pub(crate) fn run(self) -> Vec<Leap> {
        let mut leaps = Vec::new();
        let mut joined: Option<UndoRecord> = None;
        let mut span = 0;
        for (len, way) in self.0 {
            let Ok(record) = way.open() else { break };
            let all = match joined {
                None => record,
                Some(newer) => match newer.join(&record) {
                    Ok(all) => all,
                    Err(_) => break,
                },
            };
            span += len;
            if LEAPS.contains(&span) {
                let way = Way::closed(all.clone());
                leaps.push(Leap { span, way });
            }
            joined = Some(all);
        }
        leaps
    }
}

/// The way back to `cut` from the cut after it.
struct Step<P> {
    cut: Cut<P>,
    way: Way,
    /// Shortest first.
    leaps: Vec<Leap>,
}

impl<P: RewindPicture> Cut<P> {
    fn picture_len(&self) -> usize {
        self.picture.as_ref().map_or(0, |p| p.retained_bytes())
    }
}

impl<P: RewindPicture> Step<P> {
    /// The way that leads furthest back, but not over more than `steps` cuts.
    fn longest(&self, steps: usize) -> (usize, &Way) {
        let leap = self.leaps.iter().rev().find(|leap| leap.span <= steps);
        leap.map_or((1, &self.way), |leap| (leap.span, &leap.way))
    }

    fn len(&self) -> usize {
        size_of::<Self>()
            + self.way.len()
            + self.leaps.iter().map(|leap| leap.way.len()).sum::<usize>()
            + self.cut.picture_len()
    }
}

pub(crate) struct History<S: Stateful, P = SealedPicture> {
    mirror: Slot<S>,
    /// The cut that the mirror holds. `None` when no cut is kept: the mirror
    /// then only saves the next capture a full copy.
    newest: Option<Cut<P>>,
    /// Oldest first.
    steps: VecDeque<Step<P>>,
    /// Bytes of all the steps.
    held: usize,
    /// How many steps have left at the old end. It places the leaps.
    dropped: usize,
    byte_limit: usize,
    field_limit: usize,
    memory_limited: bool,
    counters: RewindCounters,
}

/// The slot from which a run that stops goes back to its start (ADR-0071 §3.3).
/// A confirmed run uses the mirror, which already holds nearly all of it. A
/// hidden run, or one without rewind, needs a slot of its own. That one stays
/// for the next hidden run: a new one would copy the whole machine again. The
/// session drops it when rewind or run-ahead changes.
pub(crate) fn recovery_point<'a, C: Composition, P: RewindPicture>(
    history: &'a mut Option<History<C::Machine, P>>,
    own: &'a mut Option<Box<Slot<C::Machine>>>,
    system: &System<C>,
    confirmed: bool,
) -> &'a mut Slot<C::Machine> {
    match history {
        Some(history) if confirmed => history.recovery(),
        _ => own.get_or_insert_with(|| Box::new(system.slot())),
    }
}

impl<S: Stateful, P: RewindPicture> History<S, P> {
    pub(crate) fn new<C: Composition<Machine = S>>(
        system: &System<C>,
        byte_limit: usize,
        field_limit: usize,
    ) -> Self {
        Self {
            mirror: system.slot(),
            newest: None,
            steps: VecDeque::new(),
            held: 0,
            dropped: 0,
            byte_limit,
            field_limit,
            memory_limited: false,
            counters: RewindCounters::default(),
        }
    }

    /// New limits, with the part of the history that fits them.
    pub(crate) fn set_limits(&mut self, byte_limit: usize, field_limit: usize) {
        if byte_limit > self.byte_limit {
            self.memory_limited = false;
        }
        self.byte_limit = byte_limit;
        self.field_limit = field_limit;
        self.trim();
    }

    /// Drop every kept cut. The mirror stays, so the next capture copies only
    /// what changed since the last one.
    pub(crate) fn forget(&mut self) {
        self.newest = None;
        self.mirror.release();
        self.steps.clear();
        self.held = 0;
        self.dropped = 0;
        self.memory_limited = false;
        self.counters.picture_bytes = 0;
    }

    /// Start again with a machine that was built anew. The mirror of the old
    /// one does not fit it.
    pub(crate) fn restart<C: Composition<Machine = S>>(&mut self, system: &System<C>) {
        self.forget();
        self.mirror = system.slot();
    }

    /// The mirror, for saves of confirmed cuts between two captures. The newest
    /// kept cut stays within reach (M2).
    pub(crate) fn recovery(&mut self) -> &mut Slot<S> {
        if self.newest.is_some() {
            self.mirror.hold();
        }
        &mut self.mirror
    }

    /// Kept cuts, oldest first.
    pub(crate) fn cuts(&self) -> impl DoubleEndedIterator<Item = Time> {
        let older = self.steps.iter().map(|step| step.cut.at);
        older.chain(self.newest.iter().map(|cut| cut.at))
    }

    /// Bytes of host memory that the history takes.
    fn bytes(&self) -> usize {
        self.mirror.committed_pages() * PAGE
            + self.mirror.held_bytes()
            + self.newest.as_ref().map_or(0, Cut::picture_len)
            + self.held
    }

    /// Kept cuts, the memory they take, and whether the byte limit has
    /// shortened the history.
    pub(crate) fn usage(&self) -> (usize, usize, bool) {
        (self.cuts().count(), self.bytes(), self.memory_limited)
    }

    pub(crate) fn ends_at(&self, cut: Time) -> bool {
        self.newest.as_ref().is_some_and(|newest| newest.at == cut)
    }

    /// Kept cuts before the machine's present one.
    pub(crate) fn available(&self, live: Time) -> usize {
        let older = self.cuts().count() - usize::from(self.ends_at(live));
        older.min(self.field_limit)
    }

    /// The kept cut that is `count` before the present one. That is never the
    /// present one itself.
    pub(crate) fn before(&self, live: Time, count: usize) -> Option<Time> {
        if count == 0 || count > self.available(live) {
            return None;
        }
        let skip = usize::from(self.ends_at(live));
        self.cuts().rev().nth(count + skip - 1)
    }

    /// Keep the present cut. The result can be packed on another thread; the
    /// history does not need it. `None` when the limit has no room for the
    /// mirror.
    pub(crate) fn capture<C: Composition<Machine = S>>(
        &mut self,
        system: &mut System<C>,
        picture: Option<Arc<P>>,
    ) -> Result<Option<RewindCapture>, StateError> {
        self.capture_numbered(system, 0, picture)
    }

    /// [`Self::capture`] for a session whose field numbers do not follow from
    /// the cut. [`Self::index`] gives the number back.
    pub(crate) fn capture_numbered<C: Composition<Machine = S>>(
        &mut self,
        system: &mut System<C>,
        index: u64,
        picture: Option<Arc<P>>,
    ) -> Result<Option<RewindCapture>, StateError> {
        let cut = Cut {
            at: system.cut(),
            index,
            picture,
            mark: Arc::default(),
        };
        if let Some(older) = self.newest.take() {
            let mut record = match system.save_with_undo(&mut self.mirror) {
                Ok(record) => record,
                Err(error) => {
                    self.newest = Some(older);
                    return Err(positional_error(error));
                }
            };
            let raw = Arc::new(record.take_bytes().into_boxed_slice());
            self.counters.captured(false, raw.len());
            let step = Step {
                cut: older,
                way: Way {
                    record: Arc::new(record),
                    payload: Payload::Raw(raw),
                },
                leaps: Vec::new(),
            };
            self.held += step.len();
            self.steps.push_back(step);
        } else {
            system.save(&mut self.mirror).map_err(positional_error)?;
            let bytes = self.mirror.committed_pages() * PAGE;
            self.counters.captured(true, bytes);
        }
        self.counters.picture_bytes += cut.picture_len();
        self.newest = Some(cut);
        if self.steps.len() >= self.field_limit {
            self.memory_limited = false;
        }
        if self.trim() > self.byte_limit {
            self.restart(system);
            self.memory_limited = true;
            return Ok(None);
        }
        Ok(self.latest_capture())
    }

    /// The worker's job for the newest cut, also when a session that captures
    /// its own fields asks for it later. `None` when its bytes are packed.
    pub(crate) fn latest_capture(&self) -> Option<RewindCapture> {
        let cut = self.newest.as_ref()?;
        let raw = match self.steps.back().map(|step| &step.way.payload) {
            None => Arc::default(),
            Some(Payload::Raw(raw)) => Arc::clone(raw),
            Some(Payload::Packed(..)) => return None,
        };
        let picture = cut.picture.as_ref().and_then(|picture| picture.unpacked());
        let tag = (Arc::clone(&cut.mark), cut.at);
        let capture = RewindCapture::new(tag, raw, picture, self.counters, pack);
        Some(capture.with_leap(self.leap_job()))
    }

    /// The number of the newest cut.
    pub(crate) fn index(&self) -> u64 {
        self.newest.as_ref().map_or(0, |cut| cut.index)
    }

    /// Give the newest cut a picture that was drawn after its capture. Older
    /// cuts make room for it. Without room beside the mirror, the cut stays
    /// without a picture.
    pub(crate) fn show_latest(&mut self, picture: Arc<P>) {
        let len = picture.retained_bytes();
        let fits = self.mirror.committed_pages() * PAGE + len <= self.byte_limit;
        if let Some(cut) = self.newest.as_mut()
            && cut.picture.is_none()
            && fits
        {
            cut.picture = Some(picture);
            self.counters.picture_bytes += len;
            self.trim();
        }
    }

    /// The work for the leaps that start at the newest cut, if any belong there.
    fn leap_job(&self) -> Option<LeapJob> {
        let mut end = self.steps.len();
        let place = self.dropped + end;
        let span = LEAPS
            .into_iter()
            .find(|span| place % *span == 0 && *span <= end)?;
        let mut ways = Vec::new();
        let mut left = span;
        while left > 0 {
            let (len, way) = self.steps[end - 1].longest(left);
            ways.push((len, way.clone()));
            end -= len;
            left -= len;
        }
        Some(LeapJob(ways))
    }

    /// How many records take the machine `steps` cuts back.
    #[cfg(test)]
    pub(crate) fn records(&self, mut steps: usize) -> usize {
        let mut end = self.steps.len();
        let mut count = 0;
        while steps > 0 {
            let (len, _) = self.steps[end - 1].longest(steps);
            end -= len;
            steps -= len;
            count += 1;
        }
        count
    }

    /// Drops what the limits have no room for and returns the bytes left.
    fn trim(&mut self) -> usize {
        while self.steps.len() > self.field_limit {
            self.drop_oldest();
        }
        let mut bytes = self.bytes();
        while bytes > self.byte_limit && !self.steps.is_empty() {
            bytes -= self.drop_oldest();
            self.memory_limited = true;
        }
        bytes
    }

    fn drop_oldest(&mut self) -> usize {
        let Some(step) = self.steps.pop_front() else {
            return 0;
        };
        let len = step.len();
        self.held -= len;
        self.dropped += 1;
        self.counters.picture_bytes -= step.cut.picture_len();
        self.counters.evicted(len);
        len
    }

    /// Put the worker's packed bytes and picture in place of the raw ones.
    /// Returns whether either was replaced.
    pub(crate) fn accept(&mut self, result: RewindResult) -> bool {
        let steps = self.steps.len();
        let index = if self.newest.as_ref().is_some_and(|c| result.is_for(&c.mark)) {
            steps
        } else if let Some(found) = self
            .steps
            .iter()
            .rposition(|step| result.is_for(&step.cut.mark))
        {
            found
        } else {
            return false;
        };
        let (packed, picture, mut leaps) = result.into_parts();
        let mut replaced = false;
        // The way back from this cut is in the step before it.
        if let Some(step) = index.checked_sub(1).and_then(|at| self.steps.get_mut(at)) {
            let before = step.len();
            if let Some(packed) = packed
                && let Payload::Raw(raw) = &step.way.payload
            {
                step.way.payload = Payload::Packed(Arc::new(packed), raw.len());
                replaced = true;
            }
            leaps.retain(|leap| leap.span <= index);
            if !leaps.is_empty() {
                step.leaps = leaps;
                replaced = true;
            }
            self.held = self.held - before + step.len();
        }
        let in_step = index < steps;
        let cut = match self.steps.get_mut(index) {
            Some(step) => Some(&mut step.cut),
            None => self.newest.as_mut(),
        };
        if let Some(cut) = cut
            && let Some(packed) = picture
            && let Some(small) = cut.picture.as_ref().and_then(|p| p.with_packed(packed))
        {
            let before = cut.picture_len();
            cut.picture = Some(Arc::new(small));
            let saved = before - cut.picture_len();
            self.counters.picture_bytes -= saved;
            if in_step {
                self.held -= saved;
            }
            replaced = true;
        }
        replaced
    }

    /// Take the machine `count` kept cuts back, and return that cut's picture.
    ///
    /// # Errors
    /// Refuses an unavailable cut. When a record is damaged the history ends.
    /// The machine is unchanged in both cases.
    pub(crate) fn rewind<C: Composition<Machine = S>>(
        &mut self,
        system: &mut System<C>,
        count: usize,
    ) -> Result<Option<Arc<P>>, StateError> {
        let target = self.before(system.cut(), count);
        let (_, picture) = self.back_to(system, target.ok_or(StateError::Invalid)?)?;
        Ok(picture)
    }

    /// Take the machine to the newest kept cut at or before `cut`, and drop the
    /// later ones. Returns that cut and its picture.
    ///
    /// # Errors
    /// Refuses a cut before the oldest one. When a record is damaged the
    /// history ends. The machine is unchanged in both cases.
    pub(crate) fn back_to<C: Composition<Machine = S>>(
        &mut self,
        system: &mut System<C>,
        cut: Time,
    ) -> Result<(Time, Option<Arc<P>>), StateError> {
        let later = self
            .cuts()
            .rev()
            .position(|kept| kept.domain == cut.domain && kept.edge <= cut.edge)
            .ok_or(StateError::Invalid)?;
        let result = self.go_back(system, later);
        if result.is_err() {
            self.forget();
        }
        result
    }

    fn pop_newest(&mut self) -> Result<Step<P>, StateError> {
        let step = self.steps.pop_back().ok_or(StateError::Invalid)?;
        self.held -= step.len();
        Ok(step)
    }

    fn leave_newest(&mut self, older: Cut<P>) {
        if let Some(left) = self.newest.replace(older) {
            self.counters.picture_bytes -= left.picture_len();
        }
    }

    fn go_back<C: Composition<Machine = S>>(
        &mut self,
        system: &mut System<C>,
        mut steps: usize,
    ) -> Result<(Time, Option<Arc<P>>), StateError> {
        self.mirror.release();
        while steps > 0 {
            let last = self.pop_newest()?;
            let (len, way) = last.longest(steps);
            system
                .undo(&mut self.mirror, &way.clone().open()?)
                .map_err(positional_error)?;
            self.leave_newest(last.cut);
            for _ in 1..len {
                let passed = self.pop_newest()?;
                self.leave_newest(passed.cut);
            }
            steps -= len;
        }
        let newest = self.newest.as_ref().ok_or(StateError::Invalid)?;
        system.load(&mut self.mirror).map_err(positional_error)?;
        Ok((newest.at, newest.picture.clone()))
    }
}

/// LZ4 without a header. It stays in this process and is not a file format.
pub(crate) fn pack(raw: &[u8]) -> Option<Box<[u8]>> {
    let packed = lz4_flex::block::compress(raw);
    (packed.len() < raw.len()).then(|| packed.into_boxed_slice())
}

pub(crate) fn unpack(bytes: &[u8], len: usize) -> Result<Box<[u8]>, StateError> {
    let mut raw: Vec<u8> = alloc::vec![0; len];
    match lz4_flex::block::decompress_into(bytes, &mut raw) {
        Ok(used) if used == len => Ok(raw.into_boxed_slice()),
        _ => Err(StateError::Invalid),
    }
}
