// SPDX-License-Identifier: MPL-2.0
//! Raster timing, VDLP scanline/dot synchronization and watchdog baseline (CLIO §§3, 5).

use top_bus::av::PixelCode;

use crate::Clio;
use crate::state::{ClioStandard, LINE_MASK};
use crate::vdlp::{TDO_CLIO_SOURCE_ID, VdlpDot, VdlpLine, VdlpState};

const VINT_FIRST_DOT: u16 = 4;
const VINT_LAST_DOT: u16 = 6;
const DISPLAY_PAL_SELECT: u32 = 1 << 27;
const DISPLAY_SPECIAL_640: u32 = 1 << 26;
pub(crate) const WDOG_EXPIRY: u8 = 189;

/// Pulses observed during a raster advance. Batched advances combine pulses
/// with OR. Advance by one deadline at a time to preserve their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent hardware signals"
)]
pub struct ClioSyncEvents {
    pub pcsc: bool,
    pub vint0: bool,
    pub vint1: bool,
    pub field_end: bool,
    pub watchdog_reset: bool,
}

impl ClioSyncEvents {
    const NONE: Self = Self {
        pcsc: false,
        vint0: false,
        vint1: false,
        field_end: false,
        watchdog_reset: false,
    };

    fn merge(&mut self, other: Self) {
        self.pcsc |= other.pcsc;
        self.vint0 |= other.vint0;
        self.vint1 |= other.vint1;
        self.field_end |= other.field_end;
        self.watchdog_reset |= other.watchdog_reset;
    }
}

impl Clio {
    /// Configured video standard (`Ntsc` or `Pal`).
    #[must_use]
    pub const fn standard(&self) -> ClioStandard {
        self.state.standard
    }

    /// Returns the number of dots in each line of the configured standard.
    #[must_use]
    pub const fn line_dots(&self) -> u16 {
        self.state.standard.line_dots()
    }

    /// Returns the number of lines in the current field.
    #[must_use]
    pub const fn field_lines(&self) -> u16 {
        self.state.standard.field_lines(self.state.f0_odd)
    }

    /// Current horizontal dot counter (`HCNT`, `0..line_dots`).
    #[must_use]
    pub const fn hcnt(&self) -> u16 {
        self.state.hcnt
    }

    /// Current vertical line counter (`VCNT[10:0]`).
    #[must_use]
    pub const fn vcnt(&self) -> u16 {
        self.state.vcnt
    }

    /// Current interlaced field parity (`false` = even, `true` = odd).
    #[must_use]
    pub const fn f0_odd(&self) -> bool {
        self.state.f0_odd
    }

    /// Current `HDELAY` (`0x0080`) register byte.
    #[must_use]
    pub const fn hdelay(&self) -> u8 {
        self.state.hdelay
    }

    /// Whether the encoder dot at the current `(vcnt, hcnt)` has been emitted.
    #[must_use]
    pub const fn dot_emitted(&self) -> bool {
        self.state.dot_emitted
    }

    /// Whether `VINT` has already been evaluated on the current scanline.
    #[must_use]
    pub const fn vint_sampled(&self) -> bool {
        self.state.vint_sampled
    }

    /// Monotonic field counter incremented on every modeled field-start wrap.
    #[must_use]
    pub const fn field_index(&self) -> u64 {
        self.state.field_index
    }

    /// Counter incremented on diagnostic `HCNT`/`VCNT` writes for field alignment tracking.
    #[must_use]
    pub const fn raster_retime(&self) -> u32 {
        self.state.raster_retime
    }

    /// Passive, side-effect-free view of the integrated VDLP state.
    #[must_use]
    pub const fn vdlp_state(&self) -> &VdlpState {
        &self.state.vdlp
    }

    /// Current VDLP display control word with retain selectors resolved.
    #[must_use]
    pub const fn vdlp_display_control(&self) -> u32 {
        self.state.vdlp.display_control()
    }

    /// Last loaded 10-bit VDLP encoder control latch.
    #[must_use]
    pub const fn vdlp_encoder_control(&self) -> u16 {
        self.state.vdlp.encoder_control()
    }

    /// Whether the current scanline has an active VDL-driven VDLP line open.
    #[must_use]
    pub const fn vdlp_line_active(&self) -> bool {
        self.state.vdlp_line_active
    }

