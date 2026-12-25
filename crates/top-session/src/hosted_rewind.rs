// SPDX-License-Identifier: MPL-2.0
//! Bounded rewind history for opaque serialized states and hosted software frames.

use alloc::{boxed::Box, collections::VecDeque, sync::Arc, vec::Vec};
use core::mem::size_of;

use top_host_api::{FrameRef, PixelFormat, Ratio, StateError, Time};

use crate::{
    history::{pack, unpack},
    picture_codec,
    rewind::{
        Payload, RawPicture, RewindCapture, RewindCounters, RewindPicture, RewindResult,
        SmallPicture,
    },
};

/// Each cut of this number is a full image.
const KEY_INTERVAL: usize = 60;

/// An owned software frame associated with a hosted rewind cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostedRewindPicture {
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub format: PixelFormat,
    pub aspect: Ratio,
    pub pixels: Box<[u8]>,
}

impl HostedRewindPicture {
    /// Copy a frame for the history.
    pub(crate) fn copy_of(frame: &FrameRef<'_>) -> Self {
        Self {
            width: frame.width,
            height: frame.height,
            pitch: frame.pitch,
            format: frame.format,
            aspect: frame.aspect,
            pixels: frame.pixels.into(),
        }
    }

    /// Borrow the frame with its stored pitch forwarded verbatim.
    #[must_use]
    pub fn as_frame(&self) -> FrameRef<'_> {
        FrameRef {
            width: self.width,
            height: self.height,
            pitch: self.pitch,
            format: self.format,
            aspect: self.aspect,
            pixels: &self.pixels,
            field: None,
        }
    }

    #[must_use]
    pub fn retained_bytes(&self) -> usize {
        size_of::<Self>() + self.pixels.len()
    }
}

/// A picture whose pixels the worker has packed.
pub(crate) struct PackedPicture {
    /// The picture without its pixels.
    shape: HostedRewindPicture,
    len: usize,
    bytes: Box<[u8]>,
}

impl PackedPicture {
    /// `None` when packing saves no space.
    pub(crate) fn new(picture: &HostedRewindPicture) -> Option<Self> {
        let bytes = if picture.format == PixelFormat::Xrgb8888 {
            picture_codec::pack(&picture.pixels)
        } else {
            pack(&picture.pixels)
        }?;
        let packed = Self {
            shape: HostedRewindPicture {
                pixels: Box::default(),
                ..*picture
            },
            len: picture.pixels.len(),
            bytes,
        };
        (packed.retained_bytes() < picture.retained_bytes()).then_some(packed)
    }

    fn unpack(&self) -> Result<HostedRewindPicture, StateError> {
        let pixels = if self.shape.format == PixelFormat::Xrgb8888 {
            picture_codec::unpack(&self.bytes, self.len)?.into_boxed_slice()
        } else {
            unpack(&self.bytes, self.len)?
        };
        Ok(HostedRewindPicture {
            pixels,
            ..self.shape
        })
    }

    fn retained_bytes(&self) -> usize {
        size_of::<Self>() + self.bytes.len()
    }
}

pub(crate) enum Picture {
    /// Shared with the worker until it has packed the picture.
    Raw(Arc<HostedRewindPicture>),
    Packed(Box<PackedPicture>),
}

impl Picture {
    pub(crate) fn retained_bytes(&self) -> usize {
        match self {
            Self::Raw(picture) => picture.retained_bytes(),
            Self::Packed(picture) => picture.retained_bytes(),
        }
    }

    pub(crate) fn unpack(&self) -> Result<HostedRewindPicture, StateError> {
        match self {
            Self::Raw(picture) => Ok(HostedRewindPicture::clone(picture)),
            Self::Packed(picture) => picture.unpack(),
        }
    }
}

/// The drawn picture of a native session's rewind cut, with what else the
/// session needs to show it. The worker packs the pixels.
pub(crate) struct StoredPicture<T> {
    pixels: Picture,
    pub(crate) about: T,
}

impl<T> StoredPicture<T> {
    pub(crate) const fn new(pixels: Arc<HostedRewindPicture>, about: T) -> Self {
        Self {
            pixels: Picture::Raw(pixels),
            about,
        }
    }

    /// The pixels as the session shows them. Raw ones are shared, not copied.
    ///
    /// # Errors
    /// Refuses malformed packed pixels.
    pub(crate) fn pixels(&self) -> Result<Arc<HostedRewindPicture>, StateError> {
        match &self.pixels {
            Picture::Raw(picture) => Ok(Arc::clone(picture)),
            Picture::Packed(picture) => picture.unpack().map(Arc::new),
        }
    }
}

impl<T: Copy> RewindPicture for StoredPicture<T> {
    fn retained_bytes(&self) -> usize {
        size_of::<Self>() + self.pixels.retained_bytes()
    }

    fn unpacked(&self) -> Option<RawPicture> {
        match &self.pixels {
            Picture::Raw(picture) => Some(RawPicture::Drawn(Arc::clone(picture))),
            Picture::Packed(_) => None,
        }
    }

    fn with_packed(&self, packed: SmallPicture) -> Option<Self> {
        let SmallPicture::Drawn(packed) = packed else {
            return None;
        };
        matches!(self.pixels, Picture::Raw(_)).then(|| Self {
            pixels: Picture::Packed(Box::new(packed)),
            about: self.about,
        })
    }
}

/// What a session keeps beside a cut: its own state there, and the picture if
/// one was shown. The bytes behind pointers in the state are not counted, so
/// they must be few.
pub(crate) struct SessionCut<T> {
    pub(crate) state: Arc<T>,
    picture: Option<StoredPicture<()>>,
}

