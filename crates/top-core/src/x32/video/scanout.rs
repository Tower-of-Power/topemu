// SPDX-License-Identifier: MPL-2.0
//! Native MARS source and the MD/32X pixel switch on the common time axis.
//!
//! This module captures the 320-dot MARS raster and composes it with the MD
//! raster under the selection table below. Field delivery and the host layer
//! tap (`LayerTap::field`) are in `crates/top-session/src/x32_video.rs`;
//! bitmap decode, page switching and raster timing are in the parent
//! `video` module header, whose references \[1]–\[13] the claims below cite.
//!
//! #### Whole-line mux (Proved, cooperative Play)
//!
//! `Rows::blend_line` replaces the timestamp walk in `Capture::compose_into`
//! for one complete MARS row. Capture flushes before a visible change, so a
//! single 320-dot span has one set of display inputs. An equal period and an
//! aligned start inside one MD span pair every dot with the same MD sample
//! as the walk. No second MARS span may reach that MD span. Both paths use
//! `mars_wins` after MD transparency and layer delivery. A split, missing
//! source or grid mismatch keeps the walk. Nothing predicts a future write.
//!
//! Only unobserved, unstepped `XIsland::play_step` opts a capture in.
//! `set_32x_line_batching(false)` forces the walk on the same board.
//! Serial Exact always walks. Neither the switch nor the output cursors
//! enter a state or movie. See `line_batching_requires_a_cooperative_play_capture`,
//! `whole_line_mux_matches_dots_in_every_bitmap_mode` and
//! `split_rows_and_grid_changes_resume_the_dot_walk`.
//!
//! #### Which source is visible?
//!
//! For each point in the active picture, the MD first resolves its scroll planes, window
//! and sprites. The adapter receives that one picture and the MD transparency signal
//! (YS). The 32X supplies its current bitmap mode, screen priority (PRI) and the
//! through bit of the **decoded** colour. The following table expresses Sega's
//! layer diagram as a source selection. A dash means either bit value. \1–\3
//!
//! | 32X bitmap | MD signals transparent | PRI | Through | Selected source |
//! |---|---|---|---|---|
//! | Blank | Either | — | — | MD, including its background colour |
//! | Active | Yes | — | — | 32X |
//! | Active | No | 0 | 0 | MD |
//! | Active | No | 0 | 1 | 32X |
//! | Active | No | 1 | 0 | 32X |
//! | Active | No | 1 | 1 | MD |
//!
//! Through reverses the foreground ordering. A through pixel can therefore win or
//! lose. MD pattern colour zero exposes the next MD layer before the MD makes its
//! external transparency decision. An opaque MD tile can use a nonzero index whose
//! CRAM value is black. On the 32X, direct words `$0000` and `$8000` are both
//! black, with opposite through bits. Palette index zero reads entry zero, including
//! its through bit. In all three cases the table still selects a source. \1–\4
//!
//! **Backdrop and YS.** When every MD layer has a hole, MD register 7 chooses the
//! background palette and colour. R4 Fig. 3.9 describes external transparency as
//! MD colour code zero. Its diagram leaves the register-7 value implicit. A console report
//! finds that a low-priority 32X pixel shows through a backdrop with register 7
//! equal to `$00/$10/$20/$30`, while a nonzero low nibble leaves the MD backdrop
//! visible, and that MD display enable does not change this. Thus “MD drew its
//! backdrop” alone is insufficient input to the table.
//!
//! **Provisional producer rule for 4g (`single-source`, C13).** The MD source
//! sets its transparency flag when the 4-bit colour index of its resolved pixel
//! is zero, whatever the palette bits. Only the backdrop can reach the output
//! with index zero, so in practice the flag follows register 7 bits 3:0. Tag the
//! tests that depend on this rule `single-source`. Borders, display-enable edges
//! and shadow/highlight operator pixels stay open in U-0333 until a named-board
//! capture qualifies them. \1, \3, \13; U-0333 below
//!
//! #### Where the colour paths meet
//!
//! MD Mode V CRAM has three bits per channel. The MD selects a colour and its
//! shadow/normal/highlight gain before sending RGB to the adapter through the
//! A/V link. The 32X VDP produces its own RGB from five bits per channel.
//! The service schematic shows separate RGB inputs to IC12, with the switch
//! upstream of the encoder matrix. YS into the 32X VDP and the resulting OYS
//! select output are distinct signals. At that switch, both inputs are already
//! analogue RGB. There is no digital 9-to-15-bit palette conversion or alpha
//! blend to specify. \2–\4
//!
//! For the emulator, retain both native rasters. Apply the source decision on
//! their common time axis and let the display profile project the winning native
//! code to a host colour. Native selection tests can run even when both host
//! colours are identical. Frontend Q46 and U-0106 leave the MD normal levels and
//! gains without a cited table. The relative analogue levels at the two IC12
//! inputs have a separate measurement below. ADR-0005 §3,
//! Q46, U-0106
//!
//! **4g recording contract (project format).** Bit 18 of `PixelCode` is the
//! existing source-blank flag. On the 32X it is set for bitmap blank. Within the
//! common active aperture, record these source-specific flags in bits 19–23.
//! Keep the MD CRAM word and gain and the 32X low 15 colour bits in their native
//! fields. A black colour has its blank flag clear when driven. \1–\4
//!
//! | Source | Bit 19 | Bit 20 | Bits 21–23 |
//! |---|---|---|---|
//! | MD | MD transparency: 1 when the MD signals transparent (YS), so an active 32X pixel wins regardless of PRI and through | 0 | 0 |
//! | 32X | Through bit from direct data or the CRAM word (0 when blank) | Line-latched PRI | 0 |
//!
//! Emit both unoccluded rasters on their respective dot grids and maximal
//! `SelRun` intervals identifying the passing source. Split an interval when the
//! winner changes, even when both sources drive black. Preserve register and
//! readback time separately from the line on which a new setting becomes visible.
//! The flag assignments are a recording convention. Hardware evidence covers
//! their meaning and the supported aperture; U-0051 and U-0333 cover its edges.
//!
//! **Native source capture (4g-2a).** The serial core's
//! `run_serial_with_sources` accepts separate MD and MARS frame sinks. Both use
//! absolute MD reference ticks and the same exclusive run cut. The MARS sink
//! receives 320 active dots per complete progressive active row, including blank
//! bitmap rows. Each code has source ID 3 in bits 24–30. Runs can split inside a
//! row or a dot period at a debugger cut. Concatenating the timestamped dots
//! across calls reproduces an uninterrupted capture. The first omitted active
//! span is reported as U-0051 for unsupported raster phase. A fetch crossing the
//! page end wraps (see "Page end" in `video.rs`) and omits nothing. Capture
//! buffers are disposable and outside canonical state. Runs without video delivery allocate no MARS output or decoded rows.
//!
//! **Field delivery and host layer tap (4g-2b).** Call
//! `top_session::run_s32x_field` with the serial board, a composite frame sink
//! and an optional `&mut S32xLayers`. The frame sink receives the mux winner on
//! each MD dot. On the supported H40 grid the two inputs share the active dot
//! edge. A missing MARS span passes the MD and marks the recorded field
//! incomplete. The composite preserves the winning native code, including its
//! source ID, gain or PRI/through flags and driven black.
//!
//! After a run reaches the predicted field end, `LayerTap::field()` borrows
//! both unoccluded inputs from the supplied tap. Filter `Field.lines` by source
//! ID (0 for MD, 3 for MARS). Each line points into `Field.spans`. For each
//! span, read `count` consecutive codes starting at `first`. Its first dot is
//! at `line.origin.edge + span.start` on the MD reference clock, followed by
//! dots spaced by `span.period`. MD includes its full raster. MARS covers its
//! active aperture, including bitmap-blank rows. Bit 19 distinguishes a through
//! black MARS pixel from an ordinary black MARS pixel in the unoccluded layer.
//!
//! `Field.select` records contiguous intervals with the same winning source.
//! `start` and `len` are MD reference ticks from the MD line origin, with an
//! exclusive end. Source and composite share the same field index and cuts.
//! The supplied tap returns `None` if execution stops short of the target.
//! Passing `None` as the layer request bypasses source copies and select-run
//! collection. The core still produces the native inputs needed by the mux.
//! The tap stores only the two layers and the selection intervals. To present
//! the composite, keep the frame-sink output or reconstruct it by reading the
//! selected layer at each dot.

