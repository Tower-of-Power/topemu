// SPDX-License-Identifier: MPL-2.0
//! Output borrowed at frame and batch boundaries (ADR-0005 §§3.3–5.2).

use alloc::{string::String, vec::Vec};
use core::{num::NonZeroU64, ops::Range};

use crate::Time;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ratio {
    pub numerator: u64,
    pub denominator: NonZeroU64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AvInfo {
    pub width: u32,
    pub height: u32,
    pub max_width: u32,
    pub max_height: u32,
    pub aspect: Ratio,
    pub fps: Ratio,
    /// Exact PCM sample frames per second, in lowest terms.
    pub sample_rate: Ratio,
}

/// `'sink` is the host's borrow of its own sinks. `'frame` is the borrow
/// of session storage that a software frame holds.
///
/// A linked Game Gear session delivers one software frame with A on the
/// left and B on the right. A host showing a single seat crops that frame.
/// The single stereo sink receives the session's selected seat at unity gain.
pub struct FrameOutputs<'sink, 'frame> {
    pub video: VideoOut<'frame>,
    pub audio: &'sink mut dyn AudioSink,
    pub effects: &'sink mut dyn EffectSink,
}

#[derive(Debug, Eq, PartialEq)]
pub enum VideoOut<'a> {
    None,
    /// Show the last picture again (ADR-0063 §12.4).
    ///
    /// A session returns this only when the picture is the same by
    /// construction: the machine made no picture since the last one that the
    /// session handed out as [`Self::Software`]. It never compares pixels. A
    /// picture that a prediction handed out counts, because that is the one
    /// the host holds.
    ///
    /// After power-on, a reset, a state load, a rewind, or a change of an
    /// option or a debugger layer that changes the picture, the next picture
    /// is [`Self::Software`]. The rollback of run-ahead does not count as a
    /// load if the session keeps its note of what it handed out. But a picture
    /// made in the discarded part is one the host may hold and the machine no
    /// longer has, so the next one is then [`Self::Software`] too.
    ///
    /// A machine that scans a raster makes a new picture in each field and
    /// does not return this for a field that is shown. It may for a field that
    /// an option leaves out, or that has no known picture.
    ///
    /// The note of what was handed out is not machine state and is not saved.
    /// [`crate::posted::PostedFrames`] keeps it for a machine without a raster.
    Duplicate,
    Software(FrameRef<'a>),
    Hardware(HwFrame),
}

/// Identifies a lease owned by the hosting adapter. Acquisition and release
/// are backend obligations under ADR-0006 §2.4.
#[derive(Debug, Eq, PartialEq)]
pub struct HwFrame {
    pub lease_id: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameRef<'a> {
    pub pixels: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub format: PixelFormat,
    pub aspect: Ratio,
    pub field: Option<&'a FieldInfo>,
}

/// Pixel-independent metadata for a borrowed or owned frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameLayout {
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub format: PixelFormat,
    pub aspect: Ratio,
    pub field: Option<FieldInfo>,
}

impl From<FrameRef<'_>> for FrameLayout {
    fn from(frame: FrameRef<'_>) -> Self {
        Self {
            width: frame.width,
            height: frame.height,
            pitch: frame.pitch,
            format: frame.format,
            aspect: frame.aspect,
            field: frame.field.copied(),
        }
    }
}

impl FrameLayout {
    #[must_use]
    pub const fn view<'a>(&'a self, pixels: &'a [u8]) -> FrameRef<'a> {
        FrameRef {
            pixels,
            width: self.width,
            height: self.height,
            pitch: self.pitch,
            format: self.format,
            aspect: self.aspect,
            field: self.field.as_ref(),
        }
    }
}

/// Packed pixel words in native byte order. The values are libretro's
/// `retro_pixel_format`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PixelFormat {
    /// `0RGB1555`. The top bit is zero.
    Rgb1555 = 0,
    /// The top byte is ignored.
    Xrgb8888 = 1,
    Rgb565 = 2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldInfo {
    pub index: u64,
    pub start: Time,
    pub end: Time,
    pub parity: Parity,
    pub aligned: bool,
    /// Opening scanline fragment, independent of the alignment at the end.
    pub start_cut: Option<FieldCut>,
    pub complete: bool,
    pub standard: VideoStandard,
    pub aperture: Aperture,
}

pub use top_bus::av::{
    Aperture, FieldCut, FieldRate, Parity, PixelCode, SourceSpan as Span, VideoStandard,
};

