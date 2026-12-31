// SPDX-License-Identifier: MPL-2.0
//! Auxiliary-screen parts: docked screen, speaker and clocked passive contract
//! (ADR-0078, ADR-0041 §2.1).
//!
//! A docked peripheral such as a Dreamcast Visual Memory Unit (48 × 32 mono LCD
//! with 4 annunciator icons, piezo buzzer and buttons) or a `PlayStation`
//! `PocketStation` (32 × 32 mono LCD, piezo speaker and buttons) owns a
//! separate surface with its own dimensions and update rate beside the main
//! console field.
//!
//! # Rules
//!
//! 1. A docked part is addressed by its [`DevicePath`], never by a
//!    [`ViewId`](super::ViewId) and never by a bench seat.
//! 2. Canonical screen pixels are row-major hardware panel bytes. Mounting
//!    rotation ([`AuxRotation`]) and pixel aspect ([`AuxAspect`]) are
//!    presentation metadata and do not enter the `AUX1` digest.
//! 3. A docked part's speaker is not wired into the console's A/V port. Its
//!    mono PCM travels separately as [`AuxAudioBatch`] on the host machine's
//!    power-on audio grid and never alters the console's `AUD1` digest.
//! 4. A machine with no auxiliary-screen parts never calls [`AuxSink`] and pays
//!    zero per-frame cost.

use alloc::vec::Vec;
use core::num::NonZeroU16;

use top_state::{Pod, Put, Xxh64};

use crate::DevicePath;

/// Maximum number of hardware annunciator icons supported by [`AuxScreenDesc`].
pub const MAX_AUX_ICONS: u8 = 32;

/// Canonical pixel encoding of an auxiliary screen (ADR-0078 §3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum AuxPixelFormat {
    /// One byte per dot: `0` for clear/unlit, `1` for dark/lit.
    Mono = 0,
    /// One byte per dot: linear darkness/shade from `0` (clear) to `255` (dark).
    Gray8 = 1,
    /// Three bytes per pixel: `[red, green, blue]`.
    Rgb888 = 2,
}

impl AuxPixelFormat {
    /// Bytes per pixel in canonical row-major hardware order.
    #[must_use]
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Mono | Self::Gray8 => 1,
            Self::Rgb888 => 3,
        }
    }
}

/// Clockwise rotation needed to display a docked panel upright (ADR-0078 §3).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum AuxRotation {
    #[default]
    R0 = 0,
    R90 = 1,
    R180 = 2,
    R270 = 3,
}

/// Exact non-zero integer pixel aspect ratio (`width:height`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuxAspect {
    pub width: NonZeroU16,
    pub height: NonZeroU16,
}

impl AuxAspect {
    /// Square `1:1` dots (e.g. Dreamcast VMU and `PlayStation` `PocketStation`).
    pub const SQUARE: Self = Self {
        width: NonZeroU16::new(1).unwrap(),
        height: NonZeroU16::new(1).unwrap(),
    };
}

impl Default for AuxAspect {
    fn default() -> Self {
        Self::SQUARE
    }
}

/// Static geometry and format of one auxiliary screen (ADR-0078 §3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuxScreenDesc {
    /// Native panel width in hardware order (must be non-zero).
    pub width: u16,
    /// Native panel height in hardware order (must be non-zero).
    pub height: u16,
    pub format: AuxPixelFormat,
    /// Pixel aspect ratio before [`Self::mounting`] rotation.
    pub aspect: AuxAspect,
    /// Clockwise mounting rotation for docked host presentation.
    pub mounting: AuxRotation,
    /// Number of hardware annunciator icons (`0..=32`).
    pub icon_count: u8,
}

impl AuxScreenDesc {
    /// Canonical byte length of one pixel buffer, or `None` if dimensions are
    /// zero or the byte count exceeds `u32::MAX`.
    #[must_use]
    pub const fn pixel_bytes_u32(self) -> Option<u32> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        // `65535 * 65535 = 4_294_836_225 <= u32::MAX`, so the product never overflows.
        let pixels = (self.width as u32) * (self.height as u32);
        let bpp: u32 = match self.format {
            AuxPixelFormat::Mono | AuxPixelFormat::Gray8 => 1,
            AuxPixelFormat::Rgb888 => 3,
        };
        pixels.checked_mul(bpp)
    }

    /// Canonical byte length of one pixel buffer as `usize`.
    #[must_use]
    pub fn pixel_bytes(self) -> Option<usize> {
        let bytes = self.pixel_bytes_u32()?;
        usize::try_from(bytes).ok()
    }

    /// Bitmask of valid annunciator icon bits for [`Self::icon_count`].
    #[must_use]
    pub const fn valid_icons_mask(self) -> u32 {
        if self.icon_count >= MAX_AUX_ICONS {
            u32::MAX
        } else {
            (1_u32 << self.icon_count) - 1
        }
    }

    /// Whether the screen descriptor satisfies all invariants.
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.icon_count <= MAX_AUX_ICONS && self.pixel_bytes_u32().is_some()
    }

    /// Presented `(width, height)` after applying [`Self::mounting`].
    #[must_use]
    pub const fn rotated_size(self) -> (u16, u16) {
        match self.mounting {
            AuxRotation::R0 | AuxRotation::R180 => (self.width, self.height),
            AuxRotation::R90 | AuxRotation::R270 => (self.height, self.width),
        }
    }

    /// Presented pixel aspect ratio after applying [`Self::mounting`].
    #[must_use]
    pub const fn rotated_aspect(self) -> AuxAspect {
        match self.mounting {
            AuxRotation::R0 | AuxRotation::R180 => self.aspect,
            AuxRotation::R90 | AuxRotation::R270 => AuxAspect {
                width: self.aspect.height,
                height: self.aspect.width,
            },
        }
    }
}

