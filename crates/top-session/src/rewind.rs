// SPDX-License-Identifier: MPL-2.0
use alloc::{borrow::Cow, boxed::Box, collections::VecDeque, sync::Arc, vec, vec::Vec};

use top_core::neogeo::prelude::*;
use top_core::{
    Composition, Md, System,
    sms::{GgPairExt, GgPairStateExt},
};
use top_host_api::{StateError, Time};
use top_state::{Cursor, Put, Scratch, ack};

use crate::{
    NativeSession,
    cd_rewind::FieldPicture,
    history::{History, Leap, LeapJob},
    hosted_rewind::{HostedRewindPicture, PackedPicture, StoredPicture},
    sealed::{PackedField, SealedField, SealedPicture},
    state::positional_error,
};

const DEFAULT_FIELDS: usize = 600;
pub(crate) const KEY_INTERVAL: usize = 60;

struct Tag {
    branch: Arc<()>,
    cut: Time,
}

/// What a rewind history has stored and dropped since it was last configured.
/// Reconfiguring a session can start a new history, which counts from zero.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RewindCounters {
    /// Cuts stored as a full image, and those bytes before compression.
    pub full: u64,
    pub full_bytes: u64,
    /// Cuts stored as the difference from the cut before, likewise.
    pub deltas: u64,
    pub delta_bytes: u64,
    /// Oldest cuts dropped for age or space, and the bytes that freed. Cuts
    /// dropped by going back or by clearing the history are not included.
    pub evicted: u64,
    pub evicted_bytes: u64,
    /// Bytes the pictures of the retained cuts take now, within the byte
    /// limit. Zero for a machine that draws its picture from its state.
    pub picture_bytes: usize,
}

impl RewindCounters {
    pub(crate) const fn captured(&mut self, full: bool, bytes: usize) {
        if full {
            self.full += 1;
            self.full_bytes += bytes as u64;
        } else {
            self.deltas += 1;
            self.delta_bytes += bytes as u64;
        }
    }

    pub(crate) const fn evicted(&mut self, bytes: usize) {
        self.evicted += 1;
        self.evicted_bytes += bytes as u64;
    }
}

/// Owned capture bytes. The embedder can move these to a worker while the
/// session keeps using its raw copy through a shared allocation.
pub struct RewindCapture {
    tag: Tag,
    raw: Arc<Box<[u8]>>,
    /// Picture to pack in the same job.
    picture: Option<RawPicture>,
    counters: RewindCounters,
    pack: Pack,
    leap: Option<LeapJob>,
}

/// Packs bytes, or returns `None` when that saves no space.
type Pack = fn(&[u8]) -> Option<Box<[u8]>>;

/// A picture that the worker packs.
pub(crate) enum RawPicture {
    /// Drawn pixels.
    Drawn(Arc<HostedRewindPicture>),
    /// Mega Drive colour codes, shared with the presenter.
    Sealed(Arc<SealedField>),
}

impl RawPicture {
    /// `None` when packing saves no space.
    fn pack(&self) -> Option<SmallPicture> {
        match self {
            Self::Drawn(picture) => PackedPicture::new(picture).map(SmallPicture::Drawn),
            Self::Sealed(field) => PackedField::new(field)
                .map(Box::new)
                .map(SmallPicture::Sealed),
        }
    }
}

/// A picture that the worker has packed.
pub(crate) enum SmallPicture {
    Drawn(PackedPicture),
    Sealed(Box<PackedField>),
}

impl RewindCapture {
    pub(crate) fn for_cut(
        branch: Arc<()>,
        cut: Time,
        raw: Arc<Box<[u8]>>,
        picture: Option<Arc<HostedRewindPicture>>,
        counters: RewindCounters,
    ) -> Self {
        let picture = picture.map(RawPicture::Drawn);
        Self::new((branch, cut), raw, picture, counters, pack)
    }

    pub(crate) fn new(
        (branch, cut): (Arc<()>, Time),
        raw: Arc<Box<[u8]>>,
        picture: Option<RawPicture>,
        counters: RewindCounters,
        pack: Pack,
    ) -> Self {
        Self {
            tag: Tag { branch, cut },
            raw,
            picture,
            counters,
            pack,
            leap: None,
        }
    }

    pub(crate) fn with_leap(mut self, leap: Option<LeapJob>) -> Self {
        self.leap = leap;
        self
    }

    /// The history's counters just after this capture.
    #[must_use]
    pub const fn counters(&self) -> RewindCounters {
        self.counters
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.raw
    }

    /// A result that does not unpack.
    #[cfg(test)]
    pub(crate) fn damaged(self) -> RewindResult {
        RewindResult {
            tag: self.tag,
            packed: Some(Box::new([0xff])),
            picture: None,
            leaps: Vec::new(),
        }
    }

