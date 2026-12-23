// SPDX-License-Identifier: MPL-2.0
//! Chip-side field prediction and half-open output batches. A session keeps the
//! prediction across stops, lends the sink and arbitrates DMA through the bus.
use crate::ports::pbc;
use crate::{Ports, Raster, Region, RenderError, VideoHacks};
use top_bus::av::{FieldCut, FrameSink, LayerSink, Parity, PixelCode, Span};

impl Raster {
    /// Last counter before the vertical jump and first counter after it.
    /// A first counter of 512 describes the full, linear NTSC V30 raster.
    #[must_use]
    pub fn field_rows(&self, parity: Parity) -> (u16, u16) {
        if self.mode4() {
            return pbc::rows(self.config.region);
        }
        let odd = u16::from(parity == Parity::Odd);
        // SPEC-QUESTION: 4 (U-0115), both PAL field length hypotheses are selectable.
        let alternate = parity != Parity::Progressive
            && self.config.pal_interlace == crate::PalInterlace::Alternate312And313;
        let pal_adjust = u16::from(alternate);
        let pal_odd = pal_adjust * odd;
        match (self.config.region, self.active_lines()) {
            (Region::Ntsc, 224) => (0xea, 0x1e5 - odd),
            (Region::Pal, 224) => (0x102 - pal_adjust, 0x1ca - pal_odd),
            (Region::Pal, _) => (0x10a - pal_adjust, 0x1d2 - pal_odd),
            (Region::Ntsc, _) => (511, 512),
        }
    }

    /// H and V of the host field cut. It is at the same distance from the line
    /// origin in every H32 mode, but native Mode 4 has not stepped V there yet.
    fn field_edge(&self) -> (u16, u16) {
        if self.mode4() {
            (crate::mode4::NATIVE_FIELD_CUT, pbc::HEIGHT - 1)
        } else {
            (self.v_step(), self.active_lines())
        }
    }

    #[must_use]
    pub fn at_field_edge(&self) -> bool {
        (self.state.h, self.state.v) == self.field_edge()
    }
    #[must_use]
    pub fn parity(&self) -> Parity {
        if self.interlace() & 1 == 0 {
            Parity::Progressive
        } else if self.state.odd {
            Parity::Odd
        } else {
            Parity::Even
        }
    }
    fn field_max_ticks(&self) -> u64 {
        3420 * 3
            * if self.config.region == Region::Pal {
                314
            } else {
                264
            }
    }
    /// Reference ticks to the next predicted field cut. Simulate one horizontal
    /// orbit, then skip whole lines using the same vertical transition as play.
    /// None denotes the unresolved fast-H32 clock.
    #[must_use]
    pub fn next_cut_ticks(&self) -> Option<u64> {
        let mut r = Self {
            state: self.state,
            config: self.config,
        };
        let (edge, _) = r.field_edge();
        let max = self.field_max_ticks();
        let mut ticks = 0;
        loop {
            ticks += u64::from(r.pixel_master_clocks()?) * 3;
            r.tick_pixel();
            if r.state.h == edge {
                break;
            }
        }
        let period = if r.clock_select() == 1 { 3360 } else { 3420 };
        while !r.at_field_edge() && ticks < max {
            if r.state.v == r.active_lines() && r.interlace() & 1 != 0 {
                r.state.odd = !r.state.odd;
            }
            r.advance_line();
            ticks += 3 * period;
        }
        Some(ticks.min(max))
    }
}

/// Session-owned cursor. Output belongs to the interval containing the start of
/// the pixel, including when a cut falls inside a stretched pixel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VideoCursor {
    pub next_dot: u64,
}
impl Ports {
    /// Render [cursor,end) in scanline batches. A caller with register writes
    /// at time T advances to T, applies the writes, then resumes at the cursor.
    /// # Errors
    /// Returns the first unresolved mode with the cursor at its dot. All
    /// completed output has been delivered, including a partial line.
    pub fn render_until<T: LayerSink>(
        &mut self,
        cursor: &mut VideoCursor,
        end: u64,
        hack: VideoHacks,
        tap: &mut T,
        sink: &mut impl FrameSink,
        mut read: impl FnMut(u32) -> Option<u16>,
    ) -> Result<VideoHacks, RenderError> {
        let mut buf = [PixelCode(0); 420];
        let mut span = Span {
            start: cursor.next_dot,
            period: 0,
            raster: 0,
        };
        let mut n = 0;
        let mut observed = VideoHacks::STRICT;
        if cursor.next_dot >= end {
            return Ok(observed);
        }
        // Registers 0–18 and the debug word only change between calls.
        let mode4 = self.raster().mode4();
        if mode4 {
            self.native_mode4_ready()?;
        }
        let plan = if mode4 { None } else { Some(self.dot_plan()?) };
        while cursor.next_dot < end {
            let sample = match &plan {
                Some(plan) => self.dot(plan, hack, tap, &mut read),
                None => Ok(self.native_mode4_dot(tap, &mut read)),
            };
            let dot = match sample {
                Ok(dot) => dot,
                Err(e) => {
                    if n > 0 {
                        sink.span(span, &buf[..n]);
                    }
                    return Err(e);
                }
            };
            if n == buf.len() || span.raster != dot.line || span.period != u64::from(dot.period) {
                if n > 0 {
                    sink.span(span, &buf[..n]);
                }
                n = 0;
                span = Span {
                    start: cursor.next_dot,
                    period: u64::from(dot.period),
                    raster: dot.line,
                };
            }
            buf[n] = dot.code;
            n += 1;
            observed = observed.union(dot.hack);
            self.tick_pixel();
            cursor.next_dot = cursor.next_dot.saturating_add(u64::from(dot.period));
        }
        if n > 0 {
            sink.span(span, &buf[..n]);
        }
        Ok(observed)
    }
}

