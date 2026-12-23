// SPDX-License-Identifier: MPL-2.0
//! The line mixer: VDC selection, plane priority, cellophane and the video span.
//! Everything here reads the chip and changes nothing.

use top_bus::av::{FrameSink, PixelCode, Span};

use super::{
    BLE_FIXED_COLOR, BLE_FRONT, CR_BG_COMBINE, CR_PLANE_ENABLES, CR_SPRITE_COMBINE, Huc6261,
    Huc6261Regs, KING_OFFSET, KingBg, MAX_LINE_SAMPLES, RAINBOW_OFFSET, VdcPixel, Yuv, inputs,
};

/// A mixer plane, in the order that resolves equal priorities, back to front.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Plane {
    KingBg0,
    KingBg1,
    KingBg2,
    KingBg3,
    VdcBg,
    VdcSprite,
    Rainbow,
}

impl Plane {
    pub const ALL: [Self; 7] = [
        Self::KingBg0,
        Self::KingBg1,
        Self::KingBg2,
        Self::KingBg3,
        Self::VdcBg,
        Self::VdcSprite,
        Self::Rainbow,
    ];

    pub(super) const fn from_bg(bg: KingBg) -> Self {
        match bg {
            KingBg::Bg0 => Self::KingBg0,
            KingBg::Bg1 => Self::KingBg1,
            KingBg::Bg2 => Self::KingBg2,
            KingBg::Bg3 => Self::KingBg3,
        }
    }

    const fn enable_bit(self) -> u16 {
        match self {
            Self::VdcBg => 1 << 8,
            Self::VdcSprite => 1 << 9,
            Self::KingBg0 => 1 << 10,
            Self::KingBg1 => 1 << 11,
            Self::KingBg2 => 1 << 12,
            Self::KingBg3 => 1 << 13,
            Self::Rainbow => 1 << 14,
        }
    }

    pub(super) const fn enabled(self, regs: &Huc6261Regs) -> bool {
        regs.cr & self.enable_bit() != 0
    }

    /// Priority 0..7, larger in front.
    pub(super) const fn priority(self, regs: &Huc6261Regs) -> u8 {
        let (register, shift) = match self {
            Self::VdcBg => (0, 0),
            Self::VdcSprite => (0, 4),
            Self::Rainbow => (0, 8),
            Self::KingBg0 => (1, 0),
            Self::KingBg1 => (1, 4),
            Self::KingBg2 => (1, 8),
            Self::KingBg3 => (1, 12),
        };
        (regs.pri[register] >> shift).to_le_bytes()[0] & 7
    }

    /// The `BLE` field: 0 opaque, 1..3 the coefficient pair.
    pub(super) const fn blend_pair(self, regs: &Huc6261Regs) -> u8 {
        let shift = match self {
            Self::VdcBg => 0,
            Self::VdcSprite => 2,
            Self::KingBg0 => 4,
            Self::KingBg1 => 6,
            Self::KingBg2 => 8,
            Self::KingBg3 => 10,
            Self::Rainbow => 12,
        };
        (regs.ble >> shift).to_le_bytes()[0] & 3
    }

    /// The plane's byte of `CPO1`..`CPO4`.
    pub(super) const fn palette_offset(self, regs: &Huc6261Regs) -> u8 {
        let (register, byte) = match self {
            Self::VdcBg => (0, 0),
            Self::VdcSprite => (0, 1),
            Self::KingBg0 => (1, 0),
            Self::KingBg1 => (1, 1),
            Self::KingBg2 => (2, 0),
            Self::KingBg3 => (2, 1),
            Self::Rainbow => (3, 0),
        };
        regs.cpo[register].to_le_bytes()[byte]
    }
}

/// Shape of a mixed line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LineFormat {
    /// 256 or 1024.
    pub samples: u16,
    /// Master clocks each sample lasts: 4 or 1.
    pub clocks_per_sample: u8,
}

/// Which cellophane the line uses. `Off` is 7 MHz, where nothing blends.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Cellophane {
    Off,
    Normal,
    Back,
    Front,
}

#[derive(Clone, Copy, Default)]
struct Candidate {
    /// Priority, then the tie order.
    order: u8,
    color: Yuv,
    /// Coefficient pair, 0 for an opaque pixel.
    pair: u8,
}

/// The values of one line that every sample shares.
struct Line {
    regs: Huc6261Regs,
    /// Order and coefficient pair of each enabled plane.
    planes: [Option<(u8, u8)>; 7],
    cellophane: Cellophane,
    backdrop: Yuv,
    fixed: Yuv,
}

impl Line {
    fn candidate(&self, plane: Plane, color: Yuv) -> Option<Candidate> {
        let (order, pair) = self.planes[plane as usize]?;
        Some(Candidate { order, color, pair })
    }

    fn blend(&self, pair: u8, upper: Yuv, lower: Yuv) -> Yuv {
        let k = usize::from(pair - 1) * 2;
        let c = &self.regs.coefficient;
        Yuv::blend(upper, lower, c[k], c[k + 1])
    }

    /// Apply the candidates, back to front.
    fn compose(&self, candidates: &mut [Candidate]) -> Yuv {
        // At most three, so insertion beats a general sort.
        for end in 1..candidates.len() {
            for i in (0..end).rev() {
                if candidates[i].order < candidates[i + 1].order {
                    break;
                }
                candidates.swap(i, i + 1);
            }
        }
        let (mut result, mut below) = match self.cellophane {
            Cellophane::Off | Cellophane::Normal => (self.backdrop, false),
            Cellophane::Back => (self.fixed, true),
            Cellophane::Front => (Yuv::BLACK, false),
        };
        for c in candidates {
            result = if self.cellophane != Cellophane::Off && c.pair != 0 && below {
                self.blend(c.pair, c.color, result)
            } else {
                c.color
            };
            below = true;
        }
        if self.cellophane == Cellophane::Front {
            result = self.blend(1, self.fixed, result);
        }
        result
    }
}