    /// Compress this capture, returning a result only when it saves space.
    #[must_use]
    pub fn compress(self) -> Option<RewindResult> {
        let packed = (self.pack)(&self.raw);
        let picture = self.picture.as_ref().and_then(RawPicture::pack);
        let leaps = self.leap.map_or_else(Vec::new, LeapJob::run);
        let useful = packed.is_some() || picture.is_some() || !leaps.is_empty();
        useful.then_some(RewindResult {
            tag: self.tag,
            packed,
            picture,
            leaps,
        })
    }
}

/// A worker's compressed bytes and the identity of the capture they replace.
pub struct RewindResult {
    tag: Tag,
    packed: Option<Box<[u8]>>,
    picture: Option<SmallPicture>,
    leaps: Vec<Leap>,
}

/// The cut a result belongs to, its packed payload and its packed picture.
/// A part that did not shrink is absent.
type ResultParts = (Time, Option<Box<[u8]>>, Option<SmallPicture>);

impl RewindResult {
    pub(crate) fn into_parts_for(self, branch: &Arc<()>) -> Option<ResultParts> {
        Arc::ptr_eq(&self.tag.branch, branch).then_some((self.tag.cut, self.packed, self.picture))
    }

    pub(crate) fn is_for(&self, mark: &Arc<()>) -> bool {
        Arc::ptr_eq(&self.tag.branch, mark)
    }

    pub(crate) fn into_parts(self) -> (Option<Box<[u8]>>, Option<SmallPicture>, Vec<Leap>) {
        (self.packed, self.picture, self.leaps)
    }
}

#[derive(Clone)]
pub(crate) enum Payload {
    Raw(Arc<Box<[u8]>>),
    Packed(Arc<Box<[u8]>>, usize),
}

impl Payload {
    pub(crate) fn len(&self) -> usize {
        match self {
            Self::Raw(bytes) => bytes.len(),
            Self::Packed(bytes, _) => bytes.len(),
        }
    }

    pub(crate) fn unpack(&self) -> Result<Cow<'_, [u8]>, StateError> {
        match self {
            Self::Raw(bytes) => Ok(Cow::Borrowed(bytes)),
            Self::Packed(bytes, len) => unpack(bytes, *len).map(Cow::Owned),
        }
    }
}

struct Entry<P> {
    cut: Time,
    index: u64,
    distance: usize,
    payload: Payload,
    picture: Option<Arc<P>>,
}

impl<P: RewindPicture> Entry<P> {
    fn len(&self) -> usize {
        core::mem::size_of::<Self>() + self.payload.len() + self.picture_len()
    }

    fn picture_len(&self) -> usize {
        self.picture.as_ref().map_or(0, |p| p.retained_bytes())
    }
}

pub(crate) trait RewindPicture {
    fn retained_bytes(&self) -> usize;

    /// Raw pixels that the worker packs in the same job as the state.
    fn unpacked(&self) -> Option<RawPicture> {
        None
    }

    /// This picture with the worker's packed pixels in place of its raw ones.
    fn with_packed(&self, _packed: SmallPicture) -> Option<Self>
    where
        Self: Sized,
    {
        None
    }
}

/// The history of two linked Game Gears, with one picture of both screens.
pub(crate) type PairRing = Ring<StoredPicture<top_host_api::FieldInfo>>;

pub(crate) struct Ring<P = SealedPicture> {
    entries: VecDeque<Entry<P>>,
    cursor: Cursor,
    branch: Arc<()>,
    key_next: bool,
    bytes: usize,
    byte_limit: usize,
    field_limit: usize,
    hidden: usize,
    memory_limited: bool,
    counters: RewindCounters,
}

