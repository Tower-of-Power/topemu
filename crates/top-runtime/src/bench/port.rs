// SPDX-License-Identifier: MPL-2.0
//! Where one seat's picture, sound and effects reach the host.
use std::sync::{Arc, Mutex, PoisonError};

use top_gfx::FramePacket;
use top_host_api::{Effect, EffectSink, Level, VideoOut};
use top_workbench::{SeatOutputs, SeatSink};

use super::seat::FieldSeat;
use crate::{
    Event, Status, audio::PcmQueue, driver, events::EventSender, video::FrameSender, video::Picture,
};

#[derive(Default)]
struct Staged(Vec<Effect>);

impl EffectSink for Staged {
    fn stage(&mut self, effect: Effect) {
        self.0.push(effect);
    }
}

#[derive(Clone, Copy, Default)]
struct Mark {
    pictures: usize,
    pcm: (usize, usize),
    effects: usize,
}

/// Everything of a turn waits here until the turn is over, so what a cable
/// schedule takes back never reached anyone.
pub(super) struct SeatPort {
    pub(super) video: FrameSender,
    pub(super) events: EventSender,
    status: Arc<Mutex<Status>>,
    pub(super) shown: Status,
    levels: Vec<Level>,
    pub(super) pcm: PcmQueue,
    pictures: Vec<Picture>,
    effects: Staged,
    mark: Mark,
}

impl SeatPort {
    pub(super) fn new(
        video: FrameSender,
        events: EventSender,
        status: Arc<Mutex<Status>>,
        seat: &mut FieldSeat,
    ) -> Self {
        let shown = Status {
            video_accuracy_label: seat.session.video_accuracy_label(),
            behaviour_epoch: seat.session.diagnostic_epoch(),
            paused: true,
            ..Status::default()
        };
        let mut port = Self {
            video,
            events,
            status,
            shown,
            levels: Vec::new(),
            pcm: PcmQueue::default(),
            pictures: Vec::new(),
            effects: Staged::default(),
            mark: Mark::default(),
        };
        port.publish(seat, false);
        port
    }

    /// Hand a finished turn, or the part before a stop, to the host. The
    /// sound stays for the mixer.
    pub(super) fn flush(&mut self, seat: &mut FieldSeat) {
        self.mark = Mark::default();
        for effect in self.effects.0.drain(..) {
            self.events.send(Event::Effect(effect));
        }
        let picture = seat.native.take().or_else(|| self.pictures.pop());
        self.pictures.clear();
        if let Some(mut picture) = picture {
            if let Picture::Frame(FramePacket::Software(frame)) = &mut picture {
                frame.gun_geometry = seat.session.software_gun_geometry();
            }
            self.video.post(picture, seat.session.active_lines(), None);
        }
        self.shown.digests = seat.session.frame_digests();
        if let Some(levels) = seat.session.core().levels()
            && self.levels != levels
        {
            self.levels = levels.to_vec();
            self.events.send(Event::Levels(self.levels.clone()));
        }
        for diagnostic in seat.session.core().take_guest_diagnostics() {
            self.events.send(Event::GuestDiagnostic(diagnostic));
        }
    }

    /// Show the finished picture again if the host changed how it is drawn.
    pub(super) fn redraw(&mut self, seat: &mut FieldSeat) {
        if let Some(frame) = seat.session.video_view_picture() {
            let frame = self.video.copy(frame);
            self.video.post(
                Picture::Frame(FramePacket::Software(frame)),
                seat.session.active_lines(),
                None,
            );
        }
    }

    /// The machine went back to a field it has shown before.
    pub(super) fn rewound(&mut self, seat: &mut FieldSeat) {
        self.loaded(seat);
        match driver::restored_picture(&mut *seat.session, &mut self.video) {
            Some(picture) => self.video.post(picture, seat.session.active_lines(), None),
            None => self.video.discard_pending(),
        }
    }

    /// The machine jumped to another state.
    pub(super) fn loaded(&mut self, seat: &mut FieldSeat) {
        self.shown.digests = None;
        self.pcm.clear();
        if let Some(levels) = seat.session.core().levels() {
            self.levels = levels.to_vec();
            self.events.send(Event::Levels(self.levels.clone()));
        }
        if seat.session.mld_status().is_some() {
            self.video.discard_pending();
            self.video
                .post(Picture::Frame(FramePacket::Blank), None, None);
        }
    }

    /// Show the machine at its present cut in the status of its handle.
    pub(super) fn publish(&mut self, seat: &mut FieldSeat, observation: bool) {
        let session = &mut *seat.session;
        let av = session.core().av_info();
        self.shown.av_info = Some(av);
        self.shown.content_rate = Some(av.fps);
        self.shown.cut = session.cut();
        self.shown.video_rotation = session.video_rotation();
        self.shown.dropped_frames = self.video.dropped();
        self.shown.duplicated_frames = self.video.duplicated;
        self.shown.pictures = self.video.activity();
        driver::observe_session(session, &mut self.shown);
        self.shown = driver::live_status(session, &self.shown);
        if observation {
            self.shown.digests = None;
            self.shown.slot_ready = false;
        }
        let failures = seat.save_failures();
        self.shown.save_failures = failures;
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = self.shown;
    }
}

impl SeatSink for SeatPort {
    fn outputs(&mut self) -> SeatOutputs<'_> {
        SeatOutputs {
            audio: &mut self.pcm,
            effects: &mut self.effects,
        }
    }

    fn video(&mut self, picture: VideoOut<'_>) {
        let packet = match picture {
            VideoOut::Software(frame) => FramePacket::Software(self.video.copy(frame)),
            VideoOut::Duplicate => FramePacket::Duplicate,
            // The seat hands over neither.
            VideoOut::None | VideoOut::Hardware(_) => return,
        };
        self.pictures.push(Picture::Frame(packet));
    }

    fn mark(&mut self) {
        self.mark = Mark {
            pictures: self.pictures.len(),
            pcm: self.pcm.mark(),
            effects: self.effects.0.len(),
        };
    }

    fn take_back(&mut self) {
        self.pictures.truncate(self.mark.pictures);
        self.pcm.truncate(self.mark.pcm);
        self.effects.0.truncate(self.mark.effects);
    }
}
