// SPDX-License-Identifier: MPL-2.0
//! CLIO video display line processor (VDLP) for discrete and integrated 3DO.
//!
//! The board supplies transferred VDL entries and the current/previous SAM
//! samples. CLIO resolves those samples to the digital encoder-input dots.
//!
//! # Register and command map
//!
//! - Header words 0–3 carry DMA control, current and previous framebuffer
//!   addresses, and the next VDL pointer. See [`VdlHeader`] for decoding.
//! - Following words load the three 32-entry CLUTs, background entry 32,
//!   display controls or the 10-bit encoder latch. See [`VdlCommand`].
//! - Display bits 28–22 select encoder null, PAL, special 640, bypass,
//!   `SlipStream` over composite, forced key and background key. Bits 21–13
//!   and 10–2 control window and normal H/V positions and filters,
//!   respectively, with bypass PRNG/replication at bits 12/11.
//!   Bit 1 is colors-only and bit 0 inhibits V interpolation for one line.
//!
//! # Behaviour and quirks
//!
//! 1. Latch completed transfers at a line boundary. Save the outgoing CLUTs
//!    and display controls for the previous input before applying incoming
//!    commands to the current input. The caller schedules transfers and
//!    provides the line's geometry. \[1]\[2]
//! 2. Interpolate resolved digital samples, with separate normal/window
//!    controls, before packing the native RGB dot. H is gated at both
//!    outer source pixels. The standalone model uses separable, linear
//!    distance weights with truncation after each axis (U-1041). \[2]
//! 3. `SlipStream` substitutes its digital sample before interpolation;
//!    across a keyed/opaque pair extend the opaque color. An unsubstituted
//!    keyed result keeps its local RGB payload. The encoder key and analog
//!    composite path are outside the RGB tap (U-1042, U-1044). \[2]\[3]
//! 4. CLIO tags each RGB888 dot with [`SourceId::TdoClio`] in bits
//!    24–30. Bit 18 is red data. Null and raster blank emit bit 31
//!    with zero RGB, distinct from driven black. VID2 includes the
//!    complete word and the line source. \[3]\[4]
//!
//! # Known unknowns
//!
//! - U-1040 — Hardware latch phase and colors-only effects. Retain the
//!   colors-only bit without inferring another write or timing effect.
//! - U-1041 — Silicon corner weights, intermediate widths and rounding.
//! - U-1042/U-1048 — Dither taps, clock/seed, missing overlay and key behavior.
//!   Advance the existing deterministic CLIO PRNG substitute once per
//!   emitted dot and use three consecutive three-bit groups for RGB.
//! - U-1043/U-1044 — Aperture, parity and encoder routing. Geometry and
//!   raster blanking come from the caller. PAL/special-640 bits are retained.
//!
//! # References
//!
//! 1. CLIO split, `crates/top-clio/src/lib.rs:362`.
//! 2. Merged transfer and pixel spec, `crates/top-madam/src/lib.rs:214`
//!    and notes 15–19 at `crates/top-madam/src/lib.rs:536`.
//! 3. Native digital video contract, `docs/adr/0026-3do-family.md:348`.
//! 4. Field framing and digest, `crates/top-bus/src/av.rs:535` (`Field::write_vid2`).

use top_bus::av::{PixelCode, SourceId};
use top_state::{Pod, StateError};

use crate::clut::{Clut, Rgb, bypass};
use crate::regs::next_rand;
use crate::state::INITIAL_SEED;
use crate::vdl::{VdlCommand, VdlDmaControl, VdlHeader, VdlpError};

mod block;

/// Source of the tagged native RGB codes in a CLIO field.
pub const TDO_CLIO_SOURCE_ID: SourceId = SourceId::TdoClio;

const MAX_LINE_DOTS: u16 = 944;
const NULL: u32 = 1 << 28;
const BYPASS: u32 = 1 << 25;
const DIGITAL_OVERLAY: u32 = 1 << 24;
const FORCE_KEY: u32 = 1 << 23;
const BACKGROUND_KEY: u32 = 1 << 22;
const DITHER: u32 = 1 << 12;
const REPLICATE: u32 = 1 << 11;
const V_INHIBIT: u32 = 1;
const DISPLAY_MASK: u32 = 0x1fff_ffff;
const SELECTOR_SHIFTS: [u32; 6] = [4, 6, 8, 15, 17, 19];

