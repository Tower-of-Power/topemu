// SPDX-License-Identifier: MPL-2.0
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering, fence},
        mpsc,
    },
};
use top_gfx::{
    FramePacket, Mailbox, MailboxPacket, OwnedFrame,
    deinterlace::{Deinterlacer, Interlace},
};
use top_host_api::{FrameRef, Parity, PixelFormat};

use crate::performance::latency::{FieldInput, ShownInput};
use top_session::{SealedField, SealedFieldResolver};

/// Pictures the core has handed to the shell since the game started.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PictureActivity {
    /// Pictures put in the mailbox, duplicates included.
    pub posted: u64,
    /// Pictures whose pixels were copied out of the session on the core
    /// thread, and the bytes of those copies. A Mega Drive picture travels as
    /// shared colour codes and is not copied.
    pub copied: u64,
    pub copied_bytes: u64,
    /// Pictures that a newer one replaced before the shell took them. Two can
    /// wait at once, so the older one counts when the shell takes the newer.
    pub displaced: u64,
    pub refresh: crate::RefreshActivity,
}

impl fmt::Display for PictureActivity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Pictures: posted {} | copied {}, {} MiB | displaced {} | {}",
            self.posted,
            self.copied,
            crate::rewind_worker::Mib(self.copied_bytes),
            self.displaced,
            self.refresh,
        )
    }
}

pub(crate) enum Picture {
    Frame(FramePacket),
    Native(Arc<SealedField>, u32),
}

struct HeldPicture {
    picture: Picture,
    timing: Option<crate::performance::FieldTiming>,
    input: Option<FieldInput>,
}

struct Delivery {
    picture: Picture,
    /// The position of the picture in the order of posting.
    serial: u64,
    ticket: Option<u64>,
    timing: Option<crate::performance::FieldTiming>,
    input: Option<FieldInput>,
}

impl MailboxPacket for Delivery {
    fn is_duplicate(&self) -> bool {
        self.ticket.is_none() && matches!(self.picture, Picture::Frame(FramePacket::Duplicate))
    }
}

/// The shell's single-consumer end of the frame mailbox. A linked Game
/// Gear frame travels intact as one software picture so both presenter
/// crops always show the same field.
pub struct FrameReceiver {
    mailbox: Arc<Mailbox<Delivery>>,
    woken: Arc<AtomicBool>,
    buffers: mpsc::SyncSender<OwnedFrame>,
    codes: mpsc::SyncSender<Arc<SealedField>>,
    resolver: Option<SealedFieldResolver>,
    /// How interlaced pictures are shown. Bob and Single both pass the native
    /// field: it is drawn at the height of the frame, so repeated rows would
    /// add nothing.
    pub interlace: Interlace,
    deinterlacer: Deinterlacer,
    /// A buffer for the next woven picture.
    woven: Option<OwnedFrame>,
    pub timing: Option<crate::performance::FieldTiming>,
    /// The input behind the last packet taken, if it was a new picture.
    pub input: Option<FieldInput>,
    shown_input: ShownInput,
    /// The serial of the last packet taken.
    taken: u64,
}

impl FrameReceiver {
    /// Returns the newest packet. Older software packets are recycled.
    pub fn take(&mut self) -> Option<FramePacket> {
        self.take_for_present().map(|(frame, _)| frame)
    }

    /// Take a packet and its presentation ticket, if the core is paced by
    /// the presenter. A ticket must be acknowledged even for a duplicate.
    pub fn take_for_present(&mut self) -> Option<(FramePacket, Option<u64>)> {
        self.take_timed(None)
    }