use alloc::{boxed::Box, vec::Vec};
use top_bus::AdapterObservation;
use top_bus::av::{FrameSink, PixelCode, SourceId, Span};

use super::{super::XIsland, Video};

const DOT: u64 = 8 * top_time::MCLK_TICKS as u64;
const WIDTH: usize = 320;

pub(crate) struct Capture {
    start: u64,
    cursor: u64,
    spans: Vec<(Span, usize)>,
    codes: Vec<PixelCode>,
    missing: Option<AdapterObservation>,
    pub(in crate::x32) batch_lines: bool,
}

impl Capture {
    pub fn new(start: u64) -> Self {
        Self {
            start,
            cursor: start,
            spans: Vec::new(),
            codes: Vec::new(),
            missing: None,
            batch_lines: false,
        }
    }

    pub fn publish(&self, sink: &mut (impl FrameSink + ?Sized)) -> Option<AdapterObservation> {
        let mut codes = self.codes.as_slice();
        for &(span, count) in &self.spans {
            let (batch, rest) = codes.split_at(count);
            sink.span(span, batch);
            codes = rest;
        }
        self.missing
    }

    pub fn compose(
        &self,
        md: crate::MdOutput,
        composite: &mut impl FrameSink,
        layers: Option<(&mut dyn FrameSink, &mut dyn FrameSink)>,
    ) -> Option<AdapterObservation> {
        match layers {
            Some((md_sink, mars_sink)) => {
                self.publish(mars_sink);
                self.compose_into(md, composite, md_sink);
            }
            None => self.compose_into(md, composite, &mut ()),
        }
        self.missing
    }