impl<T> SessionCut<T> {
    pub(crate) fn new(state: T, picture: Option<HostedRewindPicture>) -> Self {
        Self {
            state: Arc::new(state),
            picture: picture.map(|picture| StoredPicture::new(Arc::new(picture), ())),
        }
    }

    /// A damaged picture loses only itself: the machine is right.
    pub(crate) fn picture(&self) -> Option<HostedRewindPicture> {
        let pixels = self.picture.as_ref()?.pixels().ok()?;
        Some(Arc::unwrap_or_clone(pixels))
    }
}

impl<T> RewindPicture for SessionCut<T> {
    fn retained_bytes(&self) -> usize {
        let picture = self.picture.as_ref();
        size_of::<Self>() + size_of::<T>() + picture.map_or(0, RewindPicture::retained_bytes)
    }

    fn unpacked(&self) -> Option<RawPicture> {
        self.picture.as_ref()?.unpacked()
    }

    fn with_packed(&self, packed: SmallPicture) -> Option<Self> {
        let picture = self.picture.as_ref()?.with_packed(packed)?;
        Some(Self {
            state: Arc::clone(&self.state),
            picture: Some(picture),
        })
    }
}

struct Entry {
    cut: Time,
    distance: usize,
    payload: Payload,
    picture: Option<Picture>,
}

impl Entry {
    fn retained_bytes(&self) -> usize {
        size_of::<Self>() + self.payload.len() + self.picture_bytes()
    }

    fn picture_bytes(&self) -> usize {
        self.picture.as_ref().map_or(0, Picture::retained_bytes)
    }
}

/// Rewind history for a hosted core whose state can be saved to a byte buffer.
pub struct HostedRewindRing {
    entries: VecDeque<Entry>,
    /// State bytes of the newest entry, so that the next delta does not have to
    /// rebuild them from the keyframe. Only read while `key_next` is false.
    /// One image of working memory, not part of the byte limit.
    /// A damaged stored entry is therefore not noticed at capture. It spoils
    /// the cuts after it up to the next keyframe, `KEY_INTERVAL` at most.
    last: Vec<u8>,
    /// The buffer of the image before `last`, for the next one. At most one more
    /// image of working memory.
    spare: Vec<u8>,
    branch: Arc<()>,
    key_next: bool,
    bytes: usize,
    byte_limit: usize,
    field_limit: usize,
    hidden: usize,
    memory_limited: bool,
    counters: RewindCounters,
}

impl HostedRewindRing {
    /// Start with empty history. A zero limit disables capture.
    #[must_use]
    pub fn new(byte_limit: usize, field_limit: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            last: Vec::new(),
            spare: Vec::new(),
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

    /// Set the byte and older-cut limits, and keep the part of the history that
    /// fits them.
    /// A zero limit disables capture, clears history, and returns false.
    pub fn configure(&mut self, bytes: usize, fields: usize) -> bool {
        if bytes == 0 || fields == 0 {
            self.disable();
            return false;
        }
        let increase = fields.saturating_sub(self.field_limit);
        self.hidden = self.hidden.saturating_sub(increase);
        self.field_limit = fields;
        self.trim_length();
        if bytes > self.byte_limit {
            self.memory_limited = false;
        }
        self.byte_limit = bytes;
        while self.bytes > self.byte_limit {
            self.evict_for_memory();
        }
        if self.entries.is_empty() {
            // The next cut has no base left to differ from.
            self.fork();
        }
        true
    }

    /// Drop history and stop capturing until reconfigured.
    pub fn disable(&mut self) {
        *self = Self::new(0, 0);
    }

    /// Drop history and invalidate outstanding compression jobs.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
        self.counters.picture_bytes = 0;
        self.hidden = 0;
        self.memory_limited = false;
        self.fork();
    }

    /// Retained entries, their accounted bytes, and whether the byte limit
    /// has shortened the requested history. Includes internal delta bases.
    #[must_use]
    pub fn usage(&self) -> (usize, usize, bool) {
        (self.entries.len(), self.bytes, self.memory_limited)
    }

    /// Number of rewind steps available from the live cut.
    /// A newer, uncaptured live cut counts the newest capture as a step.
    #[must_use]
    pub fn available(&self, cut: Time) -> usize {
        let live_is_last = self.entries.back().is_some_and(|last| last.cut == cut);
        self.visible()
            .saturating_sub(usize::from(live_is_last))
            .min(self.field_limit)
    }

    /// An empty buffer to write the next state image into, for
    /// [`Self::capture_image`]. It keeps the memory of an earlier image, so
    /// that a capture every field does not allocate megabytes every field.
    #[must_use]
    pub fn image_buffer(&mut self) -> Vec<u8> {
        let mut buffer = core::mem::take(&mut self.spare);
        buffer.clear();
        buffer
    }

    /// [`Self::capture_image`] for a borrowed image, which it copies.
    #[must_use]
    pub fn capture(
        &mut self,
        cut: Time,
        state_bytes: &[u8],
        picture: Option<HostedRewindPicture>,
    ) -> Option<RewindCapture> {
        let mut image = self.image_buffer();
        image.extend_from_slice(state_bytes);
        self.capture_image(cut, image, picture)
    }

