// SPDX-License-Identifier: MPL-2.0
//! The Atari Jaguar debugger viewers, and the one place they are registered.
//!
//! The tool selector, capture and paint paths in the parent module treat every
//! Jaguar viewer alike. To add one: a [`Page`] variant with its label and probe
//! test, a [`Data`] variant when it reads something new, its `capture` and
//! `show` arms, and a file beside this one.

mod audio;
mod blits;
mod bus;
mod cd;
mod cd_bios;
mod clut;
mod line_buffer;
mod objects;
mod ports;
mod saves;
mod timing;

use egui::{Color32, ColorImage, Ui};
use top_host_api::{
    JagAudioView, JagBusView, JagCdBiosView, JagCdView, JagDeviceCapture, JagPortsView,
    JagSaveDevice, JagSaveView, JagVideoRequest, JagVideoView, Probe, SourceId,
    WorkspaceCommand as Action,
};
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
    Audio,
    Cd,
    /// Calls into the CD BIOS jump table.
    CdBios,
    Saves,
    Ports,
    /// Main-bus ownership, waiting masters and DRAM page changes.
    Bus,
}

impl Page {
    const ALL: [Self; 11] = [
        Self::Objects,
        Self::LineBuffers,
        Self::Clut,
        Self::Timing,
        Self::Blits,
        Self::Bus,
        Self::Audio,
        Self::Cd,
        Self::CdBios,
        Self::Saves,
        Self::Ports,
    ];

    pub(super) const fn device_capture(self) -> Option<JagDeviceCapture> {
        match self {
            Self::Audio => Some(JagDeviceCapture::Audio),
            Self::Cd => Some(JagDeviceCapture::Cd),
            Self::CdBios => Some(JagDeviceCapture::CdBios),
            _ => None,
        }
    }

    pub(super) fn label(self) -> String {
        match self {
            Self::Objects => t!("debug-jag-video-objects"),
            Self::LineBuffers => t!("debug-jag-video-line-buffers"),
            Self::Clut => t!("debug-jag-video-clut"),
            Self::Timing => t!("debug-jag-video-timing"),
            Self::Blits => t!("debug-jag-blit-log"),
            Self::Audio => t!("debug-jag-audio"),
            Self::Cd => t!("debug-jag-cd"),
            Self::CdBios => t!("debug-jag-bios"),
            Self::Saves => t!("debug-jag-saves"),
            Self::Ports => t!("debug-jag-ports"),
            Self::Bus => t!("debug-jag-bus-timeline"),
        }
    }