    /// As in [`Self::take_for_present`], timing the take before resolving
    /// colour codes or weaving the selected picture.
    pub fn take_timed(
        &mut self,
        clock: Option<&dyn crate::Clock>,
    ) -> Option<(FramePacket, Option<u64>)> {
        self.woken.store(false, Ordering::SeqCst);
        fence(Ordering::SeqCst);
        let reclaim = |picture| match picture {
            Picture::Frame(FramePacket::Software(frame)) => {
                let _ = self.buffers.try_send(frame);
            }
            Picture::Native(field, _) => {
                let _ = self.codes.try_send(field);
            }
            Picture::Frame(_) => {}
        };
        let mut overtaken = None;
        let Delivery {
            mut picture,
            serial,
            ticket,
            timing,
            input,
        } = self.mailbox.take(|packet| overtaken = Some(packet))?;
        let taken = clock.map(crate::Clock::now);
        if let Some(older) = overtaken {
            // Both fields can arrive between two presents. Keep the older
            // one as weave history before returning its buffer. Only the
            // newest delivery supplies a picture, timing, input and ticket.
            if self.interlace == Interlace::Weave
                && self.taken < older.serial
                && older.serial < serial
                && let Picture::Frame(FramePacket::Software(field)) = &older.picture
            {
                self.deinterlacer
                    .deinterlace(field.as_frame(), self.interlace);
            }
            reclaim(older.picture);
        }
        if serial < self.taken {
            // The core took this picture back for a ticket while the shell
            // took a newer one. Only the ticket still counts.
            reclaim(picture);
            picture = Picture::Frame(FramePacket::Duplicate);
        } else {
            self.taken = serial;
        }
        self.timing = timing;
        // A repeated picture cannot show what its field latched.
        self.input = input
            .filter(|_| !matches!(picture, Picture::Frame(FramePacket::Duplicate)))
            .and_then(|input| self.shown_input.take(input))
            .map(|input| FieldInput { taken, ..input });
        let frame = match picture {
            Picture::Frame(FramePacket::Software(frame)) => {
                FramePacket::Software(self.weave(frame))
            }
            Picture::Frame(frame) => frame,
            Picture::Native(field, lines) => {
                let (storage, view, layout) = self.resolver.get_or_insert_default().resolve(&field);
                let mut pixels = OwnedFrame::from_raster(storage, view, layout);
                pixels.gun_geometry = field.gun_geometry();
                pixels.palette = field.palette_pixels();
                set_lines(&mut pixels, lines);
                let _ = self.codes.try_send(field);
                FramePacket::Software(self.weave(pixels))
            }
        };
        Some((frame, ticket))
    }

    /// Join a field to the preceding field when available. A gap in the
    /// field numbers makes this one stand alone.
    fn weave(&mut self, field: OwnedFrame) -> OwnedFrame {
        let view = field.as_frame();
        if self.interlace != Interlace::Weave
            || view.format != PixelFormat::Xrgb8888
            || view
                .field
                .is_none_or(|info| info.parity == Parity::Progressive)
        {
            self.deinterlacer.invalidate();
            return field;
        }
        let picture = self.deinterlacer.deinterlace(view, Interlace::Weave);
        let mut woven = self.woven.take().unwrap_or_else(|| picture.into());
        woven.refill_woven(picture, &field);
        self.recycle(field);
        woven
    }

    /// Return a picture after the presenter has finished using its bytes.
    pub fn recycle(&mut self, frame: OwnedFrame) {
        if frame.is_raster_backed() {
            self.resolver
                .get_or_insert_default()
                .recycle(frame.into_pixel_storage());
        } else if frame.row_step() == 2 {
            self.woven = Some(frame);
        } else {
            let _ = self.buffers.try_send(frame);
        }
    }

    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.mailbox.dropped()
    }
}

pub(crate) struct FrameSender {
    pub duplicated: u64,
    /// Without `displaced`, which the mailbox counts.
    activity: PictureActivity,
    /// The synchronized presents, which the driver counts.
    pub refresh: crate::RefreshActivity,
    /// The picture of a field that was made up, until a newer one is posted.
    held: Option<HeldPicture>,
    pub timing: Option<crate::performance::FieldTiming>,
    pub input: Option<FieldInput>,
    mailbox: Arc<Mailbox<Delivery>>,
    woken: Arc<AtomicBool>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    returned: mpsc::Receiver<OwnedFrame>,
    spare: Option<OwnedFrame>,
    codes: mpsc::Receiver<Arc<SealedField>>,
    spare_codes: Option<Arc<SealedField>>,
}

#[cfg(test)]
pub(crate) fn frames() -> (FrameSender, FrameReceiver) {
    frames_with_wake(None)
}