    /// Latched active-pixel horizontal start dot for the current scanline.
    #[must_use]
    pub const fn vdlp_h_start(&self) -> u16 {
        self.state.vdlp_h_start
    }

    /// Number of active encoder dots on the current open VDLP line (`0` when inactive).
    #[must_use]
    pub const fn vdlp_active_dots(&self) -> u16 {
        if self.state.vdlp_line_active {
            self.state.vdlp.line_dots()
        } else {
            0
        }
    }

    /// Whether `VCNT` lies in the modeled VDL-driven scanline region
    /// (`5..261` NTSC, `8..312` PAL).
    #[must_use]
    pub const fn is_active_display_line(&self) -> bool {
        let (start, end) = self.state.standard.vdl_line_range();
        self.state.vcnt >= start && self.state.vcnt < end
    }

    /// Whether `VCNT` is the forced VDL transfer start line (`5` NTSC, `8` PAL).
    #[must_use]
    pub const fn is_vdl_start_line(&self) -> bool {
        let (start, _) = self.state.standard.vdl_line_range();
        self.state.vcnt == start
    }

    /// Returns whether VRAM serial scanout clocks are actively shifting bitmap
    /// pixels on the current dot, making CPU SPORT transfers illegal (`ABORT` bit 8).
    #[must_use]
    pub const fn serial_clocks_active(&self) -> bool {
        if !self.state.vdlp_line_active
            || !self.state.vdlp.bitmap_enabled()
            || self.state.vdlp.line_blank()
        {
            return false;
        }
        let end = self.state.vdlp_h_start + self.state.vdlp.line_dots();
        self.state.hcnt >= self.state.vdlp_h_start && self.state.hcnt < end
    }

    /// Starts a scanline on the integrated VDLP at `hcnt == 0`, latching
    /// geometry, `HDELAY` horizontal start, and any MADAM-transferred VDL entry.
    ///
    /// Returns `(source_width, bitmap_active)` so MADAM knows whether and how
    /// many SAM pixels to capture from VRAM for this scanline.
    pub fn begin_vdl_scanline(
        &mut self,
        entry: Option<&[u32]>,
        video_dma_enabled: bool,
        force_blank: bool,
    ) -> (u16, bool) {
        if !self.is_active_display_line() || force_blank {
            self.state.vdlp_line_active = false;
            self.state.vdlp_h_start = 0;
            self.state.vdlp.finish_line();
            return (0, false);
        }
        let eff_display = self.state.vdlp.preview_display(entry);
        let (width, double_horizontal) = if (eff_display & DISPLAY_SPECIAL_640) != 0 {
            (640, false)
        } else if self.state.standard == ClioStandard::Pal
            && (eff_display & DISPLAY_PAL_SELECT) != 0
        {
            (384, true)
        } else {
            (320, true)
        };
        let line = VdlpLine {
            width,
            double_horizontal,
            odd: self.state.f0_odd,
            blank: false,
        };
        self.state.vdlp.finish_line();
        if self.state.vdlp.begin_line(line, entry).is_err() {
            self.state.vdlp_line_active = false;
            self.state.vdlp_h_start = 0;
            self.state.vdlp.finish_line();
            return (0, false);
        }
        self.state.vdlp.set_bitmap_gate(video_dma_enabled);
        let active_dots = self.state.vdlp.line_dots();
        let max_start = self.line_dots().saturating_sub(active_dots);
        let h_start = self
            .state
            .standard
            .base_h_start()
            .saturating_add(u16::from(self.state.hdelay))
            .min(max_start);
        self.state.vdlp_line_active = true;
        self.state.vdlp_h_start = h_start;
        self.resync_vdlp_cursor();
        (width, self.state.vdlp.bitmap_enabled())
    }

    /// Source column needed from SAM for the current dot, or `None` when the
    /// current dot is in blanking or has already been emitted.
    #[must_use]
    pub const fn vdlp_source_column(&self) -> Option<u16> {
        if self.state.vdlp_line_active
            && !self.state.dot_emitted
            && self.state.hcnt >= self.state.vdlp_h_start
        {
            self.state.vdlp.source_column()
        } else {
            None
        }
    }