/// Canonical snapshot of one auxiliary screen at a cut (ADR-0078 §3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuxScreenRef<'a> {
    pub path: DevicePath,
    pub desc: AuxScreenDesc,
    /// Whether the panel is currently powered / driven.
    pub powered: bool,
    /// Active annunciator icon bitmask (bits above `desc.icon_count` must be 0).
    pub icons: u32,
    /// Row-major hardware-order pixel bytes (`desc.pixel_bytes()` bytes).
    pub pixels: &'a [u8],
}

impl AuxScreenRef<'_> {
    /// Whether this snapshot satisfies every canonical invariant.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.path.is_valid()
            && self.desc.is_valid()
            && self.desc.pixel_bytes() == Some(self.pixels.len())
            && self.icons & !self.desc.valid_icons_mask() == 0
            && (self.desc.format != AuxPixelFormat::Mono || self.pixels.iter().all(|&dot| dot <= 1))
    }

    /// Canonical `AUX1` digest (ADR-0078 §3). Returns `None` for any invalid
    /// snapshot. Mounting rotation and pixel aspect are presentation metadata
    /// and do not enter the digest.
    #[must_use]
    pub fn digest(&self) -> Option<u64> {
        if !self.is_valid() {
            return None;
        }
        let pixel_len = u32::try_from(self.pixels.len()).ok()?;
        let mut h = Xxh64::new(0);
        h.put(b"AUX1");
        self.path.port.put(&mut h);
        h.put(&self.path.sockets);
        self.desc.width.put(&mut h);
        self.desc.height.put(&mut h);
        (self.desc.format as u8).put(&mut h);
        self.desc.icon_count.put(&mut h);
        self.powered.put(&mut h);
        self.icons.put(&mut h);
        pixel_len.put(&mut h);
        h.put(self.pixels);
        Some(h.finish())
    }
}

/// Canonical mono PCM from one docked part's speaker, anchored on the host
/// machine's power-on audio grid (ADR-0078 §4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuxAudioBatch<'a> {
    pub path: DevicePath,
    /// Sample index of `samples[0]` on the host machine's power-on audio grid.
    pub first: u64,
    /// Sample rate in Hz (normally `48_000`).
    pub rate: u32,
    /// Mono canonical PCM samples.
    pub samples: &'a [i16],
}

impl AuxAudioBatch<'_> {
    /// Whether this batch has a valid path, non-zero rate, bounded sample count
    /// and non-overflowing end index.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let Ok(len) = u32::try_from(self.samples.len()) else {
            return false;
        };
        self.path.is_valid() && self.rate != 0 && self.first.checked_add(u64::from(len)).is_some()
    }

    /// Canonical `AXA1` digest (ADR-0078 §4).
    #[must_use]
    pub fn digest(&self) -> Option<u64> {
        aux_audio_digest(self.path, self.first, self.rate, self.samples)
    }
}

/// Canonical `AXA1` digest for one auxiliary speaker PCM interval (ADR-0078 §4).
#[must_use]
pub fn aux_audio_digest(path: DevicePath, first: u64, rate: u32, samples: &[i16]) -> Option<u64> {
    if !path.is_valid() || rate == 0 {
        return None;
    }
    let len = u32::try_from(samples.len()).ok()?;
    first.checked_add(u64::from(len))?;
    let mut h = Xxh64::new(0);
    h.put(b"AXA1");
    path.port.put(&mut h);
    h.put(&path.sockets);
    first.put(&mut h);
    rate.put(&mut h);
    len.put(&mut h);
    for &sample in samples {
        sample.put(&mut h);
    }
    Some(h.finish())
}

/// Receives canonical auxiliary-part screen snapshots and speaker PCM beside
/// the main console field (ADR-0078 §§3–4).
///
/// `()` discards everything at zero cost.
pub trait AuxSink {
    /// Whether the consumer wants auxiliary screen pixels on this pass.
    /// Machine state must never depend on the answer (ADR-0005).
    fn wants_aux_screens(&self) -> bool {
        true
    }