impl<P: RewindPicture> Ring<P> {
    pub(crate) fn new(byte_limit: usize, field_limit: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            cursor: Cursor::default(),
            branch: Arc::new(()),
            key_next: true,
            bytes: 0,
            byte_limit,
            field_limit,
            hidden: 0,
            memory_limited: false,
            counters: RewindCounters::default(),
        }
    }

    pub(crate) fn resize_limits(&mut self, bytes: usize, fields: usize) {
        self.byte_limit = bytes;
        self.field_limit = fields;
        while self.bytes > self.byte_limit {
            self.evict_for_memory();
            if self.entries.is_empty() {
                self.fork();
            }
        }
        self.trim_length();
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
        self.counters.picture_bytes = 0;
        self.hidden = 0;
        self.memory_limited = false;
        self.fork();
    }

    pub(crate) fn usage(&self) -> (usize, usize, bool) {
        (
            self.entries.len(),
            self.payload_bytes(),
            self.memory_limited,
        )
    }

    pub(crate) const fn payload_bytes(&self) -> usize {
        self.bytes
    }

    fn fork(&mut self) {
        self.branch = Arc::new(());
        self.cursor = Cursor::default();
        self.key_next = true;
    }

    fn evict_group(&mut self) {
        while let Some(entry) = self.entries.pop_front() {
            let len = entry.len();
            self.bytes -= len;
            self.counters.picture_bytes -= entry.picture_len();
            self.counters.evicted(len);
            self.hidden = self.hidden.saturating_sub(1);
            if self.entries.front().is_none_or(|next| next.distance == 0) {
                break;
            }
        }
    }

    /// Drop the cuts newer than `target`, which becomes the newest.
    fn drop_newer(&mut self, target: usize) {
        for entry in self.entries.drain(target + 1..) {
            self.bytes -= entry.len();
            self.counters.picture_bytes -= entry.picture_len();
        }
    }

    fn fits(&self, len: usize) -> bool {
        len <= self.byte_limit - self.bytes
    }

    fn trim_length(&mut self) {
        // Keep the keyframe prefix if the oldest available cut is a delta.
        // The extra cuts are internal and stay within the byte budget.
        self.hidden = self
            .hidden
            .max(self.entries.len().saturating_sub(self.field_limit + 1));
        while self
            .entries
            .get(self.hidden)
            .is_some_and(|entry| entry.distance < self.hidden)
        {
            self.evict_group();
        }
        if self.entries.len() - self.hidden > self.field_limit {
            self.memory_limited = false;
        }
    }

    fn evict_for_memory(&mut self) {
        self.evict_group();
        self.memory_limited |= self.entries.len() - self.hidden < self.field_limit;
    }

    pub(crate) fn capture<C: Composition>(
        &mut self,
        system: &mut System<C>,
        scratch: &mut Scratch<C::Machine>,
        (index, len): (u64, usize),
        picture: Option<Arc<P>>,
    ) -> Result<Option<RewindCapture>, StateError> {
        let picture_bytes = picture.as_ref().map_or(0, |p| p.retained_bytes());
        let overhead = core::mem::size_of::<Entry<P>>() + picture_bytes;
        if len + overhead > self.byte_limit {
            self.clear();
            self.memory_limited = true;
            return Ok(None);
        }
        let mut distance = self.entries.back().map_or(0, |last| last.distance + 1);
        let mut delta = DeltaBytes::new(len);
        let mut mark = None;
        if !self.key_next && distance < KEY_INTERVAL {
            let pending = system
                .positional_delta(&self.cursor, &mut delta, scratch)
                .map_err(positional_error)?;
            if !delta.full {
                while !self.fits(delta.bytes.len() + overhead)
                    && self.entries.iter().skip(1).any(|entry| entry.distance == 0)
                {
                    self.evict_for_memory();
                }
                if self.fits(delta.bytes.len() + overhead) {
                    mark = Some(pending);
                }
            }
        }
        let (bytes, mark) = if let Some(mark) = mark {
            (delta.bytes.into_boxed_slice(), mark)
        } else {
            distance = 0;
            let mut bytes = vec![0; len].into_boxed_slice();
            let mark = system
                .positional_checkpoint(&mut bytes, scratch)
                .map_err(positional_error)?;
            while !self.fits(len + overhead) {
                self.evict_for_memory();
            }
            (bytes, mark)
        };
        let raw = Arc::new(bytes);
        let unpacked = picture.as_ref().and_then(|picture| picture.unpacked());
        self.bytes += raw.len() + overhead;
        self.counters.picture_bytes += picture_bytes;
        self.counters.captured(distance == 0, raw.len());
        self.entries.push_back(Entry {
            cut: system.cut(),
            index,
            distance,
            payload: Payload::Raw(Arc::clone(&raw)),
            picture,
        });
        self.trim_length();
        ack(&mut self.cursor, mark);
        self.key_next = false;
        Ok(Some(RewindCapture {
            tag: Tag {
                branch: Arc::clone(&self.branch),
                cut: system.cut(),
            },
            raw,
            picture: unpacked,
            counters: self.counters,
            pack,
            leap: None,
        }))
    }

    /// Replace a raw payload and a raw picture with the worker's packed ones.
    /// Returns whether either was replaced.
    pub(crate) fn accept(&mut self, result: RewindResult) -> bool {
        let Some((cut, payload, picture)) = result.into_parts_for(&self.branch) else {
            return false;
        };
        let Some(entry) = self.entries.iter_mut().rev().find(|e| e.cut == cut) else {
            return false;
        };
        let before = entry.len();
        let picture_before = entry.picture_len();
        let mut replaced = false;
        if let Some(packed) = payload
            && let Payload::Raw(raw) = &entry.payload
        {
            entry.payload = Payload::Packed(Arc::new(packed), raw.len());
            replaced = true;
        }
        if let Some(packed) = picture
            && let Some(small) = entry
                .picture
                .as_ref()
                .and_then(|picture| picture.with_packed(packed))
        {
            entry.picture = Some(Arc::new(small));
            replaced = true;
        }
        // Both parts are only ever replaced by smaller ones.
        self.bytes -= before - entry.len();
        self.counters.picture_bytes -= picture_before - entry.picture_len();
        replaced
    }

    pub(crate) fn latest_capture(&self) -> Option<RewindCapture> {
        let entry = self.entries.back()?;
        let Payload::Raw(raw) = &entry.payload else {
            return None;
        };
        Some(RewindCapture {
            tag: Tag {
                branch: Arc::clone(&self.branch),
                cut: entry.cut,
            },
            raw: Arc::clone(raw),
            picture: entry.picture.as_ref().and_then(|p| p.unpacked()),
            counters: self.counters,
            pack,
            leap: None,
        })
    }

    /// Give the newest cut a picture that was drawn after its capture. Older
    /// groups make room for it. Without room beside its own group, the cut
    /// stays without a picture.
    pub(crate) fn show_latest(&mut self, picture: Arc<P>) {
        let len = picture.retained_bytes();
        while !self.fits(len) && self.entries.iter().skip(1).any(|entry| entry.distance == 0) {
            self.evict_for_memory();
        }
        if self.fits(len)
            && let Some(entry) = self.entries.back_mut()
            && entry.picture.is_none()
        {
            entry.picture = Some(picture);
            self.bytes += len;
            self.counters.picture_bytes += len;
        }
    }

    pub(crate) fn ends_at(&self, cut: Time) -> bool {
        self.entries.back().is_some_and(|entry| entry.cut == cut)
    }

    pub(crate) fn available(&self, cut: Time) -> usize {
        (self.entries.len() - self.hidden - usize::from(self.ends_at(cut))).min(self.field_limit)
    }

    /// Validate the reconstruction and its consumer before truncating history.
    pub(crate) fn restore_cut(
        &mut self,
        cut: Time,
        fields: usize,
        load: impl FnOnce(&[u8]) -> Result<(), StateError>,
    ) -> Result<(u64, Option<Arc<P>>), StateError> {
        if fields == 0 || fields > self.available(cut) {
            return Err(StateError::Invalid);
        }
        let target = self.entries.len() - usize::from(self.ends_at(cut)) - fields;
        load(&self.restore(target)?)?;
        let entry = &self.entries[target];
        let restored = (entry.index, entry.picture.clone());
        self.drop_newer(target);
        self.fork();
        Ok(restored)
    }

    fn restore(&self, target: usize) -> Result<Vec<u8>, StateError> {
        let key = target - self.entries[target].distance;
        let mut image = self.entries[key].payload.unpack()?.into_owned();
        for entry in self.entries.range(key + 1..=target) {
            apply_delta(&mut image, &entry.payload.unpack()?)?;
        }
        Ok(image)
    }
}

