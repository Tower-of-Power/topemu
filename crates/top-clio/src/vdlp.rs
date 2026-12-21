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
        self.render_dot_from(input.overlay, |_, previous, tap| {
            let words = if previous {
                input.previous
            } else {
                input.current
            };
            words[tap]
        })
    }

    pub(crate) fn render_dot_from(
        &mut self,
        overlay: Option<Rgb>,
        mut read: impl FnMut(u16, bool, usize) -> u16,
    ) -> Option<PixelCode> {
        let x = self.source_column()?;
        let h = u8::from(self.line.double_horizontal && self.dot & 1 != 0);
        self.advance_dot();
        let rgb = if self.line.blank || self.display & NULL != 0 {
            None
        } else if self.bitmap {
            Some(self.filter(x, h, overlay, &mut read))
        } else {
            Some(background(&self.current, self.display, overlay).rgb)
        };
        Some(PixelCode::rgb888(TDO_CLIO_SOURCE_ID, rgb))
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

#[derive(Clone, Copy)]
struct Sample {
    rgb: Rgb,
    keyed: bool,
    h: u8,
    v: u8,
    filter_h: bool,
    filter_v: bool,
}

#[derive(Clone, Copy)]
struct DotContext {
    edge: bool,
    h: u8,
    overlay: Option<Rgb>,
    noise: Rgb,
}

impl VdlpState {
    fn filter(
        &self,
        x: u16,
        h: u8,
        overlay: Option<Rgb>,
        read: &mut impl FnMut(u16, bool, usize) -> u16,
    ) -> Rgb {
        let random = self.random;
        let context = DotContext {
            edge: x == 0 || x + 1 == self.line.width,
            h,
            overlay,
            noise: core::array::from_fn(|i| (random >> (i * 3)).to_le_bytes()[0] & 7),
        };
        let current = filter_horizontal(&self.current, self.display, context, |tap| {
            read(x, false, tap)
        });
        let v = u8::from(self.line.odd);
        if !current.filter_v || current.v == v || self.display & V_INHIBIT != 0 {
            return current.rgb;
        }
        let previous = filter_horizontal(&self.previous, self.previous_display, context, |tap| {
            read(x, true, tap)
        });
        // Place the supplied V neighbor at the next cell on the side of
        // the output slot. Subpositions then determine anchor separation.
        let distance = neighbor_distance(current.v, previous.v, v);
        interpolate(current, previous, distance).rgb
    }
}

/// Distance between anchors when the target slot lies one step from center.
fn neighbor_distance(center: u8, neighbor: u8, slot: u8) -> u8 {
    if slot > center {
        2 + neighbor - center
    } else {
        2 + center - neighbor
    }
}

fn filter_horizontal(
    clut: &Clut,
    display: u32,
    context: DotContext,
    mut read: impl FnMut(usize) -> u16,
) -> Sample {
    let center = sample(clut, display, read(1), context);
    if context.edge || !center.filter_h || center.h == context.h {
        return center;
    }
    let word = if context.h > center.h {
        read(2)
    } else {
        read(0)
    };
    let other = sample(clut, display, word, context);
    let distance = neighbor_distance(center.h, other.h, context.h);
    interpolate(center, other, distance)
}

fn interpolate(mut center: Sample, other: Sample, distance: u8) -> Sample {
    if center.keyed {
        if !other.keyed {
            center.rgb = other.rgb;
            center.keyed = false;
        }
    } else if !other.keyed {
        let distance = u16::from(distance);
        center.rgb = core::array::from_fn(|i| {
            let sum = u16::from(center.rgb[i]) * (distance - 1) + u16::from(other.rgb[i]);
            (sum / distance).to_le_bytes()[0]
        });
    }
    center
}

fn background(clut: &Clut, display: u32, overlay: Option<Rgb>) -> Sample {
    select_overlay(
        Sample {
            rgb: clut.background,
            keyed: display & (FORCE_KEY | BACKGROUND_KEY) != 0,
            h: 0,
            v: 0,
            filter_h: false,
            filter_v: false,
        },
        display,
        overlay,
    )
}

fn select_overlay(mut sample: Sample, display: u32, overlay: Option<Rgb>) -> Sample {
    if sample.keyed && display & DIGITAL_OVERLAY != 0 {
        if let Some(rgb) = overlay {
            sample.rgb = rgb;
            sample.keyed = false;
        }
    }
    sample
}

fn sample(clut: &Clut, display: u32, word: u16, context: DotContext) -> Sample {
    let window = display & BYPASS != 0 && word & 0x8000 != 0;
    let path = if window { display >> 13 } else { display >> 2 };
    let live_bit0 = u8::from(word & 1 != 0);
    let live_bit15 = u8::from(word & 0x8000 != 0);
    let (h, v) = if path & (1 << 8) != 0 {
        (live_bit15, live_bit0)
    } else {
        (live_bit0, live_bit15)
    };

    let five_bits = |shift: u32| ((word >> shift) & 31).to_le_bytes()[0];
    let blue_lsb = match (path >> 2) & 3 {
        1 => u8::from(word & (1 << 5) != 0),
        2 => live_bit0,
        _ => 0,
    };
    let pens = [five_bits(10), five_bits(5), (five_bits(0) & !1) | blue_lsb];
    let zero = pens == [0; 3];
    let rgb = if zero {
        clut.background
    } else if window {
        let noise = (display & DITHER != 0).then_some(context.noise);
        bypass(pens, display & REPLICATE != 0, noise)
    } else {
        clut.lookup(pens)
    };

    select_overlay(
        Sample {
            rgb,
            keyed: display & FORCE_KEY != 0 || (zero && display & BACKGROUND_KEY != 0),
            h: subposition(path >> 4, h),
            v: subposition(path >> 6, v),
            filter_h: path & 1 != 0,
            filter_v: path & 2 != 0,
        },
        display,
        context.overlay,
    )
}

fn subposition(selector: u32, live: u8) -> u8 {
    match selector & 3 {
        1 => 1,
        2 => live,
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
