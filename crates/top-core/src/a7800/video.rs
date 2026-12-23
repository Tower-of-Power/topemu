// SPDX-License-Identifier: MPL-2.0
//! Board frame receipts and canonical MARIA and TIA raster capture.

use top_bus::av::{Aperture, FieldInfo, FrameSink, Parity, PixelCode, Span, VideoStandard};
use top_maria::{ColourCode, RasterSpan};
use top_state::Pod;
use top_time::{A7800Timebase, A7800TimingProfile};

use super::{MARIA_SOURCE, slots::BoardState};

/// Publication reason for an exclusive Atari 7800 frame cut.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum FrameEnd {
    /// The next MARIA line zero, dot zero is pending.
    #[default]
    MariaField = 0,
    /// INPTCTRL selected the locked compatibility regime.
    Atari2600HandOff = 1,
    /// The TIA VSYNC pin fell after two real wraps high.
    TiaVsync = 2,
    /// The TIA reached its 675th real wrap without a qualified VSYNC fall.
    TiaWrapLimit = 3,
}

/// Last closed interval, available even when video capture is disabled.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct FrameBoundary {
    #[id(1)]
    pub sequence: u64,
    #[id(2)]
    pub start: u64,
    #[id(3)]
    pub end: u64,
    #[id(4)]
    pub reason: FrameEnd,
    #[id(5)]
    pub tia_selected: bool,
    #[id(6)]
    pub mixed: bool,
    #[id(7)]
    pub aligned: bool,
}

impl FrameBoundary {
    /// Metadata for native raster capture. The hand-off is a partial interval.
    #[must_use]
    pub const fn field_info(self, region: A7800TimingProfile) -> FieldInfo {
        FieldInfo {
            index: self.sequence.saturating_sub(1),
            complete: !matches!(self.reason, FrameEnd::Atari2600HandOff),
            aperture: Aperture::FullRaster,
            standard: match region {
                A7800TimingProfile::Ntsc => VideoStandard::Ntsc,
                A7800TimingProfile::Pal => VideoStandard::Pal,
            },
            start: self.start,
            end: self.end,
            parity: Parity::Progressive,
            aligned: self.aligned,
            start_cut: None,
        }
    }
}

impl BoardState {
    pub(super) fn end_frame(&mut self, end: u64, reason: FrameEnd, aligned: bool, tia: bool) {
        let (sequence, start) = self.boundary.map_or((1, 0), |b| (b.sequence + 1, b.end));
        self.boundary = Some(FrameBoundary {
            sequence,
            start,
            end,
            reason,
            tia_selected: self.tia_selected,
            mixed: self.maria_selected && self.tia_selected,
            aligned,
        });
        self.tia_selected = tia;
        self.maria_selected = !tia;
    }
}

pub(super) fn emit(sink: &mut dyn FrameSink, at: u64, dot: RasterSpan, selected: bool) {
    sink.a7800_raster(
        at - u64::from(dot.beam.dot) * A7800Timebase::MARIA_DOT,
        Span {
            raster: dot.beam.line,
            start: at,
            period: A7800Timebase::MARIA_DOT,
        },
        &[pixel(dot.code)],
        selected,
    );
}

pub(super) fn pixel(code: ColourCode) -> PixelCode {
    let payload = if code.blank {
        PixelCode::SOURCE_BLANK
    } else {
        u32::from(code.dac) | (u32::from(code.border) << 19) | (u32::from(code.colour_kill) << 20)
    };
    PixelCode(MARIA_SOURCE.pixel_tag() | payload)
}