pub(crate) fn frames_with_wake(
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
) -> (FrameSender, FrameReceiver) {
    let mailbox = Arc::new(Mailbox::default());
    let woken = Arc::new(AtomicBool::new(false));
    let (buffers, returned) = mpsc::sync_channel(2);
    let (send_codes, codes) = mpsc::sync_channel(2);
    (
        FrameSender {
            duplicated: 0,
            activity: PictureActivity::default(),
            refresh: crate::RefreshActivity::default(),
            held: None,
            timing: None,
            input: None,
            mailbox: Arc::clone(&mailbox),
            woken: Arc::clone(&woken),
            wake,
            returned,
            spare: None,
            codes,
            spare_codes: None,
        },
        FrameReceiver {
            timing: None,
            input: None,
            shown_input: ShownInput::default(),
            taken: 0,
            mailbox,
            woken,
            buffers,
            codes: send_codes,
            resolver: None,
            interlace: Interlace::Single,
            deinterlacer: Deinterlacer::default(),
            woven: None,
        },
    )
}

impl FrameSender {
    pub(crate) fn activity(&self) -> PictureActivity {
        PictureActivity {
            displaced: self.dropped(),
            refresh: self.refresh,
            ..self.activity
        }
    }

    pub(crate) fn copy(&mut self, frame: FrameRef<'_>) -> OwnedFrame {
        self.activity.copied += 1;
        self.activity.copied_bytes += frame.pixels.len() as u64;
        refill(
            self.spare.take().or_else(|| self.returned.try_recv().ok()),
            frame,
        )
    }

    pub(crate) fn spare_codes(&mut self) -> Option<Arc<SealedField>> {
        self.spare_codes
            .take()
            .into_iter()
            .chain(self.codes.try_iter())
            .find(|p| Arc::strong_count(p) == 1)
    }

    /// Keep the picture of a made-up field back. It is shown only if the next
    /// field repeats it, or by [`Self::show_held`] if none follows.
    pub(crate) fn hold(
        &mut self,
        mut packet: Picture,
        active_lines: Option<u32>,
        input: Option<FieldInput>,
    ) {
        if matches!(packet, Picture::Frame(FramePacket::Duplicate)) {
            return;
        }
        if let (Picture::Frame(FramePacket::Software(frame)), Some(lines)) =
            (&mut packet, active_lines)
        {
            set_lines(frame, lines);
        }
        if let Some(older) = self.held.replace(HeldPicture {
            picture: packet,
            timing: self.timing.take(),
            input,
        }) {
            self.reclaim(older.picture);
        }
    }

    /// Show a picture that was held back when no newer one follows.
    pub(crate) fn show_held(&mut self, posted: Option<std::time::Duration>) {
        if let Some(held) = self.held.take() {
            self.timing = held.timing;
            self.input = held.input.map(|input| FieldInput { posted, ..input });
            self.post(held.picture, None, None);
        }
    }

    fn reclaim(&mut self, picture: Picture) {
        match picture {
            Picture::Frame(FramePacket::Software(frame)) => self.spare = Some(frame),
            Picture::Native(field, _) => self.spare_codes = Some(field),
            Picture::Frame(_) => {}
        }
    }

    pub(crate) fn post(
        &mut self,
        mut packet: Picture,
        active_lines: Option<u32>,
        ticket: Option<u64>,
    ) {
        if let Some(held) = self.held.take() {
            if matches!(packet, Picture::Frame(FramePacket::Duplicate)) {
                packet = held.picture;
                self.timing = held.timing;
                let posted = self.input.and_then(|field| field.posted);
                self.input = held.input.map(|field| FieldInput { posted, ..field });
            } else {
                self.reclaim(held.picture);
            }
        }
        if let (Picture::Frame(FramePacket::Software(frame)), Some(lines)) =
            (&mut packet, active_lines)
        {
            set_lines(frame, lines);
        }
        self.activity.posted += 1;
        let mut serial = self.activity.posted;
        if matches!(packet, Picture::Frame(FramePacket::Duplicate)) {
            self.duplicated += 1;
            // The mailbox coalesces a repeat without a ticket. A ticket must
            // arrive, so it moves onto the picture that still waits.
            if ticket.is_some()
                && let Some(pending) = self.take_pending()
            {
                packet = pending.picture;
                serial = pending.serial;
                self.input = pending.input;
                if !matches!(packet, Picture::Frame(FramePacket::Duplicate)) {
                    self.timing = pending.timing;
                }
            }
        }
        let delivery = Delivery {
            picture: packet,
            serial,
            ticket,
            timing: self.timing.take(),
            input: self.input.take(),
        };
        let displaced = self.mailbox.post(delivery);
        fence(Ordering::SeqCst);
        if !self.woken.swap(true, Ordering::SeqCst)
            && let Some(wake) = &self.wake
        {
            wake();
        }
        if let Some(older) = displaced {
            self.reclaim(older.picture);
        }
    }