    fn offered(self, probe: &dyn Probe) -> bool {
        match self {
            Self::Objects | Self::LineBuffers | Self::Clut | Self::Timing | Self::Blits => {
                probe.jag_video_tracking().is_some()
            }
            Self::Audio | Self::Saves | Self::Ports => probe.jag_devices().is_some(),
            Self::Cd | Self::CdBios => probe.jag_devices() == Some(true),
            Self::Bus => probe.jag_bus_timeline_supported(),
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
    save: JagSaveDevice,
    bus_address: Option<u32>,
}

/// One viewer's snapshot, taken on the core thread.
pub(in crate::debugger) enum Data {
    Video(Option<Box<JagVideoView>>),
    Audio(Option<Box<JagAudioView>>),
    Cd(Option<Box<JagCdView>>),
    CdBios(Option<Box<JagCdBiosView>>),
    Save(JagSaveDevice, Option<JagSaveView>),
    Ports(Option<Box<JagPortsView>>),
    Bus(Option<JagBusView>),
}

pub(super) fn capture(probe: &dyn Probe, page: Page, request: Request) -> Data {
    match page {
        Page::Objects | Page::LineBuffers | Page::Clut | Page::Timing | Page::Blits => {
            Data::Video(probe.jag_video_view(request.video).ok().map(Box::new))
        }
        Page::Audio => Data::Audio(probe.jag_audio_view().map(Box::new)),
        Page::Cd => Data::Cd(probe.jag_cd_view().map(Box::new)),
        Page::CdBios => Data::CdBios(
            probe
                .jag_ext()
                .and_then(top_host_api::JagProbeExt::jag_cd_bios_view)
                .map(Box::new),
        ),
        Page::Saves => Data::Save(request.save, probe.jag_save_view(request.save)),
        Page::Ports => Data::Ports(probe.jag_ports_view().map(Box::new)),
        Page::Bus => Data::Bus(probe.jag_bus_timeline(request.bus_address).ok()),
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
    saves: saves::Viewer,
    bus: bus::Viewer,
    cd_bios: cd_bios::Viewer,
    jump: Option<(SourceId, u32)>,
}

impl Viewers {
    pub(super) fn request(&self) -> Request {
        Request {
            bus_address: self.bus.address(),
            video: JagVideoRequest {
                object: self.objects.selected(),
            },
            save: self.saves.device,
        }
    }

    /// Paint the bus timeline and return an instruction link when clicked.
    pub fn show_bus(&mut self, ui: &mut Ui, view: &JagBusView) -> Option<(SourceId, u32)> {
        ui.heading(Page::Bus.label());
        self.bus.show(ui, view)
    }

    pub(super) fn take_jump(&mut self) -> Option<(SourceId, u32)> {
        self.jump.take()
    }

    /// Paint one video page.
    pub fn show_video(&mut self, ui: &mut Ui, page: Page, view: &JagVideoView) -> Option<Save> {
        if !matches!(
            page,
            Page::Objects | Page::LineBuffers | Page::Clut | Page::Timing | Page::Blits
        ) {
            return None;
        }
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
            _ => None,
        }
    }

    /// Paint the Jerry I²S and CD audio viewer.
    pub fn show_audio(ui: &mut Ui, view: &JagAudioView) {
        ui.heading(Page::Audio.label());
        audio::show(ui, view);
    }

    /// Paint the CD transport viewer.
    pub fn show_cd(ui: &mut Ui, view: &JagCdView) {
        ui.heading(Page::Cd.label());
        cd::show(ui, view);
    }

    /// Paint the CD BIOS call history.
    pub fn show_cd_bios(&mut self, ui: &mut Ui, view: &JagCdBiosView) {
        ui.heading(Page::CdBios.label());
        self.cd_bios.show(ui, view);
    }

    /// Paint the selected private save image.
    pub fn show_save(&mut self, ui: &mut Ui, device: JagSaveDevice, view: Option<&JagSaveView>) {
        ui.heading(Page::Saves.label());
        self.saves.show(ui, device, view);
    }

    /// Paint the controller state at the captured cut.
    pub fn show_ports(ui: &mut Ui, view: &JagPortsView) {
        ui.heading(Page::Ports.label());
        ports::show(ui, view);
    }

    pub(super) fn show(&mut self, ui: &mut Ui, page: Page, data: &Data) -> Option<Command> {
        match data {
            Data::Bus(view) => {
                if let Some(view) = view {
                    self.jump = self.show_bus(ui, view);
                } else {
                    ui.label(t!("debug-jag-bus-unavailable"));
                }
            }
            Data::Audio(Some(view)) => Self::show_audio(ui, view),
            Data::Cd(Some(view)) => Self::show_cd(ui, view),
            Data::CdBios(Some(view)) => self.show_cd_bios(ui, view),
            Data::Save(device, view) => self.show_save(ui, *device, view.as_ref()),
            Data::Ports(Some(view)) => Self::show_ports(ui, view),
            Data::Audio(None) | Data::Cd(None) | Data::CdBios(None) | Data::Ports(None) => {
                ui.label(t!("debug-jag-device-unavailable"));
            }
            Data::Video(None) => {
                ui.label(t!("debug-jag-video-unavailable"));
            }
            Data::Video(Some(view)) => {
                // Registers, CLUT and line buffers are peeks and need no record.
                let toggle = matches!(page, Page::Objects | Page::Timing | Page::Blits)
                    .then(|| tracking(ui, view.recording, Action::JagVideo, Action::ClearJagVideo))
                    .flatten();
                let save = self.show_video(ui, page, view);
                return toggle.map(Command::Workspace).or_else(|| {
                    save.map(|save| Command::SavePng {
                        name: save.name,
                        bytes: save.png,
                    })
                });
            }
        }
        None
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

fn omitted(ui: &mut Ui, count: u64) {
    if count != 0 {
        ui.weak(t!("debug-jag-history-cut", count = count.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::{
        AddressSpace, DebugError, LastWriter, Register, Rule, RuleId, StepUnit, Time,
    };

    struct DeviceProbe(Option<bool>);

    impl Probe for DeviceProbe {
        fn jag_devices(&self) -> Option<bool> {
            self.0
        }
        fn set_rule(&mut self, _: Rule) -> Result<RuleId, DebugError> {
            Err(DebugError::Unsupported)
        }
        fn clear_rule(&mut self, _: RuleId) -> Result<(), DebugError> {
            Err(DebugError::Unsupported)
        }
        fn step(&mut self, _: StepUnit) -> Result<RuleId, DebugError> {
            Err(DebugError::Unsupported)
        }
        fn pause(&mut self) -> Result<Time, DebugError> {
            Err(DebugError::Unsupported)
        }
        fn peek(&self, _: AddressSpace, _: u64, _: &mut [u8]) -> Result<(), DebugError> {
            Err(DebugError::Unsupported)
        }
        fn registers(&self, _: SourceId) -> Result<Vec<Register>, DebugError> {
            Err(DebugError::Unsupported)
        }
        fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
            Err(DebugError::Unsupported)
        }
        fn write(
            &mut self,
            _: AddressSpace,
            _: u64,
            _: u8,
            _: u64,
            _: Time,
        ) -> Result<(), DebugError> {
            Err(DebugError::Unsupported)
        }
    }

    #[test]
    fn device_pages_follow_probe_and_cd_hardware() {
        assert_eq!(pages(&DeviceProbe(None)).count(), 0);
        assert_eq!(
            pages(&DeviceProbe(Some(false))).collect::<Vec<_>>(),
            [Page::Audio, Page::Saves, Page::Ports]
        );
        assert_eq!(
            pages(&DeviceProbe(Some(true))).collect::<Vec<_>>(),
            [
                Page::Audio,
                Page::Cd,
                Page::CdBios,
                Page::Saves,
                Page::Ports
            ]
        );
        assert_eq!(Page::Audio.device_capture(), Some(JagDeviceCapture::Audio));
        assert_eq!(Page::Cd.device_capture(), Some(JagDeviceCapture::Cd));
        assert_eq!(
            Page::CdBios.device_capture(),
            Some(JagDeviceCapture::CdBios)
        );
        assert_eq!(Page::Saves.device_capture(), None);
        assert_eq!(Page::Ports.device_capture(), None);
    }

    #[test]
    fn unavailable_bus_timeline_is_not_offered() {
        let probe = crate::debugger::View::default();
        assert!(!Page::Bus.offered(&probe));
    }
}