pub trait AudioSink {
    fn push(&mut self, batch: PcmBatch<'_>);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcmBatch<'a> {
    /// Index of `frames[0]`. A session with `determinism_claim` counts
    /// machine samples from power-on, so the index follows a state load
    /// (ADR-0005 §6). A hosted session has no machine index: it counts the
    /// samples it delivered, and that count does not follow a load
    /// (frontend plan §8.1, Q18).
    pub first: u64,
    /// Exact PCM sample frames per second for this batch, in lowest terms,
    /// so a change of rate is a change of value.
    pub rate: Ratio,
    pub frames: &'a [[i16; 2]],
}

pub trait EffectSink {
    fn stage(&mut self, effect: Effect);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Effect {
    pub time: Time,
    pub source: SourceId,
    pub ordinal: u16,
    pub kind: EffectKind,
}

/// Session-resolved source identity. The value carries no core-private IDs.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub struct SourceId(pub u32);
impl SourceId {
    /// Host disc I/O failure; distinct from emulated devices and hardware unknowns.
    pub const MEDIA: Self = Self(0xffff_fffe);
}

/// Fixed pixel width of a Game Boy Printer (`MGB-007`) output page.
pub const GB_PRINTER_WIDTH: u16 = 160;
/// Maximum pixel height of one Game Boy Printer (`MGB-007`) `PRINT` job.
pub const GB_PRINTER_MAX_HEIGHT: u16 = 200;

/// Edge effects a core produces during a run, and nothing else. Levels
/// are read with `CoreSession::levels`, and durable bytes are memory. An
/// edge the session produces itself (an achievement, a movie append, an
/// MCP notification) goes straight to its journal and has no variant
/// here. A new variant arrives with its first producer. Its payload is
/// plain host data: no chip type, no handle, no sequence number, because
/// `(time, source, ordinal)` already identifies it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EffectKind {
    Message(Message),
    /// One confirmed Game Boy Printer (`MGB-007`) `PRINT` job (ADR-0025 §7.1, §8).
    GbPrintedPage(GbPrintedPage),
    /// A program on a Mega CD without a 32X looked for the 32X. Sent once in
    /// a session. The machine is not changed by it.
    X32Sought,
}

/// Canonical integer output of one Game Boy Printer (`MGB-007`) `PRINT` job
/// (ADR-0025 §7.1, §8; `top_core::gb::pair` §10).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GbPrintedPage {
    /// Seat index (`0` in standalone, `0` or `1` in a linked pair).
    pub seat: u8,
    /// Fixed `160` pixels (`GB_PRINTER_WIDTH`).
    pub width: u16,
    /// `0..=200` pixels (multiple of 8; `0` for feed-only / margin advance).
    pub height: u16,
    /// Canonical 2-bit shade indices (`0..=3`), `width * height` bytes in
    /// row-major order after applying `palette`.
    pub pixels: Vec<u8>,
    pub sheets: u8,
    pub top_margin: u8,
    pub bottom_margin: u8,
    pub palette: u8,
    pub exposure: u8,
}

/// Owned payload of libretro's `retro_message_ext` (frontend plan Q14).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Message {
    pub text: String,
    pub duration_ms: u32,
    pub priority: u32,
    pub level: MessageLevel,
    pub target: MessageTarget,
    pub kind: MessageType,
    /// -1 for indeterminate progress, otherwise a percentage from 0 to 100.
    pub progress: i8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MessageLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MessageTarget {
    All,
    Osd,
    Log,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MessageType {
    Notification,
    NotificationAlt,
    Status,
    Progress,
}

/// Canonical codes and timing, independent of the resolved host surface.
pub struct Field<'a> {
    pub info: FieldInfo,
    pub lines: &'a [Line],
    pub spans: &'a [Span],
    pub codes: &'a [PixelCode],
    pub select: &'a [SelectRun],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Line {
    pub source: SourceId,
    pub raster: u16,
    pub origin: Time,
    pub spans: Range<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SelectRun {
    pub raster: u16,
    pub start: u32,
    pub len: u32,
    pub pass: SourceId,
}

/// Borrow the last published field. A multi-source field groups spans by
/// source line and identifies the mux winner through its select runs.
pub trait LayerTap {
    fn field(&self) -> Option<Field<'_>>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum S32xView {
    #[default]
    Composite,
    MegaDrive,
    Mars,
    SideBySide,
    SideBySideComposite,
}
impl S32xView {
    pub const ALL: [Self; 4] = [
        Self::Composite,
        Self::MegaDrive,
        Self::Mars,
        Self::SideBySide,
    ];
    #[must_use]
    pub const fn panes(self) -> usize {
        match self {
            Self::SideBySide => 2,
            Self::SideBySideComposite => 3,
            _ => 1,
        }
    }
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Composite => "composite",
            Self::MegaDrive => "md",
            Self::Mars => "32x",
            Self::SideBySide => "side_by_side",
            Self::SideBySideComposite => "side_by_side_composite",
        }
    }
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Composite => "Composite",
            Self::MegaDrive => "Mega Drive only",
            Self::Mars => "32X only",
            Self::SideBySide | Self::SideBySideComposite => "Side by side",
        }
    }
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Composite => Self::MegaDrive,
            Self::MegaDrive => Self::Mars,
            Self::Mars => Self::SideBySide,
            Self::SideBySide | Self::SideBySideComposite => Self::Composite,
        }
    }

    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .chain([Self::SideBySideComposite])
            .find(|v| v.key() == key)
    }
}