    /// Take back the newest picture that the shell has not taken.
    fn take_pending(&mut self) -> Option<Delivery> {
        let Self {
            mailbox,
            spare,
            spare_codes,
            ..
        } = self;
        mailbox.take(|older| match older.picture {
            Picture::Frame(FramePacket::Software(frame)) => *spare = Some(frame),
            Picture::Native(field, _) => *spare_codes = Some(field),
            Picture::Frame(_) => {}
        })
    }

    pub(crate) fn discard_pending(&mut self) {
        self.held = None;
        drop(self.mailbox.take(drop));
    }

    pub(crate) fn dropped(&self) -> u64 {
        self.mailbox.dropped()
    }
}

fn refill(buffer: Option<OwnedFrame>, frame: FrameRef<'_>) -> OwnedFrame {
    if let Some(mut buffer) = buffer {
        buffer.refill(frame);
        buffer
    } else {
        frame.into()
    }
}

fn set_lines(frame: &mut OwnedFrame, lines: u32) {
    let interlaced = frame
        .as_frame()
        .field
        .is_some_and(|field| field.parity != Parity::Progressive);
    frame.set_integer_lines(if interlaced { lines * 2 } else { lines });
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::Ratio;

    fn row(pixels: &[u8; 16]) -> FrameRef<'_> {
        FrameRef {
            pixels,
            pitch: 16,
            height: 1,
            width: 4,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 1,
                denominator: std::num::NonZeroU64::MIN,
            },
            field: None,
        }
    }

    #[test]
    fn queued_3do_fields_weave_a_steady_picture_across_a_missed_present() {
        use top_host_api::{Aperture, FieldInfo, Time, VideoStandard};

        let (mut video, mut receiver) = frames();
        receiver.interlace = Interlace::Weave;
        let mut post = |index: u64| {
            // The 3DO blends with the row above on F0=1 (upper field).
            let upper = index % 2 == 1;
            let info = FieldInfo {
                index,
                start: Time::tdo(index),
                end: Time::tdo(index + 1),
                parity: if upper { Parity::Even } else { Parity::Odd },
                aligned: true,
                start_cut: None,
                complete: true,
                standard: VideoStandard::Ntsc,
                aperture: Aperture::FullRaster,
            };
            let levels = if upper { [0, 40, 60] } else { [0, 80, 40] };
            let pixels = levels.map(|level| [level; 4]);
            let field = video.copy(FrameRef {
                pixels: pixels.as_flattened(),
                pitch: 4,
                width: 1,
                height: 3,
                field: Some(&info),
                ..row(&[0; 16])
            });
            video.post(Picture::Frame(FramePacket::Software(field)), None, None);
        };
        let mut show = |index| {
            let Some(FramePacket::Software(frame)) = receiver.take() else {
                panic!("missing field");
            };
            let view = frame.as_frame();
            assert_eq!(view.field.unwrap().index, index);
            assert_eq!(view.height, 6);
            let levels: Vec<_> = view.pixels.chunks_exact(4).map(|p| p[0]).collect();
            receiver.recycle(frame);
            levels
        };
        post(0);
        assert_eq!(show(0), [0, 0, 80, 80, 40, 40]);
        post(1);
        post(2);
        let woven = show(2);
        assert_eq!(woven, [0, 0, 40, 80, 60, 40]);
        post(3);
        assert_eq!(show(3), woven);
        // A genuine gap still bobs, even with opposite parity.
        post(6);
        assert_eq!(show(6), [0, 0, 80, 80, 40, 40]);
        assert_eq!(receiver.dropped(), 1);
    }

    #[test]
    fn returns_consumer_buffers_and_reuses_allocation_on_a_geometry_change() {
        let (mut video, mut receiver) = frames();
        let original = FrameRef {
            pixels: &[9; 32],
            pitch: 16,
            height: 2,
            width: 4,
            format: PixelFormat::Xrgb8888,
            aspect: Ratio {
                numerator: 2,
                denominator: std::num::NonZeroU64::MIN,
            },
            field: None,
        };
        let buffer = video.copy(original);
        let allocation = buffer.as_frame().pixels.as_ptr();
        video.post(Picture::Frame(FramePacket::Software(buffer)), None, None);
        let Some(FramePacket::Software(shown)) = receiver.take() else {
            panic!("missing packet");
        };
        receiver.recycle(shown);
        let smaller = FrameRef {
            pixels: &[5; 8],
            pitch: 4,
            width: 2,
            format: PixelFormat::Rgb565,
            ..original
        };
        assert_eq!(video.activity().copied_bytes, 32);
        let reused = video.copy(smaller);
        assert_eq!(
            video.activity(),
            PictureActivity {
                posted: 1,
                copied: 2,
                copied_bytes: 40,
                displaced: 0,
                refresh: crate::RefreshActivity::default(),
            }
        );
        assert_eq!(allocation, reused.as_frame().pixels.as_ptr());
        assert_eq!(reused.as_frame(), smaller);
    }

    #[test]
    fn mailbox_timing_follows_the_selected_picture() {
        use std::time::Duration;
        let (mut video, mut receiver) = frames();
        for (ticket, ms) in [(1, 3), (2, 9)] {
            video.timing = Some(crate::performance::FieldTiming {
                emulation: Duration::from_millis(ms),
                idle: Duration::from_millis(10),
            });
            video.post(Picture::Frame(FramePacket::Duplicate), None, Some(ticket));
        }
        assert_eq!(video.activity().posted, 2);
        assert!(matches!(receiver.take_for_present(), Some((_, Some(2)))));
        assert_eq!(video.activity().displaced, 0, "a repeat loses no picture");
        assert_eq!(
            receiver.timing.take().unwrap().emulation,
            Duration::from_millis(9)
        );
        video.post(Picture::Frame(FramePacket::Duplicate), None, Some(3));
        assert!(receiver.take_for_present().is_some());
        assert!(receiver.timing.is_none(), "never reuse prior field timing");
    }

    #[test]
    fn a_repeated_picture_leaves_its_input_change_to_the_next_one() {
        use crate::{
            input::{InputChange, InputStamp},
            performance::latency::InputTrace,
        };
        use std::time::Duration;
        let ms = Duration::from_millis;
        let (mut video, mut receiver) = frames();
        let mut trace = InputTrace::default();
        let stamp = InputStamp {
            publication: 1,
            published: Some(ms(11)),
            sampled: None,
            change: Some(InputChange {
                sequence: 1,
                dequeued: ms(10),
                published: ms(11),
            }),
        };
        video.input = Some(trace.latch(ms(16), stamp));
        video.post(Picture::Frame(FramePacket::Duplicate), None, Some(1));
        assert!(receiver.take_for_present().is_some());
        assert_eq!(receiver.input, None);

        video.input = Some(trace.latch(ms(32), stamp));
        video.post(Picture::Frame(FramePacket::Blank), None, Some(2));
        assert!(receiver.take_for_present().is_some());
        let shown = receiver.input.unwrap();
        assert_eq!(shown.latched, ms(32));
        assert_eq!(shown.change.unwrap().latched, ms(16));

        // A picture posted outside a field has no input.
        video.post(Picture::Frame(FramePacket::Blank), None, None);
        assert!(receiver.take_for_present().is_some());
        assert_eq!(receiver.input, None);
    }

    #[test]
    fn latency_follows_the_held_picture_through_a_duplicate_and_ticket_transfer() {
        use crate::{
            Clock as _, input::InputStamp, performance::latency::InputTrace, tests::VirtualClock,
        };
        use std::time::Duration;
        let ms = Duration::from_millis;
        let (mut video, mut receiver) = frames();
        let mut trace = InputTrace::default();
        let clock = VirtualClock::default();
        let mut latch = |publication| {
            trace.latch(
                ms(publication),
                InputStamp {
                    publication,
                    ..InputStamp::default()
                },
            )
        };
        let held = video.copy(row(&[1; 16]));
        video.timing = Some(crate::performance::FieldTiming {
            emulation: ms(2),
            idle: ms(1),
        });
        video.hold(
            Picture::Frame(FramePacket::Software(held)),
            None,
            Some(latch(1)),
        );
        video.input = Some(FieldInput {
            posted: Some(ms(4)),
            ..latch(2)
        });
        video.post(Picture::Frame(FramePacket::Duplicate), None, None);
        video.input = Some(latch(5));
        video.post(Picture::Frame(FramePacket::Duplicate), None, Some(8));
        clock.wait_until(ms(7));
        let (FramePacket::Software(frame), Some(8)) = receiver.take_timed(Some(&clock)).unwrap()
        else {
            panic!("lost the held picture or its ticket");
        };
        assert_eq!(frame.as_frame().pixels, [1; 16]);
        let input = receiver.input.unwrap();
        assert_eq!(receiver.timing.unwrap().emulation, ms(2));
        assert_eq!(input.publication, 1);
        assert_eq!(input.posted, Some(ms(4)));
        assert_eq!(input.taken, Some(ms(7)));
        let row = input.latency(Some(ms(8)), ms(9));
        assert_eq!(row.latch_to_post_ms, Some(3.));
        assert_eq!(row.post_to_take_ms, Some(3.));
        assert_eq!(row.latch_to_submit_ms, Some(7.));
    }

    #[test]
    fn the_ticket_of_a_repeat_moves_onto_a_pending_picture() {
        // At a switch to vsync an untaken timer picture can still be
        // pending. Coalescing the ticket away would park the core, and
        // dropping the picture would leave an older one on the screen.
        let (mut video, mut receiver) = frames();
        for repeats in 1..4 {
            for level in [1, 2] {
                let picture = video.copy(row(&[level; 16]));
                video.post(Picture::Frame(FramePacket::Software(picture)), None, None);
            }
            for ticket in 1..=repeats {
                video.post(Picture::Frame(FramePacket::Duplicate), None, Some(ticket));
            }
            let Some((FramePacket::Software(shown), Some(ticket))) = receiver.take_for_present()
            else {
                panic!("the picture or the ticket was lost");
            };
            assert_eq!((shown.as_frame().pixels, ticket), (&[2; 16][..], repeats));
            assert!(receiver.take_for_present().is_none());
            receiver.recycle(shown);
        }
    }

    #[test]
    fn a_picture_taken_back_for_a_ticket_never_follows_a_newer_one() {
        let (mut video, mut receiver) = frames();
        let picture = video.copy(row(&[1; 16]));
        video.post(Picture::Frame(FramePacket::Software(picture)), None, None);
        // The core takes the older picture back while the shell takes the newer.
        let mut older = video.take_pending().unwrap();
        let picture = video.copy(row(&[2; 16]));
        video.post(Picture::Frame(FramePacket::Software(picture)), None, None);
        assert!(matches!(
            receiver.take_for_present(),
            Some((FramePacket::Software(shown), None)) if shown.as_frame().pixels == [2; 16]
        ));
        older.ticket = Some(3);
        assert!(video.mailbox.post(older).is_none());
        assert!(matches!(
            receiver.take_for_present(),
            Some((FramePacket::Duplicate, Some(3)))
        ));
    }

    #[test]
    fn frame_waker_coalesces_until_consumer_takes_and_rearms() {
        use std::sync::atomic::AtomicUsize;

        let wakes = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&wakes);
        let (mut video, mut receiver) = frames_with_wake(Some(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        })));
        video.post(Picture::Frame(FramePacket::Duplicate), None, None);
        video.post(Picture::Frame(FramePacket::Duplicate), None, None);
        assert_eq!(wakes.load(Ordering::Relaxed), 1);

        assert!(receiver.take_for_present().is_some());
        video.post(Picture::Frame(FramePacket::Duplicate), None, None);
        assert_eq!(wakes.load(Ordering::Relaxed), 2);
    }
}