    /// Renders and marks the current encoder dot using the supplied SAM and
    /// overlay samples. Emits tagged RGB888 blank during blanking (ADR-0030).
    #[must_use]
    pub fn render_current_dot(&mut self, input: VdlpDot) -> PixelCode {
        let blank = PixelCode::rgb888(TDO_CLIO_SOURCE_ID, None);
        let code = if self.state.vdlp_line_active
            && !self.state.dot_emitted
            && self.state.hcnt >= self.state.vdlp_h_start
        {
            self.state.vdlp.render_dot(input).unwrap_or(blank)
        } else {
            blank
        };
        self.state.dot_emitted = true;
        code
    }

    /// Advances the encoder cursor and dither for a dot whose pixels are discarded.
    pub fn discard_current_dot(&mut self) {
        if self.vdlp_source_column().is_some() {
            self.state.vdlp.advance_dot();
        }
        self.state.dot_emitted = true;
    }

    /// Marks a blank (`VBlank` or `HBlank`) dot as emitted and returns tagged RGB888 blank.
    #[must_use]
    pub fn render_blank_dot(&mut self) -> PixelCode {
        self.state.dot_emitted = true;
        PixelCode::rgb888(TDO_CLIO_SOURCE_ID, None)
    }

    /// Renders the next dots within a scanline after VINT, including blanking.
    /// The sampler receives a source column and a previous-row selector.
    /// `row_pixels` is the captured row width, which bounds right neighbors.
    ///
    /// # Panics
    /// The current dot must be emitted, VINT sampled, and the run bounded
    /// strictly before PCSC.
    pub fn render_scanline_dots(
        &mut self,
        output: &mut [PixelCode],
        row_pixels: u16,
        read: impl FnMut(u16, bool) -> u16,
    ) {
        let dots = u16::try_from(output.len()).unwrap_or(u16::MAX);
        let (first, last) = self.scanline_dot_range(dots);
        let blank = PixelCode::rgb888(TDO_CLIO_SOURCE_ID, None);
        if first == last {
            output.fill(blank);
        } else {
            self.state.vdlp.resync_dot(first);
            let start = usize::from(self.state.vdlp_h_start.saturating_sub(self.state.hcnt + 1));
            let end = start + usize::from(last - first);
            let (leading, tail) = output.split_at_mut(start);
            let (active, trailing) = tail.split_at_mut(end - start);
            leading.fill(blank);
            trailing.fill(blank);
            self.state.vdlp.render_dots(active, row_pixels, read);
        }
        self.state.hcnt += dots;
    }

    /// Advances the same scanline interval when the caller discards the pixels.
    pub fn discard_scanline_dots(&mut self, dots: u16) {
        let (first, last) = self.scanline_dot_range(dots);
        if first != last {
            self.state.vdlp.resync_dot(first);
            self.state.vdlp.discard_dots(first, last);
        }
        self.state.hcnt += dots;
    }

    fn scanline_dot_range(&self, dots: u16) -> (u16, u16) {
        debug_assert!(self.state.dot_emitted && self.state.vint_sampled);
        debug_assert!(dots < self.line_dots() - self.state.hcnt);
        let passed = self.state.hcnt + 1;
        let start = self.state.vdlp_h_start;
        let end = self.vdlp_active_dots();
        (
            passed.saturating_sub(start).min(end),
            (passed + dots).saturating_sub(start).min(end),
        )
    }

    /// Advances `hcnt` across `dots` contiguous already-known blank dots on the
    /// same scanline (strictly before VINT, active display start, and line end).
    pub fn skip_blank_dots(&mut self, dots: u16) {
        self.state.hcnt += dots;
        self.state.dot_emitted = true;
    }

    /// Writes the diagnostic horizontal count, normalizing it to the line.
    pub fn set_hcnt(&mut self, count: u16) {
        self.state.hcnt = (count & LINE_MASK) % self.line_dots();
        self.state.raster_retime = self.state.raster_retime.wrapping_add(1);
        if self.state.vdlp_line_active {
            self.resync_vdlp_cursor();
        }
    }

    /// Writes the diagnostic vertical count and parity from the `VCNT` word.
    /// The count is bounded to the modeled field plus the sync margin.
    pub fn set_vcnt(&mut self, value: u16) {
        self.state.f0_odd = value & (1 << 11) != 0;
        self.state.vcnt = (value & LINE_MASK).min(self.field_lines() + 3);
        self.state.raster_retime = self.state.raster_retime.wrapping_add(1);
    }