impl NativeSession<Md> {
    /// Start a fresh rewind ring with at most this many stored payload bytes
    /// and 600 fields of history. Returns false if a keyframe exceeds the limit.
    /// The caller can capture the current cut immediately if it is a boundary.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        if !self.configure_rewind(byte_limit, DEFAULT_FIELDS) {
            return false;
        }
        self.clear_rewind();
        true
    }

    /// Start a ring bounded by payload bytes and the number of older cuts.
    pub fn configure_rewind(&mut self, byte_limit: usize, field_limit: usize) -> bool {
        if self.positional_len() + core::mem::size_of::<Entry<SealedPicture>>() > byte_limit
            || self.check_load().is_err()
        {
            return false;
        }
        if let Some(ring) = &mut self.staging.states.rewind
            && ring.byte_limit == byte_limit
        {
            let oldest = ring.entries.get(ring.hidden).map(|entry| entry.cut);
            let field_limit = field_limit.min(usize::MAX - 1);
            let increase = field_limit.saturating_sub(ring.field_limit);
            ring.hidden = ring.hidden.saturating_sub(increase);
            ring.field_limit = field_limit;
            ring.trim_length();
            if oldest.is_some_and(|cut| {
                ring.entries
                    .get(ring.hidden)
                    .is_none_or(|entry| entry.cut.edge > cut.edge)
            }) {
                self.staging.debug.reset_writers(self.cut());
            }
            return true;
        }
        self.clear_rewind();
        self.staging.states.rewind = Some(Ring::new(byte_limit, field_limit.min(usize::MAX - 1)));
        true
    }

    pub fn disable_rewind(&mut self) {
        self.clear_rewind();
        self.staging.states.rewind = None;
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(ring) = &mut self.staging.states.rewind {
            let evicted = !ring.entries.is_empty();
            ring.clear();
            if evicted {
                self.staging.debug.reset_writers(self.cut());
            }
        }
    }

    /// Retained cuts and their size, including pictures, plus whether the byte
    /// budget has shortened the requested history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.staging
            .states
            .rewind
            .as_ref()
            .map_or((0, 0, false), |ring| {
                (
                    ring.entries.len(),
                    ring.payload_bytes(),
                    ring.memory_limited,
                )
            })
    }

    /// Capture the current field boundary once. The capture is immediately
    /// usable and remains usable if the embedder drops its worker job.
    ///
    /// # Errors
    /// Returns an error if state capture is refused.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if self.staging.partial.is_some() || self.staging.missing_prefix {
            return Ok(None);
        }
        let cut = self.cut();
        let picture = self
            .sealed_video()
            .map(|field| Arc::new(SealedPicture::Raw(field)));
        let len = self.positional_len();
        let states = &mut self.staging.states;
        let Some(ring) = &mut states.rewind else {
            return Ok(None);
        };
        if ring.entries.back().is_some_and(|last| last.cut == cut) {
            return Ok(None);
        }
        let oldest = ring.entries.get(ring.hidden).map(|entry| entry.cut);
        let result = ring.capture(
            &mut self.system,
            &mut states.scratch,
            (self.next_index, len),
            picture,
        );
        if oldest.is_some_and(|old| {
            ring.entries
                .get(ring.hidden)
                .is_none_or(|entry| entry.cut.edge > old.edge)
        }) {
            self.staging.debug.reset_writers(cut);
        }
        result
    }

    /// Accept a compressed capture only while its branch and entry are live.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.staging
            .states
            .rewind
            .as_mut()
            .is_some_and(|ring| ring.accept(result))
    }

    /// Retained boundaries strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let Some(ring) = &self.staging.states.rewind else {
            return 0;
        };
        let live_is_last = ring
            .entries
            .back()
            .is_some_and(|last| last.cut == self.cut());
        (ring.entries.len() - ring.hidden - usize::from(live_is_last)).min(ring.field_limit)
    }

    /// Move to the requested older cut and discard newer entries. From a
    /// partial field, one step goes to the beginning of that field.
    ///
    /// # Errors
    /// Refuses a gated load, an unavailable cut, or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.check_load()?;
        let older = self.rewind_available();
        if fields == 0 || fields > older {
            return Err(StateError::Invalid);
        }
        let live_is_last = self
            .staging
            .states
            .rewind
            .as_ref()
            .and_then(|ring| ring.entries.back())
            .is_some_and(|last| last.cut == self.cut());
        let states = &mut self.staging.states;
        let ring = states.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let target = ring.entries.len() - usize::from(live_is_last) - fields;
        let image = ring.restore(target)?;
        self.system
            .decode(&image, &mut states.scratch)
            .map_err(positional_error)?;
        self.next_index = ring.entries[target].index;
        let picture = ring.entries[target]
            .picture
            .as_ref()
            .and_then(|picture| picture.restore());
        ring.drop_newer(target);
        ring.fork();
        states.undo = None;
        self.integrity_gate.invalidate_cold_boot();
        self.restored_rewind_timeline();
        self.note_user_rewind(self.cut());
        self.staging.deferred.published = picture.is_some();
        self.staging.deferred.latest = picture;
        Ok(())
    }
}

