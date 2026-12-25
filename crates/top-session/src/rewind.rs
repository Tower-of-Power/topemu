// SPDX-License-Identifier: MPL-2.0
use alloc::{borrow::Cow, boxed::Box, sync::Arc, vec::Vec};

use top_core::{
    Md,
    sms::{GgPairExt, GgPairMachine},
};
use top_host_api::{StateError, Time};

use crate::{
    NativeSession,
    cd_rewind::FieldPicture,
    history::{History, Leap, LeapJob, pack, unpack},
    hosted_rewind::{HostedRewindPicture, PackedPicture, StoredPicture},
    sealed::{PackedField, SealedField, SealedPicture},
};

const DEFAULT_FIELDS: usize = 600;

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
    every_cut: bool,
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
            every_cut: false,
        }
    }

    pub(crate) fn with_leap(mut self, leap: Option<LeapJob>) -> Self {
        self.leap = leap;
        self
    }

    /// Never give up the cuts up to this one for those further back, for an
    /// embedder that counts them. Without this call a history that is short of
    /// memory keeps only every fourth of its old cuts (ADR-0071 §5.2).
    #[must_use]
    pub const fn keep_every_cut(mut self) -> Self {
        self.every_cut = true;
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
        let leaps = self
            .leap
            .map_or_else(Vec::new, |job| job.run(!self.every_cut));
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
        let (Self::Raw(bytes) | Self::Packed(bytes, _)) = self;
        bytes.len()
    }

    pub(crate) fn unpack(&self) -> Result<Cow<'_, [u8]>, StateError> {
        match self {
            Self::Raw(bytes) => Ok(Cow::Borrowed(bytes)),
            Self::Packed(bytes, len) => {
                unpack(bytes, *len).map(|bytes| Cow::Owned(bytes.into_vec()))
            }
        }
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
pub(crate) type PairHistory = History<GgPairMachine, StoredPicture<top_host_api::FieldInfo>>;

impl NativeSession<Md> {
    /// Start a fresh history of at most this many bytes and 600 fields. Returns
    /// false if one state exceeds the limit.
    /// The caller can capture the current cut immediately if it is a boundary.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        if !self.configure_rewind(byte_limit, DEFAULT_FIELDS) {
            return false;
        }
        self.clear_rewind();
        true
    }

    /// Set the byte and older-cut limits, and keep the history that fits them.
    pub fn configure_rewind(&mut self, byte_limit: usize, field_limit: usize) -> bool {
        if self.positional_len() >= byte_limit || self.check_load().is_err() {
            return false;
        }
        if let Some(history) = &mut self.staging.states.rewind {
            let oldest = history.cuts().next();
            history.set_limits(byte_limit, field_limit);
            if history.cuts().next() != oldest {
                self.staging.debug.reset_writers(self.cut());
            }
        } else {
            self.staging.states.rewind = Some(History::new(&self.system, byte_limit, field_limit));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.clear_rewind();
        self.staging.states.rewind = None;
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(history) = &mut self.staging.states.rewind {
            let dropped = history.cuts().next().is_some();
            history.forget();
            if dropped {
                self.staging.debug.reset_writers(self.cut());
            }
        }
    }

    /// Retained cuts and their size, including pictures, plus whether the byte
    /// budget has shortened the requested history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        let history = self.staging.states.rewind.as_ref();
        history.map_or((0, 0, false), History::usage)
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
        let Some(history) = &mut self.staging.states.rewind else {
            return Ok(None);
        };
        if history.ends_at(cut) {
            return Ok(None);
        }
        let oldest = history.cuts().next();
        let result = history.capture_numbered(&mut self.system, self.next_index, picture);
        if oldest.is_some() && history.cuts().next() != oldest {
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
            .is_some_and(|history| history.accept(result))
    }

    /// Retained boundaries strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let history = self.staging.states.rewind.as_ref();
        history.map_or(0, |history| history.available(self.cut()))
    }

    /// Move to the requested older cut and discard newer entries. From a
    /// partial field, one step goes to the beginning of that field.
    ///
    /// # Errors
    /// Refuses a gated load, an unavailable cut, or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.check_load()?;
        let states = &mut self.staging.states;
        let history = states.rewind.as_mut().ok_or(StateError::Invalid)?;
        let picture = history.rewind(&mut self.system, fields)?;
        self.next_index = history.index();
        let picture = picture.and_then(|picture| picture.restore());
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
            self.recovery = None;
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
    /// Start a fresh rewind history for the Neo Geo cartridge session.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        self.clear_rewind();
        self.configure_rewind(byte_limit, DEFAULT_FIELDS)
    }

    /// Set the limits, and keep the history that fits them. Refuses while an
    /// integrity claim is active.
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

    /// Retained cuts, their bytes, and whether the byte limit has shortened
    /// the requested history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        let history = self.states.rewind.as_ref();
        history.map_or((0, 0, false), History::usage)
    }

    /// Capture the current aligned field cut once into the rewind history.
    ///
    /// # Errors
    /// Refuses a provisional or invalid checkpoint.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        let field = self.grid().field();
        let Some(history) = &mut self.states.rewind else {
            return Ok(None);
        };
        if cut.edge % field != 0 || history.ends_at(cut) {
            return Ok(None);
        }
        history.capture(&mut self.system, None)
    }

    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        let history = self.states.rewind.as_mut();
        history.is_some_and(|history| history.accept(result))
    }

    /// Retained field cuts strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let history = self.states.rewind.as_ref();
        history.map_or(0, |history| history.available(self.cut()))
    }

    /// Step back `fields` retained field cuts. Refused while an integrity claim
    /// is active. A rewind whose durable backup/card images differ from the
    /// writer's newest known baseline detaches every durable key permanently to
    /// session-private working copies (ADR-0021 "Durable storage" rule 4).
    ///
    /// # Errors
    /// Refuses an active claim, an unavailable cut, or a damaged history.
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

