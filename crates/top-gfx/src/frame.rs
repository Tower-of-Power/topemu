// SPDX-License-Identifier: MPL-2.0
use crossbeam_queue::ArrayQueue;
use std::{
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};
use top_host_api::{FrameLayout, FrameRef};

use crate::{GfxError, PixelFormat};

/// Copy the visible rectangle into tightly packed 0x00RRGGBB words.
/// Ignores row padding and the unused high bits of each pixel.
///
/// # Errors
/// Returns [`GfxError::InvalidFrame`] if the source layout cannot be read.
pub fn copy_xrgb8888(words: &mut Vec<u32>, source: FrameRef<'_>) -> Result<(), GfxError> {
    let bpp = if source.format == PixelFormat::Xrgb8888 {
        4
    } else {
        2
    };
    let row = (source.width as usize)
        .checked_mul(bpp)
        .ok_or(GfxError::InvalidFrame)?;
    let pitch = source.pitch as usize;
    let height = source.height as usize;
    if row == 0
        || height == 0
        || pitch < row
        || source.width.checked_mul(4).is_none()
        || (height - 1)
            .checked_mul(pitch)
            .and_then(|n| n.checked_add(row))
            .is_none_or(|n| n > source.pixels.len())
    {
        return Err(GfxError::InvalidFrame);
    }
    words.clear();
    for y in 0..height {
        let data = &source.pixels[y * pitch..y * pitch + row];
        if source.format == PixelFormat::Xrgb8888 {
            words.extend(
                data.chunks_exact(4)
                    .map(|p| u32::from_ne_bytes([p[0], p[1], p[2], p[3]]) & 0x00ff_ffff),
            );
        } else {
            words.extend(data.chunks_exact(2).map(|p| {
                let [r, g, b, _] = super::reference::unpack(source.format, p);
                u32::from_be_bytes([0, r, g, b])
            }));
        }
    }
    Ok(())
}

#[derive(Debug)]
pub struct OwnedFrame {
    pixels: Vec<u8>,
    raster_view: Option<Range<usize>>,
    layout: FrameLayout,
    integer_lines: u32,
    row_step: u32,
    pub palette: Option<std::sync::Arc<top_host_api::PalettePixels>>,
    pub gun_geometry: Option<top_host_api::GunGeometry>,
}
impl From<FrameRef<'_>> for OwnedFrame {
    fn from(f: FrameRef<'_>) -> Self {
        Self {
            pixels: f.pixels.to_vec(),
            raster_view: None,
            layout: f.into(),
            integer_lines: f.height,
            row_step: 1,
            gun_geometry: None,
            palette: None,
        }
    }
}
impl OwnedFrame {
    /// Adopt a resolved raster allocation and expose its pitched crop.
    ///
    /// # Panics
    /// The view must be a valid byte range in the allocation.
    #[must_use]
    pub fn from_raster(pixels: Vec<u8>, view: Range<usize>, layout: FrameLayout) -> Self {
        assert!(pixels.get(view.clone()).is_some());
        Self {
            pixels,
            raster_view: Some(view),
            layout,
            integer_lines: layout.height,
            row_step: 1,
            palette: None,
            gun_geometry: None,
        }
    }

    /// The storage belongs to the resolver's raster pool when this is true.
    #[must_use]
    pub const fn is_raster_backed(&self) -> bool {
        self.raster_view.is_some()
    }

    /// Return the entire backing allocation, including bytes outside the view.
    #[must_use]
    pub fn into_pixel_storage(self) -> Vec<u8> {
        self.pixels
    }

    /// Copy a new frame into the existing allocation and replace its metadata.
    pub fn refill(&mut self, frame: FrameRef<'_>) {
        self.pixels.clear();
        self.pixels.extend_from_slice(frame.pixels);
        self.raster_view = None;
        self.layout = frame.into();
        self.integer_lines = frame.height;
        self.row_step = 1;
        self.gun_geometry = None;
        self.palette = None;
    }

    /// Source line count for integer scaling. The producer may override the
    /// surface height when the picture occupies only part of the raster.
    #[must_use]
    pub const fn integer_lines(&self) -> u32 {
        self.integer_lines
    }