    /// Store the next completed cut and return its optional worker job.
    /// Cuts must advance within the same time domain. Clear the ring after
    /// loading unrelated state or changing domains.
    #[must_use]
    pub fn capture_image(
        &mut self,
        cut: Time,
        image: Vec<u8>,
        picture: Option<HostedRewindPicture>,
    ) -> Option<RewindCapture> {
        if self.byte_limit == 0
            || self.field_limit == 0
            || self
                .entries
                .back()
                .is_some_and(|last| last.cut.domain != cut.domain || last.cut.edge >= cut.edge)
        {
            self.spare = image;
            return None;
        }
        let picture_bytes = picture
            .as_ref()
            .map_or(0, HostedRewindPicture::retained_bytes);
        let full_cost = image
            .len()
            .checked_add(picture_bytes)
            .and_then(|bytes| bytes.checked_add(size_of::<Entry>()));
        let Some(full_cost) = full_cost.filter(|&bytes| bytes <= self.byte_limit) else {
            self.clear();
            self.memory_limited = true;
            return None;
        };
        let overhead = full_cost.saturating_sub(image.len());
        let (distance, raw) = self.choose_payload(&image, full_cost, overhead);
        self.spare = core::mem::replace(&mut self.last, image);
        let raw = Arc::new(raw);
        // choose_payload has already made room for this entry.
        self.bytes += overhead + raw.len();
        self.counters.picture_bytes += picture_bytes;
        self.counters.captured(distance == 0, raw.len());
        let picture = picture.map(Arc::new);
        self.entries.push_back(Entry {
            cut,
            distance,
            payload: Payload::Raw(Arc::clone(&raw)),
            picture: picture.clone().map(Picture::Raw),
        });
        self.trim_length();
        self.key_next = false;
        Some(RewindCapture::for_cut(
            Arc::clone(&self.branch),
            cut,
            raw,
            picture,
            self.counters,
        ))
    }

    /// Replace a retained raw payload and picture with the worker's packed
    /// ones. Returns whether either was replaced.
    pub fn accept(&mut self, result: RewindResult) -> bool {
        let Some((cut, payload, picture)) = result.into_parts_for(&self.branch) else {
            return false;
        };
        let Some(entry) = self.entries.iter_mut().rev().find(|entry| entry.cut == cut) else {
            return false;
        };
        let before = entry.retained_bytes();
        let picture_before = entry.picture_bytes();
        let mut replaced = false;
        if let Some(packed) = payload
            && let Payload::Raw(raw) = &entry.payload
        {
            entry.payload = Payload::Packed(Arc::new(packed), raw.len());
            replaced = true;
        }
        if let Some(SmallPicture::Drawn(packed)) = picture
            && let Some(Picture::Raw(_)) = &entry.picture
        {
            entry.picture = Some(Picture::Packed(Box::new(packed)));
            replaced = true;
        }
        let saved = before.saturating_sub(entry.retained_bytes());
        self.bytes = self.bytes.saturating_sub(saved);
        self.counters.picture_bytes -= picture_before - entry.picture_bytes();
        replaced
    }

    /// Restore an older cut and discard newer history. One field restores
    /// the previous capture if `cut` is the newest captured cut, or the
    /// newest capture if `cut` is newer. [`Self::available`] gives the maximum
    /// step count from the same live cut.
    ///
    /// # Errors
    /// Returns [`StateError::Invalid`] for zero fields, unavailable history,
    /// or a malformed payload or picture. History is preserved on error.
    pub fn rewind(
        &mut self,
        cut: Time,
        fields: usize,
    ) -> Result<(Time, Vec<u8>, Option<HostedRewindPicture>), StateError> {
        if fields == 0 || fields > self.available(cut) {
            return Err(StateError::Invalid);
        }
        let live_is_last = self.entries.back().is_some_and(|last| last.cut == cut);
        let target = self
            .entries
            .len()
            .saturating_sub(usize::from(live_is_last))
            .saturating_sub(fields);
        let image = self.restore(target)?;
        let entry = &self.entries[target];
        let picture = entry.picture.as_ref().map(Picture::unpack).transpose()?;
        let restored = (entry.cut, image, picture);
        for entry in self.entries.drain(target.saturating_add(1)..) {
            self.bytes = self.bytes.saturating_sub(entry.retained_bytes());
            self.counters.picture_bytes -= entry.picture_bytes();
        }
        self.fork();
        Ok(restored)
    }

    fn fork(&mut self) {
        self.last = Vec::new();
        self.branch = Arc::new(());
        self.key_next = true;
    }

    fn visible(&self) -> usize {
        self.entries.len().saturating_sub(self.hidden)
    }

    fn evict_group(&mut self) {
        while let Some(entry) = self.entries.pop_front() {
            let bytes = entry.retained_bytes();
            self.bytes = self.bytes.saturating_sub(bytes);
            self.counters.picture_bytes -= entry.picture_bytes();
            self.counters.evicted(bytes);
            self.hidden = self.hidden.saturating_sub(1);
            if self.entries.front().is_none_or(|next| next.distance == 0) {
                break;
            }
        }
    }

    fn evict_for_memory(&mut self) {
        self.evict_group();
        self.memory_limited |= self.visible() < self.field_limit;
    }

    fn trim_length(&mut self) {
        // Keep the hidden prefix needed to reconstruct the oldest visible cut.
        self.hidden = self.hidden.max(
            self.entries
                .len()
                .saturating_sub(self.field_limit.saturating_add(1)),
        );
        while self
            .entries
            .get(self.hidden)
            .is_some_and(|entry| entry.distance < self.hidden)
        {
            self.evict_group();
        }
        if self.visible() > self.field_limit {
            self.memory_limited = false;
        }
    }

    fn fits(&self, bytes: usize) -> bool {
        bytes <= self.byte_limit.saturating_sub(self.bytes)
    }

