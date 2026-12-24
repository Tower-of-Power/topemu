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
    picture: Option<Arc<P>>,
    mark: Arc<()>,
}

/// The way back to `cut` from the cut after it.
struct Step<P> {
    cut: Cut<P>,
    record: UndoRecord,
    /// The record's bytes.
    payload: Payload,
}

impl<P: RewindPicture> Cut<P> {
    fn picture_len(&self) -> usize {
        self.picture.as_ref().map_or(0, |p| p.retained_bytes())
    }
}

impl<P: RewindPicture> Step<P> {
    fn len(&self) -> usize {
        size_of::<Self>()
            + self.record.retained_bytes()
            + self.payload.len()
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
    byte_limit: usize,
    field_limit: usize,
    memory_limited: bool,
    counters: RewindCounters,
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
            byte_limit,
            field_limit,
            memory_limited: false,
            counters: RewindCounters::default(),
        }
    }

    /// New limits, with the part of the history that fits them.
    pub(crate) fn set_limits(&mut self, byte_limit: usize, field_limit: usize) {
        self.byte_limit = byte_limit;
        self.field_limit = field_limit;
        self.trim();
    }

    /// Drop every kept cut. The mirror stays, so the next capture copies only
    /// what changed since the last one.
    pub(crate) fn forget(&mut self) {
        self.newest = None;
        self.steps.clear();
        self.memory_limited = false;
        self.counters.picture_bytes = 0;
    }

    /// Kept cuts, oldest first.
    pub(crate) fn cuts(&self) -> impl DoubleEndedIterator<Item = Time> {
        let older = self.steps.iter().map(|step| step.cut.at);
        older.chain(self.newest.iter().map(|cut| cut.at))
    }

    /// Bytes of host memory that the history takes.
    fn bytes(&self) -> usize {
        self.mirror.committed_pages() * PAGE
            + self.newest.as_ref().map_or(0, Cut::picture_len)
            + self.steps.iter().map(Step::len).sum::<usize>()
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
        let unpacked = picture.as_ref().and_then(|picture| picture.unpacked());
        let cut = Cut {
            at: system.cut(),
            picture,
            mark: Arc::default(),
        };
        let mark = Arc::clone(&cut.mark);
        let mut raw = Arc::default();
        if let Some(older) = self.newest.take() {
            let mut record = match system.save_with_undo(&mut self.mirror) {
                Ok(record) => record,
                Err(error) => {
                    self.newest = Some(older);
                    return Err(positional_error(error));
                }
            };
            raw = Arc::new(record.take_bytes().into_boxed_slice());
            self.counters.captured(false, raw.len());
            self.steps.push_back(Step {
                cut: older,
                record,
                payload: Payload::Raw(Arc::clone(&raw)),
            });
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
        self.trim();
        if self.bytes() > self.byte_limit {
            self.forget();
            self.mirror = system.slot();
            self.memory_limited = true;
            return Ok(None);
        }
        Ok(Some(RewindCapture::new(
            (mark, system.cut()),
            raw,
            unpacked,
            self.counters,
            pack,
        )))
    }

    fn trim(&mut self) {
        while self.steps.len() > self.field_limit {
            self.drop_oldest();
        }
        let mut bytes = self.bytes();
        while bytes > self.byte_limit && !self.steps.is_empty() {
            bytes -= self.drop_oldest();
            self.memory_limited = true;
        }
    }

    fn drop_oldest(&mut self) -> usize {
        let Some(step) = self.steps.pop_front() else {
            return 0;
        };
        let len = step.len();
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
        let (packed, picture) = result.into_parts();
        let mut replaced = false;
        // The way back from this cut is in the step before it.
        if let Some(packed) = packed
            && let Some(step) = index.checked_sub(1).and_then(|at| self.steps.get_mut(at))
            && let Payload::Raw(raw) = &step.payload
        {
            step.payload = Payload::Packed(packed, raw.len());
            replaced = true;
        }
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
            self.counters.picture_bytes -= before - cut.picture_len();
            replaced = true;
        }
        replaced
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

    fn go_back<C: Composition<Machine = S>>(
        &mut self,
        system: &mut System<C>,
        steps: usize,
    ) -> Result<(Time, Option<Arc<P>>), StateError> {
        for _ in 0..steps {
            let mut step = self.steps.pop_back().ok_or(StateError::Invalid)?;
            let bytes = match step.payload {
                Payload::Raw(bytes) => {
                    Arc::try_unwrap(bytes).unwrap_or_else(|shared| (*shared).clone())
                }
                Payload::Packed(bytes, len) => unpack(&bytes, len)?,
            };
            step.record
                .put_bytes(bytes.into_vec())
                .and_then(|()| system.undo(&mut self.mirror, &step.record))
                .map_err(positional_error)?;
            if let Some(left) = self.newest.replace(step.cut) {
                self.counters.picture_bytes -= left.picture_len();
            }
        }
        let newest = self.newest.as_ref().ok_or(StateError::Invalid)?;
        system.load(&mut self.mirror).map_err(positional_error)?;
        Ok((newest.at, newest.picture.clone()))
    }
}

/// LZ4 without a header. It stays in this process and is not a file format.
fn pack(raw: &[u8]) -> Option<Box<[u8]>> {
    let packed = lz4_flex::block::compress(raw);
    (packed.len() < raw.len()).then(|| packed.into_boxed_slice())
}

fn unpack(bytes: &[u8], len: usize) -> Result<Box<[u8]>, StateError> {
    let mut raw: Vec<u8> = alloc::vec![0; len];
    match lz4_flex::block::decompress_into(bytes, &mut raw) {
        Ok(used) if used == len => Ok(raw.into_boxed_slice()),
        _ => Err(StateError::Invalid),
    }
}