/// The VDCs' combined pixel: B over A, or a 256-colour pair. `None` when
/// transparent.
pub(super) fn vdc_select(cr: u16, a: VdcPixel, b: VdcPixel) -> Option<VdcPixel> {
    let combine = if b.sprite() {
        CR_SPRITE_COMBINE
    } else {
        CR_BG_COMBINE
    };
    let selected = if cr & combine != 0 && b.colour() & 0x80 != 0 && b.pen() != 0 {
        VdcPixel::new(b.sprite(), (a.pen() << 4) | b.pen())
    } else if b.pen() != 0 {
        b
    } else {
        a
    };
    (selected.pen() != 0).then_some(selected)
}

impl Huc6261 {
    /// Shape of the current line's picture.
    #[must_use]
    pub fn line_format(&self) -> LineFormat {
        if self.seven_mhz() {
            LineFormat {
                samples: 1024,
                clocks_per_sample: 1,
            }
        } else {
            LineFormat {
                samples: 256,
                clocks_per_sample: 4,
            }
        }
    }

    fn mix_setup(&self) -> Line {
        let regs = self.s.latched;
        let cellophane = if self.seven_mhz() {
            Cellophane::Off
        } else if regs.ble & BLE_FIXED_COLOR == 0 {
            Cellophane::Normal
        } else if regs.ble & BLE_FRONT == 0 {
            Cellophane::Back
        } else {
            Cellophane::Front
        };
        let backdrop = if regs.cr & CR_PLANE_ENABLES == 0 {
            Yuv::BLACK
        } else {
            Yuv::from_palette(self.peek_palette(0))
        };
        Line {
            fixed: Yuv::from_palette(regs.ccr),
            planes: Plane::ALL.map(|plane| {
                plane.enabled(&regs).then(|| {
                    let order = plane.priority(&regs) * 8 + plane as u8;
                    (order, plane.blend_pair(&regs))
                })
            }),
            regs,
            cellophane,
            backdrop,
        }
    }

    fn vdc_candidate(&self, line: &Line, dot: usize) -> Option<Candidate> {
        // A dot that has not arrived repeats the last one.
        let last = usize::from(self.s.vdc_dots).checked_sub(1)?;
        let (a, b) = self.peek_vdc_dot(dot.min(last))?;
        let pixel = vdc_select(line.regs.cr, a, b)?;
        let plane = if pixel.sprite() {
            Plane::VdcSprite
        } else {
            Plane::VdcBg
        };
        let color = self.lookup(pixel.colour(), plane.palette_offset(&line.regs));
        let mut candidate = line.candidate(plane, color)?;
        let bank = pixel.colour() >> 4;
        if plane == Plane::VdcSprite && line.regs.spbl & (1 << bank) == 0 {
            candidate.pair = 0;
        }
        Some(candidate)
    }

    /// Mix the current line into `out` and return how much of it is used. Call it
    /// at clock 1024, when the VDC dots are in and the palette is that of the
    /// lookup.
    pub fn mix_line(&self, out: &mut [Yuv; MAX_LINE_SAMPLES]) -> LineFormat {
        let format = self.line_format();
        let line = self.mix_setup();
        let seven = self.seven_mhz();
        for (s, sample) in out.iter_mut().take(usize::from(format.samples)).enumerate() {
            let (dot, x) = if seven { (s / 3, s / 4) } else { (s, s) };
            let mut candidates = [Candidate::default(); 3];
            let mut n = 0;
            let king = inputs::unpack(self.line_word(KING_OFFSET + x * 4))
                .and_then(|(color, bg)| line.candidate(Plane::from_bg(bg), color));
            let rainbow = inputs::unpack(self.line_word(RAINBOW_OFFSET + x * 4))
                .and_then(|(color, _)| line.candidate(Plane::Rainbow, color));
            for c in [self.vdc_candidate(&line, dot), king, rainbow]
                .into_iter()
                .flatten()
            {
                candidates[n] = c;
                n += 1;
            }
            *sample = line.compose(&mut candidates[..n]);
        }
        format
    }

    /// Mix the current line and give it to `sink` as one ADR-0037 §6 span, if the
    /// raster is visible and the sink wants pixels. `source` holds the tag bits of
    /// the PC-FX video source (`SourceId::pixel_tag`), `origin` the reference tick
    /// of this line's clock 0 and `clock_ticks` the ticks of one master clock.
    pub fn emit_line<S: FrameSink + ?Sized>(
        &self,
        source: u32,
        origin: u64,
        clock_ticks: u64,
        sink: &mut S,
    ) -> Option<LineFormat> {
        if !self.visible_raster() || !sink.wants_pixels() {
            return None;
        }
        let mut samples = [Yuv::BLACK; MAX_LINE_SAMPLES];
        let format = self.mix_line(&mut samples);
        let mut codes = [PixelCode(0); MAX_LINE_SAMPLES];
        for (code, c) in codes
            .iter_mut()
            .zip(&samples[..usize::from(format.samples)])
        {
            *code = PixelCode(source | u32::from_be_bytes([0, c.y, c.u, c.v]));
        }
        sink.span(
            Span {
                raster: self.s.raster,
                start: origin,
                period: u64::from(format.clocks_per_sample) * clock_ticks,
            },
            &codes[..usize::from(format.samples)],
        );
        Some(format)
    }
}