impl crate::NgcdSession {
    /// Start a fresh rewind history. The NGCD state already contains the picture.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        self.clear_rewind();
        self.configure_rewind(byte_limit, DEFAULT_FIELDS)
    }

    /// Set the limits, and keep the history that fits them.
    pub fn configure_rewind(&mut self, byte_limit: usize, field_limit: usize) -> bool {
        if self.integrity_claim.is_some() || field_limit == 0 || self.positional_len() >= byte_limit
        {
            self.disable_rewind();
            return false;
        }
        if let Some(history) = &mut self.states.rewind {
            history.set_limits(byte_limit, field_limit);
        } else {
            self.states.rewind = Some(History::new(&self.system, byte_limit, field_limit));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.states.rewind = None;
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(history) = &mut self.states.rewind {
            history.forget();
        }
    }

    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        let history = self.states.rewind.as_ref();
        history.map_or((0, 0, false), History::usage)
    }

    /// # Errors
    /// Refuses a provisional or invalid checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        use top_core::ngcd::NgcdTimebase;
        let cut = self.cut();
        let Some(history) = &mut self.states.rewind else {
            return Ok(None);
        };
        if cut.edge % NgcdTimebase::FIELD != 0 || history.ends_at(cut) {
            return Ok(None);
        }
        history.capture(&mut self.system, None)
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        let history = self.states.rewind.as_mut();
        history.is_some_and(|history| history.accept(result))
    }

    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let history = self.states.rewind.as_ref();
        history.map_or(0, |history| history.available(self.cut()))
    }

    /// # Errors
    /// Refuses an unavailable cut or a damaged history.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if self.integrity_claim.is_some() {
            return Err(StateError::Refused);
        }
        let live = self.cut();
        let history = self.states.rewind.as_mut().ok_or(StateError::Invalid)?;
        let target = history.before(live, fields).ok_or(StateError::Invalid)?;
        history.back_to(&mut self.system, target)?;
        self.cold_boot_invalidated = true;
        self.restored_timeline();
        Ok(())
    }
}