    fn compose_into(
        &self,
        mut md: crate::MdOutput,
        composite: &mut impl FrameSink,
        md_layer: &mut (impl FrameSink + ?Sized),
    ) {
        let mut rows = Rows {
            spans: &self.spans,
            codes: &self.codes,
        };
        let mut mars = rows.dots().peekable();
        let mut offset = 0;
        for (span, count) in md.spans {
            let row = &mut md.codes[offset..offset + count];
            if let Some(palette) = &md.palette {
                for (code, index) in row.iter_mut().zip(&palette[offset..offset + count]) {
                    // U-0333: valid resolved index, low nibble zero (including register 7).
                    if index.0 & 0x20f == 0x200 {
                        code.0 |= PixelCode::MD_TRANSPARENT;
                    }
                }
            }
            md_layer.span(span, row);
            if self.batch_lines && self.missing.is_none() && rows.blend_line(span, row) {
                mars = rows.dots().peekable();
            } else {
                for (i, code) in row.iter_mut().enumerate() {
                    let t = span.start + i as u64 * span.period;
                    while mars.peek().is_some_and(|(start, _)| *start < t) {
                        mars.next();
                    }
                    if let Some(&(start, &x)) = mars.peek()
                        && start == t
                        && mars_wins(*code, x)
                    {
                        *code = x;
                    }
                }
            }
            composite.span(span, row);
            offset += count;
        }
    }

    /// The caller flushes the half-open interval before mutating a visible input.
    fn advance(&mut self, video: &Video, end: u64) {
        let period = DOT;
        while self.cursor < end {
            let field = video.phase(self.cursor);
            let line = u16::try_from(field / Video::LINE).expect("progressive raster");
            let phase = field % Video::LINE;
            let ticks = (end - self.cursor).min(Video::LINE - phase);
            let first = phase.div_ceil(period).min(320);
            let last = (phase + ticks).div_ceil(period).min(320);
            if first < last && u64::from(line) < video.active() {
                if !video.regs.synced && video.regs.line_mode & 3 != 0 {
                    self.missing.get_or_insert(AdapterObservation::VdpPhase);
                } else {
                    let row = video.native_line(line);
                    let span = Span {
                        raster: line,
                        start: self.cursor + (first * period - phase),
                        period,
                    };
                    let codes = &row[first as usize..last as usize];
                    self.codes.extend_from_slice(codes);
                    self.spans.push((span, codes.len()));
                }
            }
            self.cursor += ticks;
        }
    }
}

#[derive(Clone, Copy)]
struct Rows<'a> {
    spans: &'a [(Span, usize)],
    codes: &'a [PixelCode],
}

impl<'a> Rows<'a> {
    fn dots(self) -> impl Iterator<Item = (u64, &'a PixelCode)> {
        self.spans
            .iter()
            .flat_map(|(span, count)| (0..*count).map(|i| span.start + i as u64 * span.period))
            .zip(self.codes)
    }

    fn blend_line(&mut self, md: Span, row: &mut [PixelCode]) -> bool {
        if row.len() < WIDTH || md.period != DOT {
            return false;
        }
        // The dot walk may have covered earlier spans. Retire only those
        // strictly before this MD span, retaining any overlapping fragment.
        while let Some((&(source, count), rest)) = self.spans.split_first() {
            let (codes, tail) = self.codes.split_at(count);
            if source.start + (count as u64 - 1) * source.period < md.start {
                self.spans = rest;
                self.codes = tail;
                continue;
            }
            if count != WIDTH || source.period != DOT || source.start < md.start {
                return false;
            }
            let delta = source.start - md.start;
            let last = md.start + (row.len() as u64 - 1) * DOT;
            if delta > (row.len() - WIDTH) as u64 * DOT
                || delta % DOT != 0
                || rest.first().is_some_and(|(next, _)| next.start <= last)
            {
                return false;
            }
            let first = usize::try_from(delta / DOT).expect("start inside MD span");
            for (pixel, &x) in row[first..first + WIDTH].iter_mut().zip(codes) {
                if mars_wins(*pixel, x) {
                    *pixel = x;
                }
            }
            self.spans = rest;
            self.codes = tail;
            return true;
        }
        false
    }
}