impl Ports {
    #[must_use]
    pub fn pbc_field_rows(&self) -> (u16, u16) {
        pbc::rows(self.raster().config.region)
    }

    /// The fixed PBC raster shares the native H32 cut and scanline origin.
    /// Its 192-line V counter has a different regional jump and steps after the
    /// cut, so the cut still reads V=191.
    #[must_use]
    pub fn predict_pbc_field(&self, now: u64, next_dot: u64) -> Option<FieldInterval> {
        if next_dot < now {
            return None;
        }
        let next = self.next_pbc_raster(next_dot);
        let (last, first) = self.pbc_field_rows();
        let lines = u64::from(last + 1 + 512 - first);
        let h = next.state.h;
        let v = pbc::physical_row(next.config.region, next.state.v);
        let row = (u64::from(v) + lines - u64::from(h >= pbc::V_STEP)) % lines;
        let dot = u64::from(if h >= 0x1d2 { h - 170 } else { h });
        let period = u64::from(pbc::LINE_TICKS) * lines;
        let phase = row * u64::from(pbc::LINE_TICKS) + dot * u64::from(pbc::DOT_TICKS);
        let edge = 191 * u64::from(pbc::LINE_TICKS) + u64::from(pbc::FIELD_CUT * pbc::DOT_TICKS);
        let distance = (edge + period - phase) % period;
        Some(FieldInterval {
            start: now,
            end: next_dot.checked_add(if distance == 0 { period } else { distance })?,
            start_cut: (now == next_dot && distance == 0).then(Raster::pbc_field_cut),
            parity: Parity::Progressive,
        })
    }

    #[must_use]
    pub fn pbc_field_info(
        &self,
        interval: FieldInterval,
        index: u64,
        cursor: VideoCursor,
    ) -> top_bus::av::FieldInfo {
        let next = self.next_pbc_raster(cursor.next_dot);
        interval.info_at_edge(
            index,
            &next,
            cursor,
            next.state.h == pbc::FIELD_CUT && next.state.v == pbc::HEIGHT - 1,
        )
    }

    fn next_pbc_raster(&self, next_dot: u64) -> Raster {
        let mut next = *self.raster();
        if next_dot != 0 {
            pbc::advance_beam(&mut next);
        }
        next
    }
}

/// Kept by the session across debugger stops. Timing changes after this call
/// affect the alignment result while the promised end stays fixed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FieldInterval {
    pub start: u64,
    pub end: u64,
    start_cut: Option<FieldCut>,
    parity: Parity,
}
impl Raster {
    #[must_use]
    pub fn predict_field(&self, now: u64, next_dot: u64) -> Option<FieldInterval> {
        if next_dot < now {
            return None;
        }
        let end = next_dot
            .saturating_add(self.next_cut_ticks()?)
            .min(now.checked_add(self.field_max_ticks())?);
        Some(FieldInterval {
            start: now,
            end,
            start_cut: (now == next_dot && self.at_field_edge()).then(|| self.field_cut()),
            parity: match (self.at_field_edge(), self.parity()) {
                (true, Parity::Even) => Parity::Odd,
                (true, Parity::Odd) => Parity::Even,
                (_, p) => p,
            },
        })
    }
}
impl FieldInterval {
    /// Whether capture starting at this cut has the beginning of the raster field.
    #[must_use]
    pub const fn starts_at_field_edge(self) -> bool {
        self.start_cut.is_some()
    }

    #[must_use]
    pub fn info(self, index: u64, raster: &Raster, cursor: VideoCursor) -> top_bus::av::FieldInfo {
        self.info_at_edge(index, raster, cursor, raster.at_field_edge())
    }

    fn info_at_edge(
        self,
        index: u64,
        raster: &Raster,
        cursor: VideoCursor,
        at_field_edge: bool,
    ) -> top_bus::av::FieldInfo {
        top_bus::av::FieldInfo {
            index,
            complete: cursor.next_dot >= self.end,
            aperture: top_bus::av::Aperture::FullRaster,
            standard: match raster.config.region {
                Region::Pal => top_bus::av::VideoStandard::Pal,
                Region::Ntsc => top_bus::av::VideoStandard::Ntsc,
            },
            start: self.start,
            end: self.end,
            parity: self.parity,
            aligned: self.starts_at_field_edge() && cursor.next_dot == self.end && at_field_edge,
            start_cut: self.start_cut,
        }
    }
}