impl crate::NeoGeoSession {
    /// Start a fresh rewind ring for the Neo Geo cartridge session.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        self.configure_rewind(byte_limit, DEFAULT_FIELDS)
    }

    /// Configure the rewind ring capacity. Refuses while an integrity claim is active.
    pub fn configure_rewind(&mut self, byte_limit: usize, field_limit: usize) -> bool {
        if self.integrity_claim.is_some()
            || field_limit == 0
            || self.positional_len() + core::mem::size_of::<Entry<SealedPicture>>() > byte_limit
        {
            self.disable_rewind();
            return false;
        }
        self.states.rewind = Some(Ring::new(byte_limit, field_limit.min(usize::MAX - 1)));
        true
    }

    pub fn disable_rewind(&mut self) {
        self.states.rewind = None;
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(ring) = &mut self.states.rewind {
            ring.clear();
        }
    }

    /// Retained cuts, their bytes, and whether the byte limit has shortened
    /// the requested history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.states
            .rewind
            .as_ref()
            .map_or((0, 0, false), Ring::usage)
    }

    /// Capture the current aligned field cut once into the rewind ring.
    ///
    /// # Errors
    /// Refuses a provisional or invalid checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let field = self.grid().field();
        if cut.edge % field != 0 {
            return Ok(None);
        }
        let len = self.positional_len();
        let Some(ring) = &mut self.states.rewind else {
            return Ok(None);
        };
        if ring.entries.back().is_some_and(|last| last.cut == cut) {
            return Ok(None);
        }
        ring.capture(
            &mut self.system,
            &mut self.states.scratch,
            (cut.edge / field, len),
            None,
        )
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.states
            .rewind
            .as_mut()
            .is_some_and(|ring| ring.accept(result))
    }

    /// Retained field cuts strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let Some(ring) = &self.states.rewind else {
            return 0;
        };
        let live_is_last = ring
            .entries
            .back()
            .is_some_and(|last| last.cut == self.cut());
        (ring.entries.len() - ring.hidden - usize::from(live_is_last)).min(ring.field_limit)
    }

    /// Step back `fields` retained field cuts. Refused while an integrity claim
    /// is active. A rewind whose durable backup/card images differ from the
    /// writer's newest known baseline detaches every durable key permanently to
    /// session-private working copies (ADR-0021 "Durable storage" rule 4).
    ///
    /// # Errors
    /// Refuses an active claim, an unavailable cut, or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if self.integrity_claim.is_some() {
            return Err(StateError::Refused);
        }
        if fields == 0 || fields > self.rewind_available() {
            return Err(StateError::Invalid);
        }
        let cut = self.cut();
        let ring = self.states.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let live_is_last = ring.entries.back().is_some_and(|last| last.cut == cut);
        let target = ring.entries.len() - usize::from(live_is_last) - fields;
        let image = ring.restore(target)?;
        self.system
            .load_neogeo_positional(&image, &mut self.states.scratch)
            .map_err(positional_error)?;
        ring.drop_newer(target);
        ring.fork();
        self.cold_boot_invalidated = true;
        self.restored_timeline();
        let matches = self.durable_matches_writer();
        let cut_edge = self.system.cut().edge;
        if let Some(saves) = &mut self.saves {
            saves.restore(if matches {
                crate::neogeo_persist::Lineage::Retained { cut: cut_edge }
            } else {
                crate::neogeo_persist::Lineage::Foreign
            });
        }
        Ok(())
    }
}

// A patch no smaller than a keyframe gets discarded without growing past
// the keyframe's size. Its Delta mark is never acknowledged.
struct DeltaBytes {
    bytes: Vec<u8>,
    limit: usize,
    full: bool,
}

impl DeltaBytes {
    const fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
            full: false,
        }
    }
}

impl Put for DeltaBytes {
    fn put(&mut self, bytes: &[u8]) {
        self.full |= bytes.len() >= self.limit - self.bytes.len();
        if !self.full {
            self.bytes.extend_from_slice(bytes);
        }
    }
}

fn apply_delta(image: &mut [u8], mut bytes: &[u8]) -> Result<(), StateError> {
    while !bytes.is_empty() {
        let (header, rest) = bytes.split_first_chunk::<8>().ok_or(StateError::Invalid)?;
        let (offset, len) = header.split_at(4);
        let offset = u32::from_be_bytes(offset.try_into().unwrap()) as usize;
        let len = u32::from_be_bytes(len.try_into().unwrap()) as usize;
        let (patch, rest) = rest.split_at_checked(len).ok_or(StateError::Invalid)?;
        let (_, tail) = image
            .split_at_mut_checked(offset)
            .ok_or(StateError::Invalid)?;
        let dest = tail.get_mut(..len).ok_or(StateError::Invalid)?;
        dest.copy_from_slice(patch);
        bytes = rest;
    }
    Ok(())
}

