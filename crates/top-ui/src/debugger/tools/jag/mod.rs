// SPDX-License-Identifier: MPL-2.0
//! The Atari Jaguar debugger viewers, and the one place they are registered.
//!
//! The tool selector, capture and paint paths in the parent module treat every
//! Jaguar viewer alike. To add one: a [`Page`] variant with its label and probe
//! test, a [`Data`] variant when it reads something new, its `capture` and
//! `show` arms, and a file beside this one.

mod blits;
mod clut;
mod line_buffer;
mod objects;
mod timing;

use egui::{Color32, ColorImage, Ui};
use top_host_api::{JagVideoRequest, JagVideoView, Probe, WorkspaceCommand as Action};
use top_i18n::t;

use super::{super::Command, tracking};

/// A Jaguar viewer in the tool selector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    /// Per-line object lists, their picture and pixel lookup.
    Objects,
    LineBuffers,
    Clut,
    /// HC/VC, video registers and Tom interrupts.
    Timing,
    /// Every blitter command of a field.
    Blits,
}

impl Page {
    const ALL: [Self; 5] = [
        Self::Objects,
        Self::LineBuffers,
        Self::Clut,
        Self::Timing,
        Self::Blits,
    ];

    pub(super) fn label(self) -> String {
        match self {
            Self::Objects => t!("debug-jag-video-objects"),
            Self::LineBuffers => t!("debug-jag-video-line-buffers"),
            Self::Clut => t!("debug-jag-video-clut"),
            Self::Timing => t!("debug-jag-video-timing"),
            Self::Blits => t!("debug-jag-blit-log"),
        }
    }

    fn offered(self, probe: &dyn Probe) -> bool {
        match self {
            Self::Objects | Self::LineBuffers | Self::Clut | Self::Timing | Self::Blits => {
                probe.jag_video_tracking().is_some()
            }
        }
    }
}

/// The viewers this session offers, in selector order.
pub(super) fn pages(probe: &dyn Probe) -> impl Iterator<Item = Page> {
    Page::ALL.into_iter().filter(|page| page.offered(probe))
}

/// What the next capture should read.
#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) struct Request {
    video: JagVideoRequest,
}

/// One viewer's snapshot, taken on the core thread.
pub(in crate::debugger) enum Data {
    Video(Option<Box<JagVideoView>>),
}

pub(super) fn capture(probe: &dyn Probe, page: Page, request: Request) -> Data {
    match page {
        Page::Objects | Page::LineBuffers | Page::Clut | Page::Timing | Page::Blits => {
            Data::Video(probe.jag_video_view(request.video).ok().map(Box::new))
        }
    }
}

/// A PNG the host should offer to save.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Save {
    pub name: String,
    pub png: Vec<u8>,
}

/// The viewers' own selections. Snapshots stay with the caller.
#[derive(Default)]
pub struct Viewers {
    objects: objects::Viewer,
    line_buffers: line_buffer::Viewer,
    clut: clut::Viewer,
    blits: blits::Viewer,
}

impl Viewers {
    pub(super) fn request(&self) -> Request {
        Request {
            video: JagVideoRequest {
                object: self.objects.selected(),
            },
        }
    }

    /// Paint one video page.
    pub fn show_video(&mut self, ui: &mut Ui, page: Page, view: &JagVideoView) -> Option<Save> {
        ui.heading(page.label());
        match page {
            Page::Objects => self.objects.show(ui, view),
            Page::LineBuffers => {
                self.line_buffers.show(ui, view);
                None
            }
            Page::Clut => {
                self.clut.show(ui, view);
                None
            }
            Page::Timing => {
                timing::show(ui, view);
                None
            }
            Page::Blits => self.blits.show(ui, view),
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, page: Page, data: &Data) -> Option<Command> {
        match data {
            Data::Video(None) => {
                ui.label(t!("debug-jag-video-unavailable"));
                None
            }
            Data::Video(Some(view)) => {
                // Registers, CLUT and line buffers are peeks and need no record.
                let toggle = matches!(page, Page::Objects | Page::Timing | Page::Blits)
                    .then(|| tracking(ui, view.recording, Action::JagVideo, Action::ClearJagVideo))
                    .flatten();
                let save = self.show_video(ui, page, view);
                toggle.map(Command::Workspace).or_else(|| {
                    save.map(|save| Command::SavePng {
                        name: save.name,
                        bytes: save.png,
                    })
                })
            }
        }
    }
}

fn color([red, green, blue]: [u8; 3]) -> Color32 {
    Color32::from_rgb(red, green, blue)
}

/// Marks a pixel nothing stored.
fn checker(x: usize, y: usize) -> Color32 {
    if (x / 4 + y / 4).is_multiple_of(2) {
        Color32::from_gray(42)
    } else {
        Color32::from_gray(72)
    }
}

fn save(name: &str, image: &ColorImage) -> Save {
    Save {
        name: name.to_owned(),
        png: crate::vdp::png(image).unwrap_or_default(),
    }
}