    /// Delivers the canonical screen snapshot of one docked part.
    fn aux_screen(&mut self, screen: AuxScreenRef<'_>);

    /// Delivers canonical mono PCM from one docked part's speaker.
    fn aux_audio(&mut self, _batch: AuxAudioBatch<'_>) {}
}

impl AuxSink for () {
    fn wants_aux_screens(&self) -> bool {
        false
    }

    fn aux_screen(&mut self, _: AuxScreenRef<'_>) {}
}

/// A docked peripheral with its own screen, optional speaker and optional
/// buttons, running as a clocked passive unit (ADR-0041 §2.1, ADR-0078 §2).
///
/// A docked part adds no bus master to the kernel resource table and no
/// `DomainId`. Its host connector catches it up before any bus cycle or host
/// event that observes it, at [`Self::next_change`], and at every frame cut.
pub trait AuxPart {
    /// Static descriptor of this part's auxiliary screen.
    fn screen_desc(&self) -> AuxScreenDesc;

    /// Whether this part owns a speaker that produces auxiliary PCM.
    fn has_speaker(&self) -> bool {
        false
    }

    /// Earliest host tick at which this part needs catch-up even without bus
    /// traffic (for example, an internal processor or buzzer timer edge), or
    /// `u64::MAX` when idle until the next bus access or cut.
    fn next_change(&self) -> u64 {
        u64::MAX
    }

    /// Advance the part to monotonic host tick `at`, emitting any completed
    /// auxiliary speaker PCM into `sink` for the unit at `path`.
    fn advance_to<S: AuxSink + ?Sized>(&mut self, path: DevicePath, at: u64, sink: &mut S);

    /// Borrow the part's canonical screen snapshot at the current cut.
    fn screen(&self, path: DevicePath) -> AuxScreenRef<'_>;

    /// Deliver the current canonical screen snapshot if `sink` wants pixels.
    fn deliver_screen<S: AuxSink + ?Sized>(&self, path: DevicePath, sink: &mut S) {
        if sink.wants_aux_screens() {
            sink.aux_screen(self.screen(path));
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct AuxAudioChunk {
    path: DevicePath,
    first: u64,
    rate: u32,
    offset: usize,
    len: usize,
}

/// Retained position in an [`AuxAudioBuffer`] at a canonical debugger cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuxAudioMark {
    chunks: usize,
    samples: usize,
    last_len: usize,
    complete: bool,
}

/// Rollback-capable collector for docked auxiliary speaker PCM (ADR-0078 §4).
///
/// Preserves split invariance across debugger stops: tentative samples written
/// after [`Self::mark`] are discarded by [`Self::resume`], and
/// [`Self::drain_ordered`] emits batches in canonical `(path, first)` order
/// with contiguous chunks for the same `(path, rate)` coalesced.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuxAudioBuffer {
    chunks: Vec<AuxAudioChunk>,
    samples: Vec<i16>,
    complete: bool,
}

impl Default for AuxAudioBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl AuxAudioBuffer {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            chunks: Vec::new(),
            samples: Vec::new(),
            complete: true,
        }
    }

    /// Whether every batch pushed since the last drain or clear was valid and
    /// monotonic per path.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.complete
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// Discard all buffered batches and reset completeness to `true`.
    pub fn clear(&mut self) {
        self.chunks.clear();
        self.samples.clear();
        self.complete = true;
    }

    /// Capture the current buffer prefix before a tentative run segment.
    #[must_use]
    pub fn mark(&self) -> AuxAudioMark {
        AuxAudioMark {
            chunks: self.chunks.len(),
            samples: self.samples.len(),
            last_len: self.chunks.last().map_or(0, |chunk| chunk.len),
            complete: self.complete,
        }
    }

    /// Roll back any tentative samples appended after `mark`.
    pub fn resume(&mut self, mark: AuxAudioMark) {
        let within = mark.chunks <= self.chunks.len() && mark.samples <= self.samples.len();
        self.chunks.truncate(mark.chunks);
        self.samples.truncate(mark.samples);
        if within {
            let valid_last = match self.chunks.last_mut() {
                Some(last)
                    if last
                        .offset
                        .checked_add(mark.last_len)
                        .is_some_and(|end| end <= self.samples.len()) =>
                {
                    last.len = mark.last_len;
                    true
                }
                Some(_) => false,
                None => mark.last_len == 0,
            };
            self.complete = mark.complete && valid_last;
        } else {
            self.complete = false;
        }
    }

    /// Discard all buffered batches for `path` (for example at a cut on
    /// hot-unplug or unit replacement). Other paths keep their buffered
    /// samples, compacted so the sample-tail invariant stays intact.
    ///
    /// Hot-plug events happen only at cuts (ADR-0002), never inside a
    /// tentative mid-frame run segment; calling `discard_path` invalidates any
    /// earlier [`AuxAudioMark`].
    pub fn discard_path(&mut self, path: DevicePath) {
        if !self.chunks.iter().any(|chunk| chunk.path == path) {
            return;
        }
        let mut new_samples = Vec::with_capacity(self.samples.len());
        let mut new_chunks = Vec::with_capacity(self.chunks.len());
        for chunk in &self.chunks {
            if chunk.path == path {
                continue;
            }
            if let Some(slice) = chunk
                .offset
                .checked_add(chunk.len)
                .and_then(|end| self.samples.get(chunk.offset..end))
            {
                let offset = new_samples.len();
                new_samples.extend_from_slice(slice);
                new_chunks.push(AuxAudioChunk { offset, ..*chunk });
            } else {
                self.complete = false;
            }
        }
        self.chunks = new_chunks;
        self.samples = new_samples;
    }

    /// Append one auxiliary speaker batch, coalescing contiguous samples for
    /// the same `(path, rate)`. An invalid, overlapping or backwards batch
    /// marks the buffer incomplete.
    pub fn push(&mut self, batch: AuxAudioBatch<'_>) {
        if batch.samples.is_empty() {
            if !batch.is_valid() {
                self.complete = false;
            }
            return;
        }
        if !self.complete || !batch.is_valid() {
            self.complete = false;
            return;
        }
        if let Some(prev) = self
            .chunks
            .iter()
            .rev()
            .find(|chunk| chunk.path == batch.path)
        {
            let prev_end = u64::try_from(prev.len)
                .ok()
                .and_then(|len| prev.first.checked_add(len));
            if prev_end.is_none_or(|end| batch.first < end) {
                self.complete = false;
                return;
            }
        }
        let merged = self.chunks.last_mut().is_some_and(|last| {
            let Ok(last_len_u64) = u64::try_from(last.len) else {
                return false;
            };
            let Some(expected_first) = last.first.checked_add(last_len_u64) else {
                return false;
            };
            let Some(new_len) = last.len.checked_add(batch.samples.len()) else {
                return false;
            };
            if last.path == batch.path
                && last.rate == batch.rate
                && expected_first == batch.first
                && last.offset.checked_add(last.len) == Some(self.samples.len())
                && u32::try_from(new_len).is_ok()
            {
                last.len = new_len;
                true
            } else {
                false
            }
        });
        if !merged {
            let offset = self.samples.len();
            self.chunks.push(AuxAudioChunk {
                path: batch.path,
                first: batch.first,
                rate: batch.rate,
                offset,
                len: batch.samples.len(),
            });
        }
        self.samples.extend_from_slice(batch.samples);
    }

    /// Drain all buffered batches in canonical `(path, first)` order,
    /// coalescing contiguous intervals for the same `(path, rate)`.
    ///
    /// Returns `true` if the drained interval was complete. If any pushed
    /// batch was invalid, overlapping or backwards, emits nothing, clears the
    /// buffer, resets completeness to `true` for the next interval and returns
    /// `false`.
    #[must_use]
    pub fn drain_ordered(&mut self, mut sink: impl FnMut(AuxAudioBatch<'_>)) -> bool {
        let was_complete = self.complete;
        if !was_complete {
            self.clear();
            return false;
        }
        if self.chunks.is_empty() {
            return true;
        }
        self.chunks.sort_by_key(|chunk| (chunk.path, chunk.first));
        if !self.sorted_chunks_valid() {
            self.clear();
            return false;
        }
        let mut scratch = Vec::new();
        let mut i = 0;
        while i < self.chunks.len() {
            let head = self.chunks[i];
            let mut total_len = head.len;
            let mut end = u64::try_from(head.len)
                .ok()
                .and_then(|len| head.first.checked_add(len));
            let mut j = i + 1;
            while j < self.chunks.len() {
                let next = self.chunks[j];
                let contiguous = end.is_some_and(|end_idx| {
                    next.path == head.path
                        && next.rate == head.rate
                        && next.first == end_idx
                        && total_len
                            .checked_add(next.len)
                            .and_then(|sum| u32::try_from(sum).ok())
                            .is_some()
                        && u64::try_from(next.len)
                            .ok()
                            .and_then(|len| end_idx.checked_add(len))
                            .is_some()
                });
                if !contiguous {
                    break;
                }
                total_len += next.len;
                end = end.and_then(|end_idx| {
                    u64::try_from(next.len)
                        .ok()
                        .and_then(|len| end_idx.checked_add(len))
                });
                j += 1;
            }
            if j == i + 1 {
                let Some(slice) = head
                    .offset
                    .checked_add(head.len)
                    .and_then(|slice_end| self.samples.get(head.offset..slice_end))
                else {
                    self.clear();
                    return false;
                };
                sink(AuxAudioBatch {
                    path: head.path,
                    first: head.first,
                    rate: head.rate,
                    samples: slice,
                });
            } else {
                scratch.clear();
                scratch.reserve(total_len);
                for chunk in &self.chunks[i..j] {
                    let Some(slice) = chunk
                        .offset
                        .checked_add(chunk.len)
                        .and_then(|slice_end| self.samples.get(chunk.offset..slice_end))
                    else {
                        self.clear();
                        return false;
                    };
                    scratch.extend_from_slice(slice);
                }
                sink(AuxAudioBatch {
                    path: head.path,
                    first: head.first,
                    rate: head.rate,
                    samples: &scratch,
                });
            }
            i = j;
        }
        self.clear();
        true
    }

    fn sorted_chunks_valid(&self) -> bool {
        let mut prev_for_path: Option<(DevicePath, u64)> = None;
        for chunk in &self.chunks {
            let Some(slice_end) = chunk.offset.checked_add(chunk.len) else {
                return false;
            };
            if slice_end > self.samples.len() {
                return false;
            }
            let Some(chunk_end) = u64::try_from(chunk.len)
                .ok()
                .and_then(|len| chunk.first.checked_add(len))
            else {
                return false;
            };
            if prev_for_path.is_some_and(|(prev_path, prev_end)| {
                prev_path == chunk.path && chunk.first < prev_end
            }) {
                return false;
            }
            prev_for_path = Some((chunk.path, chunk_end));
        }
        true
    }
}

impl AuxSink for AuxAudioBuffer {
    fn wants_aux_screens(&self) -> bool {
        false
    }

    fn aux_screen(&mut self, _: AuxScreenRef<'_>) {}

    fn aux_audio(&mut self, batch: AuxAudioBatch<'_>) {
        self.push(batch);
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use super::super::{FieldInfo, FieldPrefix, SourceLine, SourceSpan, Span};
    use super::*;

    const VMU_PATH_A: DevicePath = DevicePath {
        port: 0,
        sockets: [1, 0, 0],
    };
    const VMU_PATH_B: DevicePath = DevicePath {
        port: 1,
        sockets: [1, 0, 0],
    };
    const VMU_DESC: AuxScreenDesc = AuxScreenDesc {
        width: 48,
        height: 32,
        format: AuxPixelFormat::Mono,
        aspect: AuxAspect::SQUARE,
        mounting: AuxRotation::R180,
        icon_count: 4,
    };

    #[test]
    fn existing_video_types_keep_their_size() {
        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(size_of::<Span>(), 24);
            assert_eq!(size_of::<SourceSpan>(), 24);
            assert_eq!(size_of::<SourceLine>(), 24);
            assert_eq!(size_of::<FieldInfo>(), 64);
            assert_eq!(size_of::<FieldPrefix>(), 32);
        }
    }

    #[test]
    fn screen_desc_validation_and_rotation_geometry() {
        assert!(VMU_DESC.is_valid());
        assert_eq!(VMU_DESC.pixel_bytes(), Some(48 * 32));
        assert_eq!(VMU_DESC.valid_icons_mask(), 0b1111);
        assert_eq!(VMU_DESC.rotated_size(), (48, 32));

        let wide_aspect = AuxAspect {
            width: NonZeroU16::new(3).unwrap(),
            height: NonZeroU16::new(2).unwrap(),
        };
        let rotated = AuxScreenDesc {
            width: 32,
            height: 16,
            format: AuxPixelFormat::Gray8,
            aspect: wide_aspect,
            mounting: AuxRotation::R90,
            icon_count: 32,
        };
        assert!(rotated.is_valid());
        assert_eq!(rotated.valid_icons_mask(), u32::MAX);
        assert_eq!(rotated.rotated_size(), (16, 32));
        assert_eq!(
            rotated.rotated_aspect(),
            AuxAspect {
                width: NonZeroU16::new(2).unwrap(),
                height: NonZeroU16::new(3).unwrap(),
            }
        );

        let rgb = AuxScreenDesc {
            width: 4,
            height: 2,
            format: AuxPixelFormat::Rgb888,
            aspect: AuxAspect::SQUARE,
            mounting: AuxRotation::R270,
            icon_count: 0,
        };
        assert!(rgb.is_valid());
        assert_eq!(rgb.pixel_bytes(), Some(4 * 2 * 3));
        assert_eq!(rgb.valid_icons_mask(), 0);
        assert_eq!(rgb.rotated_size(), (2, 4));

        // Invalid descriptors: zero dimension, > 32 icons, u32 byte overflow.
        assert!(
            !AuxScreenDesc {
                width: 0,
                ..VMU_DESC
            }
            .is_valid()
        );
        assert!(
            !AuxScreenDesc {
                height: 0,
                ..VMU_DESC
            }
            .is_valid()
        );
        assert!(
            !AuxScreenDesc {
                icon_count: 33,
                ..VMU_DESC
            }
            .is_valid()
        );
        let overflow = AuxScreenDesc {
            width: u16::MAX,
            height: u16::MAX,
            format: AuxPixelFormat::Rgb888,
            ..VMU_DESC
        };
        assert_eq!(overflow.pixel_bytes_u32(), None);
        assert!(!overflow.is_valid());
    }

    #[test]
    fn aux1_golden_stream_ignores_presentation_metadata() {
        let desc = AuxScreenDesc {
            width: 2,
            height: 2,
            format: AuxPixelFormat::Mono,
            aspect: AuxAspect::SQUARE,
            mounting: AuxRotation::R180,
            icon_count: 4,
        };
        let pixels = [1, 0, 0, 1];
        let screen = AuxScreenRef {
            path: VMU_PATH_A,
            desc,
            powered: true,
            icons: 0b0101,
            pixels: &pixels,
        };
        assert!(screen.is_valid());

        let mut expected = Xxh64::new(0);
        expected.put(b"AUX1");
        expected.put(&0_u32.to_be_bytes());
        expected.put(&[1, 0, 0]);
        expected.put(&2_u16.to_be_bytes());
        expected.put(&2_u16.to_be_bytes());
        expected.put(&[0, 4, 1]);
        expected.put(&5_u32.to_be_bytes());
        expected.put(&4_u32.to_be_bytes());
        expected.put(&pixels);
        let golden = expected.finish();
        assert_eq!(screen.digest(), Some(golden));

        // Presentation metadata (mounting rotation and aspect) does not affect AUX1.
        let rotated_screen = AuxScreenRef {
            desc: AuxScreenDesc {
                mounting: AuxRotation::R90,
                aspect: AuxAspect {
                    width: NonZeroU16::new(4).unwrap(),
                    height: NonZeroU16::new(3).unwrap(),
                },
                ..desc
            },
            ..screen
        };
        assert_eq!(rotated_screen.digest(), Some(golden));
    }

    #[test]
    fn screen_ref_rejects_invalid_fields_and_detects_canonical_changes() {
        let desc = AuxScreenDesc {
            width: 2,
            height: 2,
            format: AuxPixelFormat::Mono,
            aspect: AuxAspect::SQUARE,
            mounting: AuxRotation::R180,
            icon_count: 4,
        };
        let pixels = [1, 0, 0, 1];
        let screen = AuxScreenRef {
            path: VMU_PATH_A,
            desc,
            powered: true,
            icons: 0b0101,
            pixels: &pixels,
        };
        let golden = screen.digest().unwrap();

        for changed in [
            AuxScreenRef {
                path: VMU_PATH_B,
                ..screen
            },
            AuxScreenRef {
                powered: false,
                ..screen
            },
            AuxScreenRef {
                icons: 0b0100,
                ..screen
            },
            AuxScreenRef {
                pixels: &[1, 1, 0, 1],
                ..screen
            },
        ] {
            assert_ne!(changed.digest(), Some(golden));
        }

        let bad_path = DevicePath {
            port: 0,
            sockets: [0, 1, 0],
        };
        for invalid in [
            AuxScreenRef {
                path: bad_path,
                ..screen
            },
            AuxScreenRef {
                icons: 0b1_0000,
                ..screen
            },
            AuxScreenRef {
                pixels: &[1, 0, 0],
                ..screen
            },
            AuxScreenRef {
                pixels: &[1, 2, 0, 1],
                ..screen
            },
        ] {
            assert_eq!(invalid.digest(), None);
        }
    }

    #[test]
    fn aux_audio_axa1_golden_stream_and_validation() {
        let samples = [1200_i16, -1200, 0, 32767];
        let batch = AuxAudioBatch {
            path: VMU_PATH_A,
            first: 48_000,
            rate: 48_000,
            samples: &samples,
        };
        assert!(batch.is_valid());

        let mut expected = Xxh64::new(0);
        expected.put(b"AXA1");
        expected.put(&0_u32.to_be_bytes());
        expected.put(&[1, 0, 0]);
        expected.put(&48_000_u64.to_be_bytes());
        expected.put(&48_000_u32.to_be_bytes());
        expected.put(&4_u32.to_be_bytes());
        for sample in samples {
            expected.put(&sample.to_be_bytes());
        }
        assert_eq!(batch.digest(), Some(expected.finish()));

        // Invalid path, zero rate, or end-index overflow return None.
        assert_eq!(
            aux_audio_digest(
                DevicePath {
                    port: 0,
                    sockets: [0, 1, 0],
                },
                0,
                48_000,
                &samples
            ),
            None
        );
        assert_eq!(aux_audio_digest(VMU_PATH_A, 0, 0, &samples), None);
        assert_eq!(aux_audio_digest(VMU_PATH_A, u64::MAX, 48_000, &[1]), None);
    }

    /// Synthetic clocked passive auxiliary part (48 × 32 mono LCD + piezo square wave).
    #[derive(Clone, Eq, PartialEq)]
    struct SyntheticVmu {
        pixels: Vec<u8>,
        powered: bool,
        icons: u32,
        buzzer_half_period_samples: u16,
        next_sample: u64,
        phase: u16,
        high: bool,
        buttons: u8,
    }

    impl SyntheticVmu {
        const TICKS_PER_SAMPLE: u64 = 100;
        const RATE: u32 = 48_000;

        fn new(buzzer_half_period_samples: u16) -> Self {
            Self {
                pixels: vec![0; 48 * 32],
                powered: true,
                icons: 0b0010,
                buzzer_half_period_samples,
                next_sample: 0,
                phase: 0,
                high: false,
                buttons: 0,
            }
        }

        fn set_dot(&mut self, x: usize, y: usize, on: bool) {
            self.pixels[y * 48 + x] = u8::from(on);
        }

        fn set_buttons(&mut self, buttons: u8) {
            self.buttons = buttons;
            // Reflect button presses on row 0 as an observable deterministic pattern.
            for bit in 0..8 {
                self.set_dot(bit, 0, (buttons >> bit) & 1 != 0);
            }
        }
    }

    impl AuxPart for SyntheticVmu {
        fn screen_desc(&self) -> AuxScreenDesc {
            VMU_DESC
        }

        fn has_speaker(&self) -> bool {
            true
        }

        fn next_change(&self) -> u64 {
            if self.buzzer_half_period_samples == 0 {
                u64::MAX
            } else {
                (self.next_sample + 1) * Self::TICKS_PER_SAMPLE
            }
        }

        fn advance_to<S: AuxSink + ?Sized>(&mut self, path: DevicePath, at: u64, sink: &mut S) {
            let target_samples = at / Self::TICKS_PER_SAMPLE;
            if target_samples <= self.next_sample {
                return;
            }
            let first = self.next_sample;
            let count = usize::try_from(target_samples - first).unwrap();
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                if self.buzzer_half_period_samples == 0 {
                    out.push(0);
                } else {
                    if self.phase == 0 {
                        self.high = !self.high;
                        self.phase = self.buzzer_half_period_samples;
                    }
                    self.phase -= 1;
                    out.push(if self.high { 4_000 } else { -4_000 });
                }
            }
            self.next_sample = target_samples;
            sink.aux_audio(AuxAudioBatch {
                path,
                first,
                rate: Self::RATE,
                samples: &out,
            });
        }

        fn screen(&self, path: DevicePath) -> AuxScreenRef<'_> {
            AuxScreenRef {
                path,
                desc: VMU_DESC,
                powered: self.powered,
                icons: self.icons,
                pixels: &self.pixels,
            }
        }
    }

    #[test]
    fn clocked_passive_part_is_split_and_rollback_invariant() {
        let end_tick = 2_000; // 20 audio samples.

        // Uninterrupted run.
        let mut straight = SyntheticVmu::new(3);
        straight.set_buttons(0b1010_0101);
        let mut straight_audio = AuxAudioBuffer::new();
        straight.advance_to(VMU_PATH_A, end_tick, &mut straight_audio);
        let straight_screen = straight.screen(VMU_PATH_A).digest().unwrap();
        let mut straight_batches = Vec::new();
        assert!(straight_audio.drain_ordered(|batch| {
            straight_batches.push((batch.path, batch.first, batch.digest().unwrap()));
        }));
        assert_eq!(straight_batches.len(), 1);

        // Split run with a debugger stop, discarded tentative suffix and resume.
        let mut split = SyntheticVmu::new(3);
        split.set_buttons(0b1010_0101);
        let mut split_audio = AuxAudioBuffer::new();
        split.advance_to(VMU_PATH_A, 650, &mut split_audio);
        let saved_vmu = split.clone();
        let mark = split_audio.mark();
        // Tentative suffix after a stop that gets discarded.
        split.advance_to(VMU_PATH_A, 1_550, &mut split_audio);
        // Restore state and audio buffer mark, then replay to the end in chunks.
        split = saved_vmu;
        split_audio.resume(mark);
        for tick in [1_000, 1_350, end_tick] {
            split.advance_to(VMU_PATH_A, tick, &mut split_audio);
        }
        assert!(split_audio.is_complete());
        assert_eq!(split.screen(VMU_PATH_A).digest(), Some(straight_screen));
        let mut split_batches = Vec::new();
        assert!(split_audio.drain_ordered(|batch| {
            split_batches.push((batch.path, batch.first, batch.digest().unwrap()));
        }));
        assert_eq!(split_batches, straight_batches);

        // Unit sink discards at zero cost without wanting screen pixels.
        assert!(!().wants_aux_screens());
        split.deliver_screen(VMU_PATH_A, &mut ());
    }

    #[test]
    fn interleaved_multi_part_audio_drains_in_path_order_and_coalesces() {
        let mut a = SyntheticVmu::new(2);
        let mut b = SyntheticVmu::new(5);
        let mut buf = AuxAudioBuffer::new();

        // Interleave path B and path A across several sub-steps.
        for tick in [400, 900, 1_400] {
            b.advance_to(VMU_PATH_B, tick, &mut buf);
            a.advance_to(VMU_PATH_A, tick, &mut buf);
        }
        let mut drained = Vec::new();
        assert!(buf.drain_ordered(|batch| {
            drained.push((batch.path, batch.first, batch.samples.to_vec()));
        }));
        assert_eq!(drained.len(), 2);
        assert_eq!(drained[0].0, VMU_PATH_A);
        assert_eq!(drained[1].0, VMU_PATH_B);
        assert_eq!(drained[0].1, 0);
        assert_eq!(drained[1].1, 0);
        assert_eq!(drained[0].2.len(), 14);
        assert_eq!(drained[1].2.len(), 14);

        // Compare against sequential reference runs.
        let mut ref_a = SyntheticVmu::new(2);
        let mut ref_b = SyntheticVmu::new(5);
        let mut ref_buf = AuxAudioBuffer::new();
        ref_a.advance_to(VMU_PATH_A, 1_400, &mut ref_buf);
        ref_b.advance_to(VMU_PATH_B, 1_400, &mut ref_buf);
        let mut expected = Vec::new();
        assert!(ref_buf.drain_ordered(|batch| {
            expected.push((batch.path, batch.first, batch.samples.to_vec()));
        }));
        assert_eq!(drained, expected);
    }

    #[test]
    fn audio_buffer_keeps_gaps_separate_and_rejects_invalid_or_overlapping() {
        let mut buf = AuxAudioBuffer::new();
        buf.push(AuxAudioBatch {
            path: VMU_PATH_A,
            first: 0,
            rate: 48_000,
            samples: &[1, 2],
        });
        // Gap at sample index 2..10 must not coalesce.
        buf.push(AuxAudioBatch {
            path: VMU_PATH_A,
            first: 10,
            rate: 48_000,
            samples: &[3, 4],
        });
        assert!(buf.is_complete());
        let mut parts = Vec::new();
        assert!(buf.drain_ordered(|batch| parts.push((batch.first, batch.samples.to_vec()))));
        assert_eq!(parts, vec![(0, vec![1, 2]), (10, vec![3, 4])]);

        // An invalid batch flips completeness to false; draining emits nothing and returns false.
        buf.push(AuxAudioBatch {
            path: VMU_PATH_A,
            first: 0,
            rate: 48_000,
            samples: &[7],
        });
        buf.push(AuxAudioBatch {
            path: VMU_PATH_A,
            first: 1,
            rate: 0,
            samples: &[1],
        });
        assert!(!buf.is_complete());
        let mut emitted = Vec::new();
        assert!(!buf.drain_ordered(|batch| emitted.push(batch.first)));
        assert!(emitted.is_empty());
        assert!(buf.is_complete());

        // Overlapping or backwards timestamps for one path mark incomplete.
        buf.push(AuxAudioBatch {
            path: VMU_PATH_A,
            first: 10,
            rate: 48_000,
            samples: &[1, 2, 3, 4],
        });
        let before_overlap = buf.mark();
        buf.push(AuxAudioBatch {
            path: VMU_PATH_A,
            first: 12,
            rate: 48_000,
            samples: &[5],
        });
        assert!(!buf.is_complete());
        buf.resume(before_overlap);
        assert!(buf.is_complete());
        buf.push(AuxAudioBatch {
            path: VMU_PATH_A,
            first: 5,
            rate: 48_000,
            samples: &[5],
        });
        assert!(!buf.is_complete());
        assert!(!buf.drain_ordered(|batch| emitted.push(batch.first)));
        assert!(emitted.is_empty());
    }

    #[test]
    fn audio_buffer_discard_path_compacts_and_resume_checks_bounds() {
        let mut buf = AuxAudioBuffer::new();
        let empty_mark = buf.mark();
        // discard_path compacts remaining samples so subsequent contiguous pushes
        // coalesce with the right PCM rather than reading discarded bytes.
        buf.push(AuxAudioBatch {
            path: VMU_PATH_B,
            first: 0,
            rate: 48_000,
            samples: &[10, 11],
        });
        buf.push(AuxAudioBatch {
            path: VMU_PATH_A,
            first: 0,
            rate: 48_000,
            samples: &[20, 21],
        });
        buf.discard_path(VMU_PATH_A);
        buf.push(AuxAudioBatch {
            path: VMU_PATH_B,
            first: 2,
            rate: 48_000,
            samples: &[12],
        });
        let mut kept = Vec::new();
        assert!(buf.drain_ordered(|batch| kept.push((batch.path, batch.samples.to_vec()))));
        assert_eq!(kept, vec![(VMU_PATH_B, vec![10, 11, 12])]);

        buf.resume(empty_mark);
        assert!(buf.is_complete());
        // Resuming past the buffer marks it incomplete.
        buf.resume(AuxAudioMark {
            chunks: 5,
            samples: 5,
            last_len: 0,
            complete: true,
        });
        assert!(!buf.is_complete());
    }
}