// Packets carry 1–128 bytes. The high bit selects a repeat of the next byte;
// otherwise the packet copies that many literals.
pub(crate) fn pack(raw: &[u8]) -> Option<Box<[u8]>> {
    let repeat = |at: usize| {
        raw[at..]
            .iter()
            .take(128)
            .take_while(|&&b| b == raw[at])
            .count()
    };
    let mut packed = Vec::new();
    let mut at = 0;
    while at < raw.len() {
        let run = repeat(at);
        if run >= 4 {
            packed.extend([u8::try_from(run - 1).unwrap() | 0x80, raw[at]]);
            at += run;
        } else {
            let start = at;
            at += 1;
            while at < raw.len() && at - start < 128 && repeat(at) < 4 {
                at += 1;
            }
            packed.push(u8::try_from(at - start - 1).unwrap());
            packed.extend_from_slice(&raw[start..at]);
        }
        if packed.len() >= raw.len() {
            return None;
        }
    }
    Some(packed.into_boxed_slice())
}

pub(crate) fn unpack(mut bytes: &[u8], len: usize) -> Result<Vec<u8>, StateError> {
    let mut raw = Vec::with_capacity(len);
    while let Some((&header, rest)) = bytes.split_first() {
        let count = usize::from(header & 0x7f) + 1;
        if count > len - raw.len() {
            return Err(StateError::Invalid);
        }
        if header & 0x80 != 0 {
            let (&byte, rest) = rest.split_first().ok_or(StateError::Invalid)?;
            raw.resize(raw.len() + count, byte);
            bytes = rest;
        } else {
            let (literal, rest) = rest.split_at_checked(count).ok_or(StateError::Invalid)?;
            raw.extend_from_slice(literal);
            bytes = rest;
        }
    }
    if raw.len() == len {
        Ok(raw)
    } else {
        Err(StateError::Invalid)
    }
}

impl crate::GgPairSession {
    /// Start a fresh rewind ring budgeted for whole-pair checkpoints.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        if !self.configure_rewind(byte_limit, DEFAULT_FIELDS) {
            return false;
        }
        self.clear_rewind();
        true
    }

    /// Set the byte and older-cut limits, and keep the history that fits.
    /// Refuses limits that cannot hold one state, and a closed integrity gate.
    pub fn configure_rewind(&mut self, byte_limit: usize, field_limit: usize) -> bool {
        if self.gate.forced
            || field_limit == 0
            || self.positional_len()
                + core::mem::size_of::<Entry<StoredPicture<top_host_api::FieldInfo>>>()
                > byte_limit
        {
            return false;
        }
        let field_limit = field_limit.min(usize::MAX - 1);
        if let Some(ring) = &mut self.states.rewind {
            ring.resize_limits(byte_limit, field_limit);
        } else {
            self.states.rewind = Some(Ring::new(byte_limit, field_limit));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.states.rewind = None;
    }

    /// Retained cuts strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let ring = self.states.rewind.as_ref();
        ring.map_or(0, |ring| ring.available(self.cut()))
    }

    /// Retained cuts and their size, including pictures, plus whether the byte
    /// limit has shortened the requested history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        let ring = self.states.rewind.as_ref();
        ring.map_or((0, 0, false), Ring::usage)
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(ring) = &mut self.states.rewind {
            ring.clear();
        }
    }

    /// Capture one common field boundary. The returned job may compress the
    /// checkpoint off-thread, just like a native MD rewind capture.
    ///
    /// # Errors
    /// Refuses a provisional or incompatible state.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let len = self.positional_len();
        let Some(info) = crate::system::pair_interval(cut, self.system.gg_field_origin())
            .filter(|info| info.complete && !self.presentation.stopped_mid_field())
        else {
            return Ok(None);
        };
        let Some(ring) = &mut self.states.rewind else {
            return Ok(None);
        };
        if ring.entries.back().is_some_and(|last| last.cut == cut) {
            return Ok(None);
        }
        let picture = self.presentation.store().map(Arc::new);
        ring.capture(
            &mut self.system,
            &mut self.states.scratch,
            (info.index, len),
            picture,
        )
    }

    /// Accept a compressed checkpoint while its rewind branch is live.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.states
            .rewind
            .as_mut()
            .is_some_and(|ring| ring.accept(result))
    }

    /// Atomically recover both machines and the cable, then fork the ring. The
    /// battery images of that cut become the ones to save.
    ///
    /// # Errors
    /// Refuses a gated load, an unavailable cut, or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        let cut = self.cut();
        let states = &mut *self.states;
        let ring = states.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let (_, picture) = ring.restore_cut(cut, fields, |image| {
            self.system
                .gg_pair_decode(image, &mut states.scratch)
                .map_err(positional_error)
        })?;
        self.gate.cold_boot_invalidated = true;
        self.discard_pair_output();
        self.saves.confirm(&self.system);
        if let Some(picture) = picture {
            self.presentation.restore(&picture);
        }
        Ok(())
    }

    /// Both screens of the last completed field or of the cut that a rewind
    /// went back to.
    #[must_use]
    pub fn retained_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        match self.presentation.frame() {
            top_host_api::VideoOut::Software(frame) => Some(frame),
            _ => None,
        }
    }
}