/// Geometry and external blanking sampled at the beginning of a line.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct VdlpLine {
    /// Number of source pixels, including any border slots supplied by the caller.
    #[id(1)]
    pub width: u16,
    /// Two successive encoder slots per source pixel.
    #[id(2)]
    pub double_horizontal: bool,
    /// Field parity selects the output slot on the vertical axis.
    #[id(3)]
    pub odd: bool,
    /// Raster blanking overrides bitmap and background RGB.
    #[id(4)]
    pub blank: bool,
}

impl VdlpLine {
    const fn dots(self) -> u16 {
        if self.double_horizontal {
            self.width.saturating_mul(2)
        } else {
            self.width
        }
    }
}

/// Input for one encoder dot. Each framebuffer array contains the left,
/// center and right samples at the source column reported by
/// [`Vdlp::source_column`]. Edge neighbors are ignored. The same source
/// column supplies both dots when horizontally doubled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VdlpDot {
    pub current: [u16; 3],
    pub previous: [u16; 3],
    /// Digital `SlipStream` RGB for this output slot, when available.
    pub overlay: Option<[u8; 3]>,
}

/// Standalone VDLP checkpoint. Includes the in-flight line cursor, palettes,
/// controls and dither phase. The caller retains SAM data and transfer timing.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct VdlpState {
    #[id(1)]
    current: Clut,
    #[id(2)]
    previous: Clut,
    #[id(3)]
    display: u32,
    #[id(4)]
    previous_display: u32,
    #[id(5)]
    encoder: u16,
    #[id(6)]
    bitmap: bool,
    #[id(7)]
    random: u32,
    #[id(8)]
    line: VdlpLine,
    #[id(9)]
    dot: u16,
}

impl VdlpState {
    pub(crate) const fn power_on() -> Self {
        Self {
            current: Clut::power_on(),
            previous: Clut::power_on(),
            display: 0,
            previous_display: 0,
            encoder: 0,
            bitmap: false,
            random: INITIAL_SEED,
            line: VdlpLine {
                width: 0,
                double_horizontal: false,
                odd: false,
                blank: false,
            },
            dot: 0,
        }
    }