fn word_at(bytes: &[u8], index: usize) -> u16 {
    u16::from_be_bytes([bytes[2 * index], bytes[2 * index + 1]])
}

impl XIsland {
    pub(crate) fn replace_capture(
        &mut self,
        capture: Option<Box<Capture>>,
    ) -> Option<Box<Capture>> {
        core::mem::replace(&mut self.video.capture, capture)
    }

    pub(crate) fn begin_capture(&mut self, start: u64) {
        self.video.capture = Some(Box::new(Capture::new(start)));
    }

    // A provisional run can be discarded by the joint CD resolver. Retain
    // the initial MD cut, which need not equal the saved SH frontier.
    pub(crate) fn rewind_capture(&mut self) {
        if let Some(out) = &mut self.video.capture {
            out.cursor = out.start;
            out.spans.clear();
            out.codes.clear();
            out.missing = None;
        }
    }

    pub(crate) fn finish_capture(
        &mut self,
        end: Option<u64>,
        md: Option<crate::MdOutput>,
        composite: &mut impl FrameSink,
        layers: Option<(&mut dyn FrameSink, &mut dyn FrameSink)>,
    ) -> Option<AdapterObservation> {
        if let Some(end) = end {
            self.video.capture_until(end);
        }
        self.video
            .capture
            .take()
            .zip(md)
            .filter(|_| end.is_some())
            .and_then(|(mars, md)| mars.compose(md, composite, layers))
    }
}

impl Video {
    pub fn capture_until(&mut self, end: u64) {
        if let Some(mut out) = self.capture.take() {
            out.advance(self, end);
            self.capture = Some(out);
        }
    }

    /// Sample an active row using the current display page, line latch and
    /// common CRAM. The word address wraps at the end of the page (U-0055).
    /// The caller must pass a line inside the active height.
    pub fn native_line(&self, line: u16) -> [PixelCode; 320] {
        debug_assert!(u64::from(line) < self.active());
        let mode = self.regs.line_mode & 3;
        let flags =
            SourceId::MarsVdp.pixel_tag() | u32::from(self.regs.line_mode & 0x80 != 0) << 20;
        let mut pixels = [PixelCode(flags | (1 << 18)); 320];
        if mode == 0 {
            return pixels;
        }

        let page = self.pages[usize::from(self.regs.display)].bytes();
        let pointer = usize::from(word_at(page, usize::from(line)));
        let skip = usize::from(self.regs.line_shift && pointer & 255 != 255);
        // No mode reads more than 320 words and the shifted extra pixel.
        let mut source = [0; 2 * 321];
        let before = &page[2 * pointer..];
        let (head, wrapped) = source.split_at_mut(before.len().min(2 * 321));
        head.copy_from_slice(&before[..head.len()]);
        wrapped.copy_from_slice(&page[..wrapped.len()]);
        let colour = |word: u16| {
            PixelCode(flags | u32::from(word & 0x7fff) | (u32::from(word & 0x8000) << 4))
        };
        let palette = |index: u8| colour(word_at(self.cram.bytes(), usize::from(index)));
        match mode {
            1 => {
                for (out, &index) in pixels.iter_mut().zip(&source[skip..skip + 320]) {
                    *out = palette(index);
                }
            }
            2 => {
                let words = source[2 * skip..2 * (skip + 320)].chunks_exact(2);
                for (out, w) in pixels.iter_mut().zip(words) {
                    *out = colour(u16::from_be_bytes([w[0], w[1]]));
                }
            }
            _ => {
                let mut out = pixels.as_mut_slice();
                let mut skip = skip;
                for run in source.chunks_exact(2) {
                    let count = (usize::from(run[0]) + 1 - skip).min(out.len());
                    let (span, rest) = out.split_at_mut(count);
                    span.fill(palette(run[1]));
                    if rest.is_empty() {
                        break;
                    }
                    out = rest;
                    skip = 0;
                }
            }
        }
        pixels
    }
}

fn mars_wins(md: PixelCode, mars: PixelCode) -> bool {
    let blank = mars.0 & PixelCode::SOURCE_BLANK != 0;
    let through = mars.0 & PixelCode::MARS_THROUGH != 0;
    let priority = mars.0 & PixelCode::MARS_PRIORITY != 0;
    !blank && (md.0 & PixelCode::MD_TRANSPARENT != 0 || priority ^ through)
}

#[cfg(test)]
mod tests;