    /// Advances directly to the next line, evaluating its VINT compares.
    /// Any pending sample for the current line is skipped; callers should only
    /// skip provably moot lines. A returned watchdog request is applied by the
    /// board.
    #[must_use]
    pub fn advance_line(&mut self) -> ClioSyncEvents {
        let mut events = self.start_line();
        events.merge(self.compare_vint());
        events
    }

    /// Advances dot timing, pulsing PCSC at line start and sampling VINT
    /// once per line at dot 4 within the specified 4–6 dot window (U-1046).
    /// The board should split advances at reset deadlines to apply the reset
    /// before later raster effects.
    #[must_use]
    pub fn advance_dots(&mut self, mut dots: u32) -> ClioSyncEvents {
        // The steady-state single-dot path neither wraps nor samples VINT.
        if dots == 1 && self.state.vint_sampled && self.state.hcnt + 1 < self.line_dots() {
            self.state.hcnt += 1;
            self.state.dot_emitted = false;
            if self.state.vdlp_line_active {
                self.resync_vdlp_cursor();
            }
            return ClioSyncEvents::NONE;
        }
        let mut events = ClioSyncEvents::NONE;
        while dots != 0 {
            let hcnt = self.state.hcnt;
            let compare = !self.state.vint_sampled && hcnt < VINT_LAST_DOT;
            let deadline = if compare {
                VINT_FIRST_DOT.max(hcnt + 1)
            } else {
                self.line_dots()
            };
            let advance = dots.min(u32::from(deadline - hcnt));
            self.state.hcnt += u16::try_from(advance).unwrap_or(u16::MAX);
            self.state.dot_emitted = false;
            dots -= advance;
            if self.state.hcnt == self.line_dots() {
                events.merge(self.start_line());
            } else {
                if self.state.vdlp_line_active {
                    self.resync_vdlp_cursor();
                }
                if compare && self.state.hcnt == deadline {
                    events.merge(self.compare_vint());
                }
            }
        }
        events
    }

    pub(crate) fn wdog_pin(&self) -> bool {
        self.force_watchdog() || self.state.wdog_count == WDOG_EXPIRY
    }

    fn resync_vdlp_cursor(&mut self) {
        let dots_passed = if self.state.dot_emitted {
            self.state.hcnt + 1
        } else {
            self.state.hcnt
        };
        let expected = dots_passed
            .saturating_sub(self.state.vdlp_h_start)
            .min(self.state.vdlp.line_dots());
        self.state.vdlp.resync_dot(expected);
    }

    fn start_line(&mut self) -> ClioSyncEvents {
        self.state.hcnt = 0;
        self.state.vint_sampled = false;
        self.state.dot_emitted = false;
        self.state.vdlp_line_active = false;
        self.state.vdlp_h_start = 0;
        self.state.vdlp.finish_line();
        self.state.vcnt += 1;
        let field_end = self.state.vcnt >= self.field_lines();
        let watchdog_reset = if field_end {
            self.state.vcnt = 0;
            self.state.f0_odd = !self.state.f0_odd;
            self.state.field_index = self.state.field_index.wrapping_add(1);
            self.step_watchdog()
        } else {
            false
        };
        ClioSyncEvents {
            pcsc: true,
            vint0: false,
            vint1: false,
            field_end,
            watchdog_reset,
        }
    }

    fn compare_vint(&mut self) -> ClioSyncEvents {
        self.state.vint_sampled = true;
        let vint0 = self.state.vcnt == self.state.vint0;
        let vint1 = self.state.vcnt == self.state.vint1;
        self.raise_int0(u32::from(vint0) | (u32::from(vint1) << 1));
        ClioSyncEvents {
            pcsc: false,
            vint0,
            vint1,
            field_end: false,
            watchdog_reset: false,
        }
    }

    /// Whether the watchdog expires at the end of this field.
    #[must_use]
    pub const fn watchdog_due(&self) -> bool {
        self.state.wdog_armed && (self.state.wdog_count == WDOG_EXPIRY - 1 || self.force_watchdog())
    }

    fn step_watchdog(&mut self) -> bool {
        // Vertical-clocked counter (lib.rs:520) with a digital pin model pending U-1050.
        if !self.state.wdog_armed || self.state.wdog_count == WDOG_EXPIRY {
            return false;
        }
        if self.force_watchdog() {
            self.state.wdog_count = WDOG_EXPIRY;
        } else {
            self.state.wdog_count += 1;
        }
        self.state.wdog_count == WDOG_EXPIRY
    }
}