    /// Checks the encodable control latches and in-flight dot cursor.
    ///
    /// # Errors
    /// Returns `InvalidScalar` for invalid controls, geometry or PRNG phase.
    pub fn validate(&self) -> Result<(), StateError> {
        let invalid_idle = self.line.width == 0
            && (self.line.double_horizontal || self.line.odd || self.line.blank);
        if invalid_idle
            || self.line.dots() > MAX_LINE_DOTS
            || self.dot > self.line.dots()
            || self.encoder > 0x3ff
            || self.random == 0
            || !valid_display(self.display)
            || !valid_display(self.previous_display)
            || self.previous_display & V_INHIBIT != 0
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    pub(crate) const fn line_dots(&self) -> u16 {
        self.line.dots()
    }

    pub(crate) const fn line_blank(&self) -> bool {
        self.line.blank
    }

    pub(crate) const fn bitmap_enabled(&self) -> bool {
        self.bitmap
    }

    pub(crate) const fn dot_cursor(&self) -> u16 {
        self.dot
    }

    pub(crate) const fn display_control(&self) -> u32 {
        self.display
    }

    pub(crate) const fn encoder_control(&self) -> u16 {
        self.encoder
    }

    pub(crate) fn seed_dither(&mut self, seed: u32) {
        self.random = if seed == 0 { INITIAL_SEED } else { seed };
    }

    pub(crate) fn set_bitmap_gate(&mut self, enabled: bool) {
        if !enabled {
            self.bitmap = false;
        }
    }

    pub(crate) fn finish_line(&mut self) {
        self.dot = self.line.dots();
    }

    pub(crate) fn resync_dot(&mut self, dot: u16) {
        self.dot = dot.min(self.line.dots());
    }

    pub(crate) fn preview_display(&self, entry: Option<&[u32]>) -> u32 {
        let mut eff = self.display & !V_INHIBIT;
        if let Some(words) = entry {
            if let Ok((_, commands)) = VdlHeader::parse(words) {
                for &word in commands {
                    if let VdlCommand::Display(value) = VdlCommand::decode(word) {
                        eff = resolve_selectors(eff, value);
                    }
                }
            }
        }
        eff
    }

    pub(crate) const fn source_column(&self) -> Option<u16> {
        if self.dot >= self.line.dots() {
            return None;
        }
        Some(if self.line.double_horizontal {
            self.dot / 2
        } else {
            self.dot
        })
    }

    pub(crate) fn begin_line(
        &mut self,
        line: VdlpLine,
        entry: Option<&[u32]>,
    ) -> Result<Option<VdlHeader>, VdlpError> {
        if self.source_column().is_some() {
            return Err(VdlpError::LineInProgress);
        }
        if line.width == 0 || line.dots() > MAX_LINE_DOTS {
            return Err(VdlpError::InvalidWidth);
        }
        let entry = entry.map(VdlHeader::parse).transpose()?;

        self.previous = self.current;
        self.display &= !V_INHIBIT;
        self.previous_display = self.display;
        self.line = line;
        self.dot = 0;

        if let Some((header, commands)) = entry {
            self.bitmap = header.dma.enabled(VdlDmaControl::BITMAP);
            for &word in commands {
                self.command(VdlCommand::decode(word));
            }
        }
        Ok(entry.map(|(header, _)| header))
    }

    fn command(&mut self, command: VdlCommand) {
        match command {
            VdlCommand::Clut { index, mask, rgb } => self.current.load(index, mask, rgb),
            VdlCommand::Background(rgb) => self.current.background = rgb,
            VdlCommand::Encoder(value) => self.encoder = value,
            VdlCommand::Display(value) => {
                self.display = resolve_selectors(self.display, value);
            }
            VdlCommand::NoOp | VdlCommand::Reserved => {}
        }
    }

    pub(crate) fn render_dot(&mut self, input: VdlpDot) -> Option<PixelCode> {
        let overlay = input.overlay;
        let x = self.source_column()?;
        let h = u32::from(self.line.double_horizontal && self.dot & 1 != 0);
        self.advance_dot();
        let rgb = if self.line.blank || self.display & NULL != 0 {
            None
        } else if self.bitmap {
            let context = self.dot_context(x, h, self.random);
            let resolve = |clut, display, word| {
                let resolved = sample(clut, display, word).dithered(context.noise);
                select_overlay(resolved, display, overlay)
            };
            Some(self.filter(
                context,
                |tap| resolve(&self.current, self.display, input.current[tap]),
                |tap| resolve(&self.previous, self.previous_display, input.previous[tap]),
            ))
        } else {
            Some(background(&self.current, self.display, overlay).rgb())
        };
        Some(PixelCode::rgb888(TDO_CLIO_SOURCE_ID, rgb))
    }

    /// Renders the next `output.len()` dots of the line without an overlay,
    /// with the same result as one [`Self::render_dot`] each. `read` returns
    /// the source sample at a column of the current or previous (`true`) row.
    /// `row_pixels` bounds the right neighbor.
    ///
    /// # Panics
    /// The run must end within the line.
    pub(crate) fn render_dots(
        &mut self,
        output: &mut [PixelCode],
        row_pixels: u16,
        mut read: impl FnMut(u16, bool) -> u16,
    ) {
        let end = usize::from(self.dot) + output.len();
        assert!(end <= usize::from(self.line.dots()));
        let end = u16::try_from(end).unwrap_or(u16::MAX);
        let flat = if self.line.blank || self.display & NULL != 0 {
            Some(None)
        } else if self.bitmap {
            None
        } else {
            Some(Some(background(&self.current, self.display, None).rgb()))
        };
        if let Some(rgb) = flat {
            output.fill(PixelCode::rgb888(TDO_CLIO_SOURCE_ID, rgb));
            self.discard_dots(self.dot, end);
            return;
        }

        // A block costs the same however few columns it has to show, so a short
        // run goes dot by dot. So does a row that ends early, where a right
        // neighbor is not the next column.
        let slots = if self.line.double_horizontal { 2 } else { 1 };
        if row_pixels < self.line.width || output.len() < block::WORTHWHILE * slots {
            self.render_run(output, row_pixels, &mut read);
            return;
        }
        let head = usize::from(self.dot) % slots;
        let (head, rest) = output.split_at_mut(head);
        let mut columns = rest.len() / slots;
        if columns % block::COLUMNS < block::WORTHWHILE {
            columns -= columns % block::COLUMNS;
        }
        let (body, tail) = rest.split_at_mut(columns * slots);
        self.render_run(head, row_pixels, &mut read);
        self.render_columns(body, slots, &mut read);
        self.render_run(tail, row_pixels, &mut read);
    }

    /// [`Self::render_dots`] one dot at a time. Each source sample is resolved
    /// once and shared by the dots that use it.
    fn render_run(
        &mut self,
        output: &mut [PixelCode],
        row_pixels: u16,
        read: &mut impl FnMut(u16, bool) -> u16,
    ) {
        if output.is_empty() {
            return;
        }
        let Some(mut x) = self.source_column() else {
            return;
        };

        let width = self.line.width;
        let mut current = RowTaps::default();
        let mut previous = RowTaps::default();
        // The previous row is needed only if a path enables the V filter.
        let window = if self.display & BYPASS != 0 {
            self.display >> 13
        } else {
            0
        };
        let vertical =
            self.display & V_INHIBIT == 0 && (self.display >> 2 | window) & FILTER_V != 0;
        let mut seek = |x: u16, step: bool| {
            current.seek(x, step, width, row_pixels, |x| {
                sample(&self.current, self.display, read(x, false))
            });
            if vertical {
                previous.seek(x, step, width, row_pixels, |x| {
                    sample(&self.previous, self.previous_display, read(x, true))
                });
            }
            (current.0, previous.0)
        };

        let mut rows = seek(x, false);
        let mut random = self.random;
        let mut dot = self.dot;
        for pixel in output {
            let column = if self.line.double_horizontal {
                dot / 2
            } else {
                dot
            };
            if column != x {
                x = column;
                rows = seek(x, true);
            }
            let h = u32::from(self.line.double_horizontal && dot & 1 != 0);
            dot += 1;
            random = next_rand(random);
            let context = self.dot_context(x, h, random);
            let rgb = self.filter(
                context,
                |tap| rows.0[tap].dithered(context.noise),
                |tap| rows.1[tap].dithered(context.noise),
            );
            *pixel = PixelCode::rgb888(TDO_CLIO_SOURCE_ID, Some(rgb));
        }
        self.dot = dot;
        self.random = random;
    }

    pub(crate) fn advance_dot(&mut self) {
        self.dot += 1;
        self.random = next_rand(self.random);
    }

    pub(crate) fn discard_dots(&mut self, first: u16, last: u16) {
        let mut random = self.random;
        for _ in first..last {
            random = next_rand(random);
        }
        self.random = random;
        self.dot = last;
    }
}

/// Standalone CLIO display processor.
pub struct Vdlp {
    state: VdlpState,
}

impl Vdlp {
    /// Initializes a blank display processor with no line in flight.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: VdlpState::power_on(),
        }
    }

    /// Borrows the current checkpoint.
    #[must_use]
    pub const fn state(&self) -> &VdlpState {
        &self.state
    }

    /// Restores a validated checkpoint.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if validation fails.
    pub fn from_state(state: VdlpState) -> Result<Self, StateError> {
        state.validate()?;
        Ok(Self { state })
    }

    /// Replaces the checkpoint atomically after validation.
    ///
    /// # Errors
    /// Returns `InvalidScalar` and preserves the running state if validation fails.
    pub fn load_state(&mut self, state: VdlpState) -> Result<(), StateError> {
        state.validate()?;
        self.state = state;
        Ok(())
    }

    /// Display control latch with retain selectors resolved.
    #[must_use]
    pub const fn display_control(&self) -> u32 {
        self.state.display_control()
    }

    /// Last loaded 10-bit encoder control value.
    #[must_use]
    pub const fn encoder_control(&self) -> u16 {
        self.state.encoder_control()
    }

    /// Seeds the standalone video PRNG. Zero selects the nonzero cold seed.
    pub fn seed_dither(&mut self, seed: u32) {
        self.state.seed_dither(seed);
    }

    /// Starts a line and applies an optional complete entry transferred by
    /// MADAM. Returns the decoded header if an entry was supplied. With
    /// no entry, controls persist and the one-line V inhibit expires.
    ///
    /// # Errors
    /// Returns an error if the preceding line is in flight, the geometry
    /// is invalid or the entry has the wrong length. State is preserved.
    pub fn begin_line(
        &mut self,
        line: VdlpLine,
        entry: Option<&[u32]>,
    ) -> Result<Option<VdlHeader>, VdlpError> {
        self.state.begin_line(line, entry)
    }

    /// Source column needed for the next dot, or `None` at a line boundary.
    #[must_use]
    pub const fn source_column(&self) -> Option<u16> {
        self.state.source_column()
    }

    /// Advances one dot with the supplied SAM and digital overlay samples.
    /// Returns `None` at a line boundary without advancing the PRNG.
    #[must_use]
    pub fn render_dot(&mut self, input: VdlpDot) -> Option<PixelCode> {
        self.state.render_dot(input)
    }
}