    pub const fn set_integer_lines(&mut self, lines: u32) {
        self.integer_lines = lines;
    }

    /// Rows from one row of a field to the next: two in a picture that
    /// [`crate::deinterlace`] made of two fields.
    #[must_use]
    pub const fn row_step(&self) -> u32 {
        self.row_step
    }

    /// Fill this buffer with the woven picture of `field`, whose rows are
    /// twice as many as those of `field`.
    pub fn refill_woven(&mut self, woven: FrameRef<'_>, field: &Self) {
        self.refill(woven);
        self.integer_lines = field.integer_lines;
        self.row_step = 2;
        self.gun_geometry = field.gun_geometry.map(|mut geometry| {
            geometry.source[1] *= 2;
            geometry.active[1] *= 2;
            geometry.active[3] *= 2;
            geometry
        });
        // Attribution belongs to the dots of one field.
        self.palette = None;
    }

    #[must_use]
    pub fn as_frame(&self) -> FrameRef<'_> {
        let pixels = self
            .raster_view
            .as_ref()
            .map_or(self.pixels.as_slice(), |view| &self.pixels[view.clone()]);
        self.layout.view(pixels)
    }
}
/// The bytes one draw shows: which stored picture, and where in it the
/// shown view starts. Two equal values always name equal bytes for views of
/// one size, pitch and format. Only [`Picture::content`] makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Content {
    picture: u64,
    origin: usize,
}

/// A place that holds the picture to show. [`Picture::set`] is the only way
/// to change it, and it gives the new content an identity no other picture
/// in the process ever had. The stored frame is lent out read-only, so
/// changed pixels cannot keep an old identity. Moving or swapping the whole
/// place keeps frame and identity together.
#[derive(Debug, Default)]
pub struct Picture {
    frame: Option<OwnedFrame>,
    id: u64,
}

impl Picture {
    /// Store `frame` and return the one it replaces.
    pub fn set(&mut self, frame: Option<OwnedFrame>) -> Option<OwnedFrame> {
        static LAST: AtomicU64 = AtomicU64::new(0);
        // Only uniqueness matters, not the order between threads.
        self.id = LAST.fetch_add(1, Ordering::Relaxed) + 1;
        std::mem::replace(&mut self.frame, frame)
    }

    /// The identity of `view`, which must be a crop of the stored frame.
    /// `None` for pixels that lie anywhere else.
    #[must_use]
    pub fn content(&self, view: FrameRef<'_>) -> Option<Content> {
        let whole = self.frame.as_ref()?.as_frame().pixels;
        // An offset inside the stored buffer. The address itself is never an
        // identity, because buffers are recycled.
        let origin = view
            .pixels
            .as_ptr()
            .addr()
            .checked_sub(whole.as_ptr().addr())?;
        (origin.checked_add(view.pixels.len())? <= whole.len()).then_some(Content {
            picture: self.id,
            origin,
        })
    }
}

impl std::ops::Deref for Picture {
    type Target = Option<OwnedFrame>;

    fn deref(&self) -> &Self::Target {
        &self.frame
    }
}

#[derive(Debug)]
pub struct HwLease(pub u64);
#[derive(Debug)]
pub enum FramePacket {
    Software(OwnedFrame),
    /// Clear the current picture after a failed presentation pass.
    Blank,
    Duplicate,
    Hardware(HwLease),
}

/// The two-slot, newest-wins hand-off of ADR-0006 §2.5, for **one**
/// producer and **one** consumer. Neither side waits for the other. A
/// producer may reclaim an evicted packet immediately, even when the
/// presenter is idle or still holds its last frame.
///
/// Every packet posted leaves exactly once: from `take`, through `take`'s
/// reclamation hook, or as the return value of `post`. A hardware lease is
/// therefore never lost. `dropped` counts the last two.
pub struct Mailbox<T = FramePacket> {
    pending: ArrayQueue<T>,
    dropped: AtomicU64,
}
impl<T> Default for Mailbox<T> {
    fn default() -> Self {
        Self {
            pending: ArrayQueue::new(2),
            dropped: AtomicU64::default(),
        }
    }
}
/// Packets which refer to the previous picture can coalesce in the mailbox.
pub trait MailboxPacket {
    fn is_duplicate(&self) -> bool;
}