impl crate::GgPairSession {
    /// Start a fresh rewind history budgeted for whole-pair checkpoints.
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
        if self.gate.forced || field_limit == 0 || self.positional_len() >= byte_limit {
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

    /// Retained cuts strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let history = self.states.rewind.as_ref();
        history.map_or(0, |history| history.available(self.cut()))
    }

    /// Retained cuts and their size, including pictures, plus whether the byte
    /// limit has shortened the requested history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        let history = self.states.rewind.as_ref();
        history.map_or((0, 0, false), History::usage)
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(history) = &mut self.states.rewind {
            history.forget();
        }
    }

    /// Capture one common field boundary. The returned job may compress the
    /// checkpoint off-thread, just like a native MD rewind capture.
    ///
    /// # Errors
    /// Refuses a provisional or incompatible state.
    pub fn capture_rewind(&mut self) -> Result<Option<RewindCapture>, StateError> {
        let cut = self.cut();
        if crate::system::pair_interval(cut, self.system.gg_field_origin())
            .is_none_or(|info| !info.complete || self.presentation.stopped_mid_field())
        {
            return Ok(None);
        }
        let Some(history) = &mut self.states.rewind else {
            return Ok(None);
        };
        if history.ends_at(cut) {
            return Ok(None);
        }
        let picture = self.presentation.store().map(Arc::new);
        history.capture(&mut self.system, picture)
    }

    /// Accept a compressed checkpoint while its rewind branch is live.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.states
            .rewind
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// Atomically recover both machines and the cable, then fork the history. The
    /// battery images of that cut become the ones to save.
    ///
    /// # Errors
    /// Refuses a gated load, an unavailable cut, or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.gate.check().map_err(|_| StateError::Refused)?;
        let history = self.states.rewind.as_mut();
        let history = history.ok_or(StateError::Unsupported)?;
        let picture = history.rewind(&mut self.system, fields)?;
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
    /// Start a fresh history of at most this many bytes and 600 fields. Returns
    /// false if one state exceeds the limit.
    /// The caller can capture the current cut immediately if it is a boundary.
    pub fn enable_rewind(&mut self, byte_limit: usize) -> bool {
        if !self.configure_rewind(byte_limit, DEFAULT_FIELDS) {
            return false;
        }
        self.clear_rewind();
        true
    }

    /// Set the byte and older-cut limits, and keep the history that fits them.
    pub fn configure_rewind(&mut self, byte_limit: usize, field_limit: usize) -> bool {
        if self.positional_len() >= byte_limit || self.check_load().is_err() {
            return false;
        }
        if let Some(history) = &mut self.staging.states.rewind {
            history.set_limits(byte_limit, field_limit);
        } else {
            self.staging.states.rewind = Some(History::new(&self.system, byte_limit, field_limit));
        }
        true
    }

    pub fn disable_rewind(&mut self) {
        self.staging.states.rewind = None;
    }

    pub(crate) fn clear_rewind(&mut self) {
        if let Some(history) = &mut self.staging.states.rewind {
            history.forget();
        }
    }

    /// Retained cuts and their size, including pictures, plus whether the byte
    /// budget has shortened the requested history.
    #[must_use]
    pub fn rewind_storage(&self) -> (usize, usize, bool) {
        let history = self.staging.states.rewind.as_ref();
        history.map_or((0, 0, false), History::usage)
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
        let history = self.staging.states.rewind.as_ref();
        if history.is_none_or(|history| history.ends_at(cut)) {
            return Ok(None);
        }
        let picture = self
            .native_composite()
            .and_then(|frame| FieldPicture::new(&frame))
            .map(Arc::new);
        let Some(history) = &mut self.staging.states.rewind else {
            return Ok(None);
        };
        history.capture_numbered(&mut self.system, self.next_index, picture)
    }

    /// Accept a compressed capture only while its branch and entry are live.
    pub fn accept_rewind(&mut self, result: RewindResult) -> bool {
        self.staging
            .states
            .rewind
            .as_mut()
            .is_some_and(|history| history.accept(result))
    }

    /// Retained boundaries strictly before the live cut.
    #[must_use]
    pub fn rewind_available(&self) -> usize {
        let history = self.staging.states.rewind.as_ref();
        history.map_or(0, |history| history.available(self.cut()))
    }

    /// Move to the requested older cut and discard newer entries. From a
    /// partial field, one step goes to the beginning of that field.
    ///
    /// # Errors
    /// Refuses a gated load, an unavailable cut, or an invalid image.
    pub fn rewind(&mut self, fields: usize) -> Result<(), StateError> {
        self.check_load()?;
        let states = &mut self.staging.states;
        let history = states.rewind.as_mut().ok_or(StateError::Invalid)?;
        let picture = history.rewind(&mut self.system, fields)?;
        self.next_index = history.index();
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