fn valid_display(display: u32) -> bool {
    display & !DISPLAY_MASK == 0
        && SELECTOR_SHIFTS
            .iter()
            .all(|shift| (display >> shift) & 3 != 3)
}

fn resolve_selectors(old: u32, mut new: u32) -> u32 {
    for shift in SELECTOR_SHIFTS {
        let mask = 3 << shift;
        if new & mask == mask {
            new = (new & !mask) | (old & mask);
        }
    }
    new
}

/// Path control bits after selecting the normal or window field.
const FILTER_H: u32 = 1;
const FILTER_V: u32 = 2;

/// One resolved source sample packed in a word: `0xRRGGBB` below its flags.
#[derive(Clone, Copy, Default)]
struct Sample(u32);

impl Sample {
    const RGB: u32 = 0x00ff_ffff;
    const KEYED: u32 = 1 << 24;
    /// Bypass expansion takes its low bits from the dot's noise.
    const DITHER: u32 = 1 << 25;
    const FILTER_H: u32 = 1 << 26;
    const FILTER_V: u32 = 1 << 27;
    const H_SHIFT: u32 = 28;
    const V_SHIFT: u32 = 29;

    const fn new(rgb: Rgb, flags: u32) -> Self {
        let [r, g, b] = rgb;
        Self(u32::from_be_bytes([0, r, g, b]) | flags)
    }