impl MailboxPacket for FramePacket {
    fn is_duplicate(&self) -> bool {
        matches!(self, Self::Duplicate)
    }
}

impl<T: MailboxPacket> Mailbox<T> {
    /// Returns any displaced packet so the caller can release a hardware
    /// lease or reuse a buffer. A `Duplicate` posted while a packet is
    /// pending comes straight back: the pending picture already shows it.
    #[must_use]
    pub fn post(&self, packet: T) -> Option<T> {
        // Within a producer's frame stream a duplicate means "show that
        // image again". An outstanding image already satisfies it.
        let displaced = if packet.is_duplicate() && !self.pending.is_empty() {
            Some(packet)
        } else {
            self.pending.force_push(packet)
        };
        if displaced.is_some() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        displaced
    }

    /// Take the newest pending frame; return an overtaken packet through
    /// the reclamation hook. At most two pops even under continuous posting.
    #[must_use]
    pub fn take(&self, mut reclaim: impl FnMut(T)) -> Option<T> {
        let first = self.pending.pop()?;
        let Some(next) = self.pending.pop() else {
            return Some(first);
        };
        self.dropped.fetch_add(1, Ordering::Relaxed);
        if next.is_duplicate() {
            reclaim(next);
            Some(first)
        } else {
            reclaim(first);
            Some(next)
        }
    }
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raster_crop_transfers_storage_and_preserves_a_pitched_view() {
        let pixels: Vec<u8> = (0..32).collect();
        let cropped = pixels[4..28].as_ptr();
        let layout = FrameLayout {
            width: 2,
            height: 2,
            pitch: 12,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: top_host_api::Ratio {
                numerator: 4,
                denominator: std::num::NonZeroU64::new(3).unwrap(),
            },
            field: None,
        };
        let mut frame = OwnedFrame::from_raster(pixels, 4..28, layout);
        assert_eq!(frame.as_frame().pixels.as_ptr(), cropped);
        assert!(frame.as_frame().pixels.iter().copied().eq(4..28));
        assert_eq!(frame.as_frame().pitch, 12);
        frame.refill(layout.view(&[9; 24]));
        assert!(!frame.is_raster_backed());
        assert_eq!(frame.as_frame(), layout.view(&[9; 24]));
    }

    #[test]
    fn a_picture_changes_identity_with_its_content_and_its_crop() {
        let layout = FrameLayout {
            width: 1,
            height: 1,
            pitch: 4,
            format: top_host_api::PixelFormat::Xrgb8888,
            aspect: top_host_api::Ratio {
                numerator: 1,
                denominator: std::num::NonZeroU64::MIN,
            },
            field: None,
        };
        let pixels = [7; 8];
        let mut picture = Picture::default();
        assert_eq!(picture.content(layout.view(&pixels)), None);
        picture.set(Some(layout.view(&pixels).into()));
        let identity = |picture: &Picture, start: usize| {
            let whole = picture.as_ref().unwrap().as_frame().pixels;
            picture.content(layout.view(&whole[start..])).unwrap()
        };
        let first = identity(&picture, 0);
        assert_eq!(identity(&picture, 0), first);
        assert_ne!(identity(&picture, 4), first);
        // Pixels stored elsewhere have no identity, even when they are equal.
        assert_eq!(picture.content(layout.view(&pixels)), None);
        // The same allocation comes back: the identity must still be new.
        let recycled = picture.set(None);
        assert_eq!(picture.content(layout.view(&pixels)), None);
        picture.set(recycled);
        assert_ne!(identity(&picture, 0), first);
        // Moving the place moves the identity with the frame.
        let before = identity(&picture, 0);
        let moved = std::mem::take(&mut picture);
        assert!(picture.is_none());
        assert_eq!(identity(&moved, 0), before);
    }