    fn choose_payload(
        &mut self,
        state: &[u8],
        full_cost: usize,
        overhead: usize,
    ) -> (usize, Box<[u8]>) {
        if let Some((distance, delta)) = self.delta_for(state) {
            let cost = overhead + delta.len();
            // The final group is the base of this delta and must stay intact.
            while !self.fits(cost) && self.entries.len() > distance {
                self.evict_for_memory();
            }
            if self.fits(cost) {
                return (distance, delta);
            }
        }
        while !self.fits(full_cost) {
            self.evict_for_memory();
        }
        (0, Box::from(state))
    }

    fn delta_for(&self, state: &[u8]) -> Option<(usize, Box<[u8]>)> {
        let last = self.entries.back()?;
        let distance = last.distance.checked_add(1)?;
        if self.key_next || distance >= KEY_INTERVAL {
            return None;
        }
        encode_delta(&self.last, state).map(|delta| (distance, delta))
    }

    fn restore(&self, target: usize) -> Result<Vec<u8>, StateError> {
        let entry = self.entries.get(target).ok_or(StateError::Invalid)?;
        let key = target
            .checked_sub(entry.distance)
            .ok_or(StateError::Invalid)?;
        let mut history = self.entries.range(key..=target);
        let base = history
            .next()
            .filter(|entry| entry.distance == 0)
            .ok_or(StateError::Invalid)?;
        let mut image = base.payload.unpack()?.into_owned();
        for entry in history {
            apply_delta(&mut image, &entry.payload.unpack()?)?;
        }
        Ok(image)
    }
}

// Each packet covers 1–128 bytes. A clear high bit skips unchanged bytes.
// A set high bit is followed by that many XOR bytes.
const XOR_RUN: u8 = 0x80;
const RUN: usize = 128;

fn encode_delta(previous: &[u8], current: &[u8]) -> Option<Box<[u8]>> {
    if current.len() != previous.len() || current.is_empty() {
        return None;
    }
    let mut delta = Vec::new();
    let mut previous = previous;
    let mut remaining = current;
    while let (Some(&old), Some(&new)) = (previous.first(), remaining.first()) {
        let changed = old != new;
        // Most of a machine's memory is the same as one field ago. Settle a
        // full unchanged run with one slice comparison.
        let still = previous
            .get(..RUN)
            .zip(remaining.get(..RUN))
            .is_some_and(|(old, new)| old == new);
        let count = if still {
            RUN
        } else {
            previous
                .iter()
                .zip(remaining)
                .take(RUN)
                .take_while(|(old, new)| (*old != *new) == changed)
                .count()
        };
        let data_len = if changed { count } else { 0 };
        if delta.len().checked_add(1)?.checked_add(data_len)? >= current.len() {
            return None;
        }
        let header = u8::try_from(count.checked_sub(1)?).ok()?;
        let (old_run, old_tail) = previous.split_at(count);
        let (new_run, new_tail) = remaining.split_at(count);
        delta.push(header | if changed { XOR_RUN } else { 0 });
        if changed {
            delta.extend(old_run.iter().zip(new_run).map(|(old, new)| *old ^ *new));
        }
        previous = old_tail;
        remaining = new_tail;
    }
    Some(delta.into_boxed_slice())
}