    const fn has(self, flag: u32) -> bool {
        self.0 & flag != 0
    }

    const fn h(self) -> u32 {
        self.0 >> Self::H_SHIFT & 1
    }

    const fn v(self) -> u32 {
        self.0 >> Self::V_SHIFT & 1
    }

    const fn rgb(self) -> Rgb {
        let [_, r, g, b] = self.0.to_be_bytes();
        [r, g, b]
    }

    const fn with_rgb(self, rgb: u32) -> Self {
        Self(self.0 & !Self::RGB | rgb)
    }

    /// Merges the dot's packed noise into the low bits of a dithered sample.
    const fn dithered(self, noise: u32) -> Self {
        if self.has(Self::DITHER) {
            Self(self.0 | noise)
        } else {
            self
        }
    }
}

/// Resolved left, center and right samples around one source column.
#[derive(Default)]
struct RowTaps([Sample; 3]);

impl RowTaps {
    /// Moves to column `x`. `step` means the taps hold column `x - 1`.
    fn seek(
        &mut self,
        x: u16,
        step: bool,
        width: u16,
        row_pixels: u16,
        mut resolve: impl FnMut(u16) -> Sample,
    ) {
        let [_, center, right] = self.0;
        // Outer neighbors are ignored by the filter, so keep any value there.
        if step {
            self.0[0] = center;
        } else if x != 0 {
            self.0[0] = resolve(x - 1);
        }
        self.0[1] = if step && x < row_pixels {
            right
        } else {
            resolve(x)
        };
        if x + 1 < width {
            self.0[2] = resolve((x + 1).min(row_pixels.max(1) - 1));
        }
    }
}

#[derive(Clone, Copy)]
struct DotContext {
    edge: bool,
    h: u32,
    /// Three bits of dither noise per channel, packed like [`Sample`].
    noise: u32,
}

impl VdlpState {
    fn dot_context(&self, x: u16, h: u32, random: u32) -> DotContext {
        DotContext {
            edge: x == 0 || x + 1 == self.line.width,
            h,
            noise: (random & 7) << 16 | (random >> 3 & 7) << 8 | random >> 6 & 7,
        }
    }

    /// Resolves one dot. The closures supply the left, center or right
    /// (0, 1 or 2) sample of the current and previous rows.
    fn filter(
        &self,
        context: DotContext,
        current: impl Fn(usize) -> Sample,
        previous: impl Fn(usize) -> Sample,
    ) -> Rgb {
        let current = filter_horizontal(context, current);
        let v = u32::from(self.line.odd);
        if !current.has(Sample::FILTER_V) || current.v() == v || self.display & V_INHIBIT != 0 {
            return current.rgb();
        }
        let previous = filter_horizontal(context, previous);
        // Place the supplied V neighbor at the next cell on the side of
        // the output slot. Subpositions then determine anchor separation.
        let distance = neighbor_distance(current.v(), previous.v(), v);
        interpolate(current, previous, distance).rgb()
    }
}

/// Distance between anchors when the target slot lies one step from center.
fn neighbor_distance(center: u32, neighbor: u32, slot: u32) -> u32 {
    if slot > center {
        2 + neighbor - center
    } else {
        2 + center - neighbor
    }
}