    #[test]
    fn idle_consumer_never_holds_up_publishing() {
        let mailbox = Mailbox::default();
        drop(mailbox.post(FramePacket::Hardware(HwLease(0))));
        let front = mailbox.take(drop);
        std::thread::scope(|s| {
            s.spawn(|| {
                for id in 1..=10000 {
                    drop(mailbox.post(FramePacket::Hardware(HwLease(id))));
                }
            });
        });
        assert!(matches!(front, Some(FramePacket::Hardware(HwLease(0)))));
        drop(mailbox.post(FramePacket::Duplicate));
        assert_eq!(mailbox.dropped(), 9999);
        assert!(matches!(
            mailbox.take(drop),
            Some(FramePacket::Hardware(HwLease(10000)))
        ));
        assert_eq!(mailbox.dropped(), 10000);
        assert!(mailbox.take(drop).is_none());
    }
    fn lease(packet: &FramePacket) -> Option<u64> {
        match packet {
            FramePacket::Hardware(HwLease(id)) => Some(*id),
            _ => None,
        }
    }
    #[test]
    fn duplicates_never_displace_a_picture() {
        let mailbox = Mailbox::default();
        let mut reclaimed = Vec::new();
        // Alone, a duplicate is delivered: show the last picture again.
        assert!(mailbox.post(FramePacket::Duplicate).is_none());
        assert!(matches!(
            mailbox.take(|p| reclaimed.push(p)),
            Some(FramePacket::Duplicate)
        ));
        // Behind a pending picture it is dropped, and the picture stays.
        assert!(mailbox.post(FramePacket::Hardware(HwLease(1))).is_none());
        assert!(matches!(
            mailbox.post(FramePacket::Duplicate),
            Some(FramePacket::Duplicate)
        ));
        assert_eq!(
            mailbox.take(|p| reclaimed.push(p)).as_ref().and_then(lease),
            Some(1)
        );
        // A picture posted after a pending duplicate overtakes it.
        assert!(mailbox.post(FramePacket::Duplicate).is_none());
        assert!(mailbox.post(FramePacket::Hardware(HwLease(2))).is_none());
        assert_eq!(
            mailbox.take(|p| reclaimed.push(p)).as_ref().and_then(lease),
            Some(2)
        );
        assert!(matches!(reclaimed[..], [FramePacket::Duplicate]));
        assert_eq!(mailbox.dropped(), 2);
    }
    /// A consumer takes while the producer posts. Pictures arrive in rising
    /// order and end with the newest, and each lease leaves the mailbox
    /// exactly once, whichever of the three ways it leaves.
    #[test]
    fn concurrent_take_sees_rising_frames_and_every_lease_once() {
        use std::sync::atomic::AtomicBool;
        const LAST: u64 = 20_000;
        let mailbox = Mailbox::default();
        let done = AtomicBool::new(false);
        let mut taken = Vec::new();
        let mut reclaimed = Vec::new();
        let displaced = std::thread::scope(|s| {
            let producer = s.spawn(|| {
                let mut displaced = Vec::new();
                for id in 1..=LAST {
                    displaced.extend(mailbox.post(FramePacket::Hardware(HwLease(id))));
                    if id % 3 == 0 {
                        displaced.extend(mailbox.post(FramePacket::Duplicate));
                    }
                }
                done.store(true, Ordering::Release);
                displaced
            });
            loop {
                // Read the flag first: an empty mailbox seen after it is final.
                let finished = done.load(Ordering::Acquire);
                match mailbox.take(|p| reclaimed.push(p)) {
                    Some(packet) => taken.push(packet),
                    None if finished => break,
                    None => std::hint::spin_loop(),
                }
            }
            producer.join().unwrap()
        });
        let shown: Vec<u64> = taken.iter().filter_map(lease).collect();
        assert!(shown.is_sorted_by(|a, b| a < b));
        assert_eq!(shown.last(), Some(&LAST));
        let mut all: Vec<u64> = taken
            .iter()
            .chain(&reclaimed)
            .chain(&displaced)
            .filter_map(lease)
            .collect();
        all.sort_unstable();
        assert!(all.into_iter().eq(1..=LAST));
        assert_eq!(
            mailbox.dropped(),
            (reclaimed.len() + displaced.len()) as u64
        );
    }
}