impl<const PEER: bool> NativeSession<top_core::S32xProfile<false, true, PEER>> {
    /// Start a fresh rewind ring with at most this many stored payload bytes
    /// and 600 fields of history. Returns false if a keyframe exceeds the limit.
    /// The caller can capture the current cut immediately if it is a boundary.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        if !self.configure_rewind(byte_limit, DEFAULT_FIELDS) {
            return false;
        }
        self.clear_rewind();
        true
    }

    /// Start a ring bounded by payload bytes and the number of older cuts.
    pub fn configure_rewind(&mut self, byte_limit: usize, field_limit: usize) -> bool {
        if self.positional_len() + core::mem::size_of::<Entry<FieldPicture>>() > byte_limit
            || self.check_load().is_err()
        {
            return false;
        }
        if let Some(ring) = &mut self.staging.states.rewind
            && ring.byte_limit == byte_limit
        {
            let field_limit = field_limit.min(usize::MAX - 1);
            let increase = field_limit.saturating_sub(ring.field_limit);
            ring.hidden = ring.hidden.saturating_sub(increase);
            ring.field_limit = field_limit;
            ring.trim_length();
            return true;
        }
        self.staging.states.rewind = Some(Ring::new(byte_limit, field_limit.min(usize::MAX - 1)));
        true
    }

    pub fn disable_rewind(&mut self) {
        self.staging.states.rewind = None;
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(ring) = &mut self.staging.states.rewind {
            ring.clear();
        }
    }

    /// Retained cuts and their size, including pictures, plus whether the byte
    /// budget has shortened the requested history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        self.staging
            .states
            .rewind
            .as_ref()
            .map_or((0, 0, false), |ring| {
                (
                    ring.entries.len(),
                    ring.payload_bytes(),
                    ring.memory_limited,
                )
            })
    }

    /// Capture the current field boundary once. The capture is immediately
    /// usable and remains usable if the embedder drops its worker job.
    ///
    /// # Errors
    /// Returns an error if state capture is refused.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        if !self.slot_ready() {
            return Ok(None);
        }
        let cut = self.cut();

        let ring = self.staging.states.rewind.as_ref();
        if ring.is_none_or(|r| r.entries.back().is_some_and(|last| last.cut == cut)) {
            return Ok(None);
        }
        let picture = self
            .native_composite()
            .and_then(|frame| FieldPicture::new(&frame))
            .map(Arc::new);
        let len = self.positional_len();
        let states = &mut self.staging.states;
        let Some(ring) = &mut states.rewind else {
            return Ok(None);
        };
        ring.capture(
            &mut self.system,
            &mut states.scratch,
            (self.next_index, len),
            picture,
        )
    }

    /// Accept a compressed capture only while its branch and entry are live.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.staging
            .states
            .rewind
            .as_mut()
            .is_some_and(|ring| ring.accept(result))
    }

    /// Retained boundaries strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let Some(ring) = &self.staging.states.rewind else {
            return 0;
        };
        let live_is_last = ring
            .entries
            .back()
            .is_some_and(|last| last.cut == self.cut());
        (ring.entries.len() - ring.hidden - usize::from(live_is_last)).min(ring.field_limit)
    }

    /// Move to the requested older cut and discard newer entries. From a
    /// partial field, one step goes to the beginning of that field.
    ///
    /// # Errors
    /// Refuses a gated load, an unavailable cut, or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.check_load()?;
        let older = self.rewind_available();
        if fields == 0 || fields > older {
            return Err(StateError::Invalid);
        }
        let live_is_last = self
            .staging
            .states
            .rewind
            .as_ref()
            .and_then(|ring| ring.entries.back())
            .is_some_and(|last| last.cut == self.cut());
        let states = &mut self.staging.states;
        let ring = states.rewind.as_mut().ok_or(StateError::Unsupported)?;
        let target = ring.entries.len() - usize::from(live_is_last) - fields;
        let image = ring.restore(target)?;
        self.system
            .decode(&image, &mut states.scratch)
            .map_err(positional_error)?;
        let entry = &ring.entries[target];
        let picture = entry.picture.clone();
        self.next_index = entry.index;

        ring.drop_newer(target);
        ring.fork();
        states.undo = None;
        self.integrity_gate.invalidate_cold_boot();
        self.restored_timeline();
        if let Some((info, picture)) = picture.and_then(|picture| picture.restore()) {
            let frame = picture.as_frame();
            self.staging.native.restore_frame(&info, &frame);
            self.staging.picture.restore_frame(&info, &frame);
            self.field_info = Some(info);
        }
        Ok(())
    }
}