fn filter_horizontal(context: DotContext, taps: impl Fn(usize) -> Sample) -> Sample {
    let center = taps(1);
    if context.edge || !center.has(Sample::FILTER_H) || center.h() == context.h {
        return center;
    }
    let other = taps(if context.h > center.h() { 2 } else { 0 });
    let distance = neighbor_distance(center.h(), other.h(), context.h);
    interpolate(center, other, distance)
}

fn interpolate(center: Sample, other: Sample, distance: u32) -> Sample {
    if other.has(Sample::KEYED) {
        return center;
    }
    let (near, far) = (center.0 & Sample::RGB, other.0 & Sample::RGB);
    if center.has(Sample::KEYED) {
        return Sample(center.0 & !Sample::KEYED).with_rgb(far);
    }
    debug_assert!(matches!(distance, 2 | 3));
    center.with_rgb(if distance == 2 {
        // Truncated mean of each channel.
        (near & far) + ((near ^ far) & 0x00fe_fefe) / 2
    } else {
        blend_third(near, far)
    })
}

/// `(2 * near + far) / 3` for each channel, truncated. Channels are spread to
/// 21-bit lanes, where `sum * 683 >> 11` divides sums up to 765 exactly.
fn blend_third(near: u32, far: u32) -> u32 {
    const LANES: u64 = 0xff << 42 | 0xff << 21 | 0xff;
    let spread = |rgb: u32| {
        let rgb = u64::from(rgb);
        rgb & 0xff | (rgb & 0xff00) << 13 | (rgb & 0x00ff_0000) << 26
    };
    let blend = (((spread(near) * 2 + spread(far)) * 683) >> 11) & LANES;
    let [b, ..] = blend.to_le_bytes();
    let [g, ..] = (blend >> 21).to_le_bytes();
    let [r, ..] = (blend >> 42).to_le_bytes();
    u32::from_be_bytes([0, r, g, b])
}

fn background(clut: &Clut, display: u32, overlay: Option<Rgb>) -> Sample {
    let keyed = display & (FORCE_KEY | BACKGROUND_KEY) != 0;
    let sample = Sample::new(clut.background, if keyed { Sample::KEYED } else { 0 });
    select_overlay(sample, display, overlay)
}

fn select_overlay(sample: Sample, display: u32, overlay: Option<Rgb>) -> Sample {
    match overlay {
        Some(rgb) if sample.has(Sample::KEYED) && display & DIGITAL_OVERLAY != 0 => {
            Sample::new(rgb, sample.0 & !(Sample::RGB | Sample::KEYED))
        }
        _ => sample,
    }
}

/// Resolves one source word, before the dot's dither noise and overlay.
fn sample(clut: &Clut, display: u32, word: u16) -> Sample {
    let window = display & BYPASS != 0 && word & 0x8000 != 0;
    let path = if window { display >> 13 } else { display >> 2 };
    let live_bit0 = u32::from(word & 1);
    let live_bit15 = u32::from(word >> 15);
    let (h, v) = if path & (1 << 8) != 0 {
        (live_bit15, live_bit0)
    } else {
        (live_bit0, live_bit15)
    };

    let five_bits = |shift: u32| ((word >> shift) & 31).to_le_bytes()[0];
    let blue_lsb = match (path >> 2) & 3 {
        1 => u8::from(word & (1 << 5) != 0),
        2 => u8::from(word & 1 != 0),
        _ => 0,
    };
    let pens = [five_bits(10), five_bits(5), (five_bits(0) & !1) | blue_lsb];
    let zero = pens == [0; 3];
    let rgb = if zero {
        clut.background
    } else if window {
        let replicate = display & (DITHER | REPLICATE) == REPLICATE;
        bypass(pens, replicate)
    } else {
        clut.lookup(pens)
    };

    let flag = |set: bool, flag: u32| if set { flag } else { 0 };
    let keyed = display & FORCE_KEY != 0 || (zero && display & BACKGROUND_KEY != 0);
    let dither = window && !zero && display & DITHER != 0;
    Sample::new(
        rgb,
        flag(keyed, Sample::KEYED)
            | flag(dither, Sample::DITHER)
            | flag(path & FILTER_H != 0, Sample::FILTER_H)
            | flag(path & FILTER_V != 0, Sample::FILTER_V)
            | subposition(path >> 4, h) << Sample::H_SHIFT
            | subposition(path >> 6, v) << Sample::V_SHIFT,
    )
}

fn subposition(selector: u32, live: u32) -> u32 {
    match selector & 3 {
        1 => 1,
        2 => live,
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