fn apply_delta(mut image: &mut [u8], mut delta: &[u8]) -> Result<(), StateError> {
    while let Some((&header, rest)) = delta.split_first() {
        let count = usize::from(header & !XOR_RUN) + 1;
        let (run, tail) = image
            .split_at_mut_checked(count)
            .ok_or(StateError::Invalid)?;
        delta = rest;
        if header & XOR_RUN != 0 {
            let (xor, rest) = delta.split_at_checked(count).ok_or(StateError::Invalid)?;
            for (byte, mask) in run.iter_mut().zip(xor) {
                *byte ^= *mask;
            }
            delta = rest;
        }
        image = tail;
    }
    if image.is_empty() {
        Ok(())
    } else {
        Err(StateError::Invalid)
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;

    use super::*;

    fn picture() -> HostedRewindPicture {
        HostedRewindPicture {
            width: 2,
            height: 1,
            pitch: 8,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 2,
                denominator: NonZeroU64::MIN,
            },
            pixels: Box::new([1, 2, 3, 0, 4, 5, 6, 0]),
        }
    }

    #[test]
    fn restores_consecutive_deltas_and_picture() {
        let mut ring = HostedRewindRing::new(16_384, 10);
        let mut state = [0; 512];
        let first = Time::nes(1);
        let second = Time::nes(2);
        let third = Time::nes(3);
        assert!(ring.capture(first, &state, None).is_some());
        state[127] = 4;
        let expected = state;
        let picture = picture();
        assert!(
            ring.capture(second, &state, Some(picture.clone()))
                .is_some()
        );
        state[127] = 8;
        state[128] = 5;
        let delta = ring.capture(third, &state, None).unwrap();
        assert!(delta.bytes().len() < state.len());
        assert_eq!(ring.entries[1].distance, 1);
        assert_eq!(ring.entries[2].distance, 2);
        assert_eq!(ring.available(third), 2);
        assert_eq!(ring.available(Time::nes(4)), 3);
        assert!(ring.entries[2].picture.is_none());
        let (cut, bytes, restored) = ring.rewind(third, 1).unwrap();
        assert_eq!(cut, second);
        assert_eq!(bytes.as_slice(), expected.as_slice());
        assert_eq!(restored.as_ref(), Some(&picture));
        assert_eq!(
            restored.unwrap().as_frame(),
            FrameRef {
                width: 2,
                height: 1,
                pitch: 8,
                format: PixelFormat::Xrgb8888,
                aspect: picture.aspect,
                pixels: &[1, 2, 3, 0, 4, 5, 6, 0],
                field: None,
            }
        );
        let (cut, bytes, restored) = ring.rewind(second, 1).unwrap();
        assert_eq!(cut, first);
        assert_eq!(bytes.as_slice(), &[0; 512]);
        assert_eq!(restored, None);
    }

    #[test]
    fn rewinds_from_an_uncaptured_live_cut() {
        let mut ring = HostedRewindRing::new(16_384, 3);
        for edge in 1..=3 {
            let state = [u8::try_from(edge).unwrap(); 256];
            assert!(ring.capture(Time::nes(edge), &state, None).is_some());
        }
        let live = Time::nes(4);
        let available = ring.available(live);
        assert_eq!(available, 3);
        assert_eq!(ring.rewind(live, available + 1), Err(StateError::Invalid));
        let (cut, bytes, _) = ring.rewind(live, 1).unwrap();
        assert_eq!(cut, Time::nes(3));
        assert_eq!(bytes.as_slice(), &[3; 256]);
        assert_eq!(ring.available(live), available);
        let (cut, bytes, _) = ring.rewind(live, available).unwrap();
        assert_eq!(cut, Time::nes(1));
        assert_eq!(bytes.as_slice(), &[1; 256]);
    }

    #[test]
    fn stores_new_keyframes_for_variable_size_or_inefficient_delta() {
        let mut ring = HostedRewindRing::new(16_384, 10);
        let small = [0; 256];
        let larger = [0; 257];
        let changed =
            core::array::from_fn::<_, 257, _>(|index| u8::try_from(index % 255 + 1).unwrap());
        assert!(ring.capture(Time::nes(1), &small, None).is_some());
        let larger_key = ring.capture(Time::nes(2), &larger, None).unwrap();
        assert_eq!(larger_key.bytes(), &larger);
        assert_eq!(ring.entries[1].distance, 0);
        let changed_key = ring.capture(Time::nes(3), &changed, None).unwrap();
        assert_eq!(changed_key.bytes(), &changed);
        assert_eq!(ring.entries[2].distance, 0);
        assert!(ring.capture(Time::nes(4), &[], None).is_some());
        assert_eq!(ring.entries[3].distance, 0);
        assert_eq!(ring.rewind(Time::nes(4), 1).unwrap().1.as_slice(), &changed);
        assert_eq!(ring.rewind(Time::nes(3), 1).unwrap().1.as_slice(), &larger);
        assert_eq!(ring.rewind(Time::nes(2), 1).unwrap().1.as_slice(), &small);
        assert!(encode_delta(&[0; 2], &[0, 1]).is_none());
    }

    #[test]
    fn restores_packed_keyframe_and_packed_delta() {
        let mut ring = HostedRewindRing::new(16_384, 10);
        let mut state = [0; 1024];
        let key = ring.capture(Time::nes(1), &state, None).unwrap();
        // A shorter delta does not shrink, and then stays raw.
        state[512..].fill(9);
        let expected = state;
        let delta = ring.capture(Time::nes(2), &state, None).unwrap();
        assert_eq!(ring.entries[1].distance, 1);
        let (_, before, _) = ring.usage();
        assert!(ring.accept(delta.compress().unwrap()));
        assert!(ring.accept(key.compress().unwrap()));
        let packed = ring.entries.iter().map(|entry| {
            assert!(matches!(entry.payload, Payload::Packed(..)));
            size_of::<Entry>() + entry.payload.len()
        });
        assert_eq!(ring.usage(), (2, packed.sum(), false));
        assert!(ring.usage().1 < before);

        state[0] = 1;
        assert!(ring.capture(Time::nes(3), &state, None).is_some());
        assert!(ring.entries[2].distance > 0);
        assert_eq!(
            ring.rewind(Time::nes(3), 1).unwrap().1.as_slice(),
            &expected
        );
        assert_eq!(
            ring.rewind(Time::nes(2), 1).unwrap().1.as_slice(),
            &[0; 1024]
        );
    }

    #[test]
    fn evicts_whole_groups_and_accounts_for_pictures() {
        let picture = picture();
        let single = size_of::<Entry>() + picture.retained_bytes() + 256;
        let limit = single + size_of::<Entry>() + 2;
        let mut ring = HostedRewindRing::new(limit, 5);
        let state = [0; 256];
        let larger = [0; 257];
        let old_job = ring
            .capture(Time::nes(1), &state, Some(picture.clone()))
            .unwrap();
        assert_eq!(ring.usage(), (1, single, false));
        assert!(ring.capture(Time::nes(2), &state, None).is_some());
        assert_eq!(ring.usage(), (2, limit, false));
        assert!(ring.capture(Time::nes(3), &larger, Some(picture)).is_some());
        assert_eq!(ring.usage(), (1, single + 1, true));
        assert_eq!(ring.available(Time::nes(3)), 0);
        assert!(!ring.accept(old_job.compress().unwrap()));
    }

    #[test]
    fn evicts_delta_base_when_the_newest_group_cannot_fit() {
        let limit = size_of::<Entry>() + 256;
        let mut ring = HostedRewindRing::new(limit, 5);
        let state = [0; 256];
        assert!(ring.capture(Time::nes(1), &state, None).is_some());
        let next = ring.capture(Time::nes(2), &state, None).unwrap();
        assert_eq!(next.bytes(), &state);
        assert_eq!(ring.usage(), (1, limit, true));
    }

    #[test]
    fn starts_periodic_keyframes_and_rewinds_across_groups() {
        let mut ring = HostedRewindRing::new(32_768, 2 * KEY_INTERVAL);
        let (mut state, mut target) = ([0; 256], [0; 256]);
        for index in 0..=2 * KEY_INTERVAL {
            state[0] = u8::try_from(index).unwrap();
            if index == KEY_INTERVAL - 1 {
                target = state;
            }
            assert!(
                ring.capture(Time::nes(index as u64), &state, None)
                    .is_some()
            );
            assert_eq!(ring.entries[index].distance, index % KEY_INTERVAL);
        }
        let live = Time::nes((2 * KEY_INTERVAL) as u64);
        let (cut, bytes, _) = ring.rewind(live, KEY_INTERVAL + 1).unwrap();
        assert_eq!(cut, Time::nes((KEY_INTERVAL - 1) as u64));
        assert_eq!(bytes.as_slice(), target.as_slice());
    }

    /// The packet format written one byte at a time.
    fn plain_delta(previous: &[u8], current: &[u8]) -> Vec<u8> {
        let mut delta = Vec::new();
        let mut at = 0;
        while at < current.len() {
            let changed = previous[at] != current[at];
            let mut end = at;
            while end < current.len()
                && end - at < 128
                && (previous[end] != current[end]) == changed
            {
                end += 1;
            }
            delta.push(u8::try_from(end - at - 1).unwrap() | if changed { XOR_RUN } else { 0 });
            if changed {
                delta.extend((at..end).map(|i| previous[i] ^ current[i]));
            }
            at = end;
        }
        delta
    }

    #[test]
    fn delta_runs_split_as_in_the_byte_format() {
        let previous = [0x5a; 1000];
        // Changed ranges around the 128-byte run limit and the image ends.
        for ranges in [
            &[][..],
            &[(0, 1)],
            &[(999, 1000)],
            &[(127, 128)],
            &[(128, 129)],
            &[(1, 129), (257, 258)],
            &[(5, 200), (328, 329), (457, 460)],
            &[(0, 127), (128, 255), (872, 1000)],
        ] {
            let mut current = previous;
            for &(start, end) in ranges {
                current[start..end].fill(0xa5);
            }
            assert_eq!(
                encode_delta(&previous, &current).unwrap().as_ref(),
                plain_delta(&previous, &current),
                "{ranges:?}"
            );
        }
    }

    #[test]
    fn a_delta_too_large_to_store_becomes_the_base_of_the_next_one() {
        let mut ring = HostedRewindRing::new(64 * 1024, 8);
        let mut state = [0; 1000];
        ring.capture(Time::nes(0), &state, None).unwrap();
        // Everything changes except a few bytes, too few to pay for the
        // packet headers.
        state = [0xa5; 1000];
        state[500..504].fill(0);
        let capture = ring.capture(Time::nes(1), &state, None).unwrap();
        assert_eq!((ring.entries[1].distance, capture.bytes()), (0, &state[..]));

        let previous = state;
        state[700] = 1;
        let capture = ring.capture(Time::nes(2), &state, None).unwrap();
        assert_eq!(ring.entries[2].distance, 1);
        assert_eq!(capture.bytes(), plain_delta(&previous, &state));
        assert_eq!(ring.restore(2).unwrap(), state);
        assert_eq!(ring.restore(1).unwrap(), previous);
    }

    #[test]
    fn stored_payloads_match_a_rebuild_of_the_previous_cut() {
        let mut ring = HostedRewindRing::new(4 * 1024, 3 * KEY_INTERVAL);
        let mut state = [0; 1024];
        let mut evicted = false;
        for index in 0..4 * KEY_INTERVAL {
            let cut = Time::nes(index as u64);
            let previous = ring
                .entries
                .len()
                .checked_sub(1)
                .map(|newest| ring.restore(newest).unwrap());
            // Two branches: the first cut after a rewind must be a keyframe.
            let rewound = index == 100;
            if rewound {
                assert!(ring.rewind(Time::nes(index as u64 - 1), 1).is_ok());
            }
            state[index * 7 % 1024] ^= u8::try_from(index % 255 + 1).unwrap();
            let capture = ring.capture(cut, &state, None).unwrap();
            let newest = ring.entries.back().unwrap();
            if newest.distance == 0 {
                assert_eq!(capture.bytes(), &state);
            } else {
                assert!(!rewound);
                assert_eq!(capture.bytes(), plain_delta(&previous.unwrap(), &state));
            }
            assert_eq!(ring.restore(ring.entries.len() - 1).unwrap(), state);
            // Leave some raw, as when the worker is busy.
            if index % 3 != 0
                && let Some(result) = capture.compress()
            {
                assert!(ring.accept(result));
            }
            evicted |= ring.usage().2;
        }
        assert!(evicted);
    }

    #[test]
    fn counters_add_up_to_the_retained_history() {
        let mut ring = HostedRewindRing::new(8 * 1024, 3 * KEY_INTERVAL);
        let mut state = [0; 1024];
        let mut last = RewindCounters::default();
        for index in 0..3 * KEY_INTERVAL {
            state[index % 1024] ^= 1;
            let capture = ring
                .capture(Time::nes(index as u64), &state, Some(picture()))
                .unwrap();
            last = capture.counters();
            assert_eq!(last.full + last.deltas, index as u64 + 1);
            assert_eq!(
                last.full + last.deltas - last.evicted,
                ring.entries.len() as u64
            );
            let pictures = |ring: &HostedRewindRing| -> usize {
                ring.entries.iter().map(Entry::picture_bytes).sum()
            };
            assert_eq!(last.picture_bytes, pictures(&ring));
            if index % 2 == 0
                && let Some(result) = capture.compress()
            {
                ring.accept(result);
            }
            assert_eq!(ring.counters.picture_bytes, pictures(&ring));
        }
        assert!(last.evicted > 0 && last.evicted_bytes > 0);
        assert!(last.full_bytes >= 1024 * last.full);
        // Going back is not an eviction.
        ring.rewind(Time::nes(3 * KEY_INTERVAL as u64 - 1), 2)
            .unwrap();
        assert_eq!(ring.counters.evicted, last.evicted);
        ring.clear();
        assert_eq!(ring.counters.picture_bytes, 0);
    }

    #[test]
    fn field_limit_hides_delta_bases_and_configuration_can_reveal_them() {
        let mut ring = HostedRewindRing::new(32_768, 1);
        for index in 0..4 {
            assert!(ring.capture(Time::nes(index), &[0; 256], None).is_some());
        }
        assert_eq!(ring.usage().0, 4);
        assert_eq!(ring.available(Time::nes(3)), 1);
        assert_eq!(ring.rewind(Time::nes(3), 2), Err(StateError::Invalid));
        assert!(ring.configure(32_768, 3));
        assert_eq!(ring.available(Time::nes(3)), 3);
        assert_eq!(ring.rewind(Time::nes(3), 3).unwrap().0, Time::nes(0));
    }

    #[test]
    fn a_new_byte_limit_keeps_the_cuts_that_fit() {
        let mut ring = HostedRewindRing::new(65_536, 4 * KEY_INTERVAL);
        let last = 3 * KEY_INTERVAL as u64 - 1;
        for index in 0..=last {
            assert!(ring.capture(Time::nes(index), &[0; 1024], None).is_some());
        }
        let (cuts, bytes, limited) = ring.usage();
        assert!(!limited);
        assert!(ring.configure(131_072, 4 * KEY_INTERVAL));
        assert_eq!(ring.usage(), (cuts, bytes, false));
        assert!(ring.configure(bytes - 1, 4 * KEY_INTERVAL));
        let (fewer, held, limited) = ring.usage();
        assert!(fewer < cuts && held < bytes && limited);
        let back = ring.available(Time::nes(last));
        assert_eq!(back, fewer - 1);
        let oldest = Time::nes(last - back as u64);
        assert_eq!(ring.rewind(Time::nes(last), back).unwrap().0, oldest);

        assert!(ring.configure(1, 4 * KEY_INTERVAL));
        assert_eq!(ring.usage(), (0, 0, true));
        assert!(ring.configure(65_536, 4 * KEY_INTERVAL));
        assert!(ring.capture(Time::nes(last), &[0; 1024], None).is_some());
        assert_eq!(ring.usage().0, 1);
    }

    #[test]
    fn handles_disabled_empty_and_oversized_captures() {
        let mut ring = HostedRewindRing::new(512, 2);
        let cut = Time::nes(1);
        assert_eq!(ring.rewind(cut, 1), Err(StateError::Invalid));
        assert!(ring.capture(cut, &[0; 128], None).is_some());
        assert_eq!(ring.rewind(cut, 0), Err(StateError::Invalid));
        assert_eq!(ring.rewind(cut, 1), Err(StateError::Invalid));
        assert!(ring.capture(cut, &[0; 128], None).is_none());
        assert!(ring.capture(Time::nes(2), &[0; 512], None).is_none());
        assert_eq!(ring.usage(), (0, 0, true));
        assert!(!ring.configure(0, 2));
        assert!(ring.capture(cut, &[0; 128], None).is_none());
        assert_eq!(ring.usage(), (0, 0, false));
        assert!(!ring.configure(512, 0));
        assert!(ring.configure(512, 2));
        assert!(ring.capture(cut, &[0; 128], None).is_some());
        ring.disable();
        assert!(ring.capture(Time::nes(2), &[0; 128], None).is_none());
        assert_eq!(ring.usage(), (0, 0, false));
    }

    #[test]
    fn rejects_results_from_cleared_or_rewound_branches() {
        let mut ring = HostedRewindRing::new(16_384, 5);
        let first = Time::nes(1);
        let second = Time::nes(2);
        let state = [0; 1024];
        let cleared = ring.capture(first, &state, None).unwrap();
        ring.clear();
        let retained = ring.capture(first, &state, None).unwrap();
        assert!(!ring.accept(cleared.compress().unwrap()));
        let mut other = state;
        other[512..].fill(9);
        let discarded = ring.capture(second, &other, None).unwrap();
        assert_eq!(ring.rewind(second, 1).unwrap().0, first);
        assert!(!ring.accept(retained.compress().unwrap()));
        let new_key = ring.capture(second, &state, None).unwrap();
        assert_eq!(new_key.bytes(), &state);
        assert!(!ring.accept(discarded.compress().unwrap()));
        assert!(ring.accept(new_key.compress().unwrap()));
    }

    #[test]
    fn rejects_malformed_delta_runs() {
        for malformed in [&[][..], &[0], &[XOR_RUN | 1, 1], &[2], &[1, 0]] {
            assert_eq!(
                apply_delta(&mut [0; 2], malformed),
                Err(StateError::Invalid)
            );
        }
        let mut ring = HostedRewindRing::new(16_384, 5);
        for index in 0..3 {
            assert!(ring.capture(Time::nes(index), &[0; 256], None).is_some());
        }
        ring.entries[1].payload = Payload::Packed(Arc::new(Box::new([2, 0])), 2);
        let before = ring.usage();
        assert_eq!(ring.rewind(Time::nes(2), 1), Err(StateError::Invalid));
        assert_eq!(ring.usage(), before);
        assert_eq!(ring.available(Time::nes(2)), 2);
    }

    /// A drawn picture: flat areas and a slow gradient. `pitch` leaves room
    /// for bytes that are not part of the picture.
    fn drawn(format: PixelFormat, seed: u8) -> HostedRewindPicture {
        let pixels = (0..64_u8)
            .flat_map(|y| (0..68_u8).map(move |x| if x < 40 { [seed; 4] } else { [x, y, seed, 0] }))
            .flatten();
        HostedRewindPicture {
            width: 64,
            height: 64,
            pitch: 68 * 4,
            format,
            aspect: picture().aspect,
            pixels: pixels.collect(),
        }
    }

    #[test]
    fn packs_pictures_and_restores_them_byte_for_byte() {
        for format in [
            PixelFormat::Xrgb8888,
            PixelFormat::Rgb1555,
            PixelFormat::Rgb565,
        ] {
            let mut ring = HostedRewindRing::new(1 << 20, 10);
            for edge in 1..=4 {
                let picture = drawn(format, u8::try_from(edge).unwrap());
                let job = ring
                    .capture(Time::nes(edge), &[0; 256], Some(picture))
                    .unwrap();
                let before = ring.usage().1;
                assert!(ring.accept(job.compress().unwrap()));
                let retained: usize = ring.entries.iter().map(Entry::retained_bytes).sum();
                assert_eq!(ring.usage().1, retained);
                assert!(retained < before);
            }
            for edge in (1..4).rev() {
                let (cut, state, picture) = ring.rewind(Time::nes(edge + 1), 1).unwrap();
                assert_eq!((cut, state.as_slice()), (Time::nes(edge), &[0; 256][..]));
                assert_eq!(
                    picture,
                    Some(drawn(format, u8::try_from(edge).unwrap())),
                    "{format:?}"
                );
            }
        }
    }

    #[test]
    fn an_owned_image_makes_the_same_history_and_its_buffer_returns() {
        let mut copied = HostedRewindRing::new(1 << 20, 10);
        let mut owned = HostedRewindRing::new(1 << 20, 10);
        let state = |edge: u64| [u8::try_from(edge).unwrap(); 256];
        for edge in 1..=4 {
            let mut image = owned.image_buffer();
            assert!(image.is_empty());
            // The ring holds the newest image, so the third one is the first
            // that finds the memory of an earlier one.
            assert_eq!(image.capacity() >= 256, edge > 2);
            image.extend_from_slice(&state(edge));
            assert!(owned.capture_image(Time::nes(edge), image, None).is_some());
            assert!(
                copied
                    .capture(Time::nes(edge), &state(edge), None)
                    .is_some()
            );
            assert_eq!(owned.usage(), copied.usage());
        }
        // A refused cut gives the buffer back too.
        let image = owned.image_buffer();
        assert!(owned.capture_image(Time::nes(4), image, None).is_none());
        assert!(owned.image_buffer().capacity() >= 256);
        for ring in [&mut owned, &mut copied] {
            let (cut, image, _) = ring.rewind(Time::nes(4), 2).unwrap();
            assert_eq!((cut, image.as_slice()), (Time::nes(2), &state(2)[..]));
        }
    }

    #[test]
    fn packs_the_picture_of_a_state_that_does_not_shrink() {
        let mut ring = HostedRewindRing::new(1 << 20, 10);
        let state = core::array::from_fn::<_, 256, _>(|i| u8::try_from(i).unwrap());
        let picture = drawn(PixelFormat::Xrgb8888, 1);
        let job = ring.capture(Time::nes(1), &state, Some(picture)).unwrap();
        assert!(ring.accept(job.compress().unwrap()));
        assert!(matches!(ring.entries[0].payload, Payload::Raw(_)));
        assert!(matches!(ring.entries[0].picture, Some(Picture::Packed(_))));
        // Nothing to gain from either part.
        let job = ring.capture(Time::nes(2), &[1], Some(self::picture()));
        assert!(job.unwrap().compress().is_none());
    }

    #[test]
    fn packed_pictures_make_the_history_longer() {
        let limit = 10 * drawn(PixelFormat::Xrgb8888, 0).retained_bytes();
        let history = |pack: bool| {
            let mut ring = HostedRewindRing::new(limit, 1000);
            for edge in 0..200 {
                let picture = drawn(PixelFormat::Xrgb8888, u8::try_from(edge).unwrap());
                let job = ring.capture(Time::nes(edge), &[0; 256], Some(picture));
                if pack {
                    assert!(ring.accept(job.unwrap().compress().unwrap()));
                }
                assert!(ring.usage().1 <= limit);
            }
            ring.usage().0
        };
        assert!(history(true) >= 3 * history(false));
    }

    #[test]
    fn a_damaged_picture_leaves_the_history_alone() {
        let mut ring = HostedRewindRing::new(1 << 20, 10);
        let picture = drawn(PixelFormat::Xrgb8888, 1);
        let job = ring
            .capture(Time::nes(1), &[0; 256], Some(picture))
            .unwrap();
        assert!(ring.accept(job.compress().unwrap()));
        assert!(ring.capture(Time::nes(2), &[0; 256], None).is_some());
        let Some(Picture::Packed(packed)) = &mut ring.entries[0].picture else {
            panic!("the picture is packed");
        };
        packed.len += 4;
        let before = ring.usage();
        assert_eq!(ring.rewind(Time::nes(2), 1), Err(StateError::Invalid));
        assert_eq!(ring.usage(), before);
        assert_eq!(ring.available(Time::nes(2)), 1);
    }
}
