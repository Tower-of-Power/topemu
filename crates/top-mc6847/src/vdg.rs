// SPDX-License-Identifier: MPL-2.0
//! Core MC6847 state machine, bus interface, sync edge generation and raster stepping.

mod state;
pub use state::Snapshot;

use crate::{
    ACTIVE_END_DOT, ACTIVE_START_DOT, CharacterRom, Colour, DOTS_PER_FIELD, DOTS_PER_LINE,
    DOTS_PER_LINE_U16, LINES_PER_FIELD, LINES_PER_FIELD_U16, ModePins, VISIBLE_HEIGHT,
    VISIBLE_START_DOT, VISIBLE_WIDTH, decode_dot,
    timing::{
        is_active_dot, is_active_line, is_fs_low_line, is_hblank_dot, is_hs_low_dot,
        is_vblank_line, is_visible,
    },
};

/// Width of the MC6847 display address bus `DA0..DA12` in bits.
pub const ADDRESS_BITS: u32 = 13;

/// Size of the MC6847 13-bit address space in bytes (`8,192`).
pub const ADDRESS_SPACE: usize = 1 << ADDRESS_BITS;

/// Mask for the 13-bit display address bus (`0x1FFF`).
pub const ADDRESS_MASK: u16 = 0x1FFF;

/// Parameters presented to the board on each VDG display-memory fetch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FetchRequest {
    /// Current 13-bit internal address counter (`0..=0x1FFF`).
    pub address: u16,
    /// Vertical scanline index inside the current character/graphics row
    /// (`0..12` in alphanumeric/semigraphics, `0..lines_per_row` in graphics).
    pub row_in_cell: u8,
    /// Current mode pins driven into the VDG before per-byte board overrides.
    pub pins: ModePins,
    /// `true` when `DA0..DA12` are actively driven (`~MS` high); `false` when
    /// `~MS` is low and the VDG has released its address bus.
    pub address_driven: bool,
}

/// Data byte and mode pin levels sampled together on a VDG fetch cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FetchSample {
    /// Byte read from `DD0..DD7`.
    pub data: u8,
    /// Mode pins latched alongside this byte (enabling board wiring such as
    /// `INV = DD6` or `A/S = DD7`).
    pub pins: ModePins,
}

impl FetchSample {
    /// Constructs a fetch sample from a data byte and mode pins.
    #[must_use]
    pub const fn new(data: u8, pins: ModePins) -> Self {
        Self { data, pins }
    }
}

/// External memory fetch callback implemented by the host board or test rig.
pub trait VideoBus {
    /// Fetches one display byte (and any per-byte mode-pin overrides such as
    /// `INV` or `A/S`) for `request`.
    fn fetch(&mut self, request: FetchRequest) -> FetchSample;
}

/// Read-only byte-slice [`VideoBus`] that wraps addresses across the slice
/// length and forwards `request.pins` unchanged.
#[derive(Clone, Copy, Debug)]
pub struct SliceBus<'a> {
    ram: &'a [u8],
}

impl<'a> SliceBus<'a> {
    /// Wraps `ram` as a simple VDG video memory.
    #[must_use]
    pub const fn new(ram: &'a [u8]) -> Self {
        Self { ram }
    }
}

impl VideoBus for SliceBus<'_> {
    fn fetch(&mut self, request: FetchRequest) -> FetchSample {
        let data = if self.ram.is_empty() {
            0
        } else {
            self.ram[usize::from(request.address) % self.ram.len()]
        };
        FetchSample::new(data, request.pins)
    }
}

/// Closure-backed [`VideoBus`] adapter.
#[derive(Clone, Copy, Debug)]
pub struct FnBus<F>(pub F);

impl<F> VideoBus for FnBus<F>
where
    F: FnMut(FetchRequest) -> FetchSample,
{
    fn fetch(&mut self, request: FetchRequest) -> FetchSample {
        (self.0)(request)
    }
}

/// Output pin levels and raster status of the MC6847.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent MC6847 output pins and raster status flags"
)]
pub struct Signals {
    /// `~HS` (Horizontal Sync) is asserted low (final 16 of 228 colour clocks).
    pub hs_low: bool,
    /// `~FS` (Field Sync) is asserted low (32 lines: 26 bottom border + 6 retrace).
    pub fs_low: bool,
    /// `~RP` (Row Preset) is asserted low (pulses during `~HS` at end of text/SG rows).
    pub rp_low: bool,
    /// Beam is inside horizontal blanking (42 colour clocks / 84 dots).
    pub hblank: bool,
    /// Beam is inside vertical blanking (19 lines: 6 retrace + 13 blank).
    pub vblank: bool,
    /// Beam is inside the 256 × 192 active display area.
    pub active_display: bool,
    /// `DA0..DA12` are actively driven (`false` when `~MS` is pulled low).
    pub address_driven: bool,
}

impl Signals {
    /// Electrical pin level of `~HS` (`true` = high, `false` = low/asserted).
    #[must_use]
    pub const fn hs_pin(self) -> bool {
        !self.hs_low
    }

    /// Electrical pin level of `~FS` (`true` = high, `false` = low/asserted).
    #[must_use]
    pub const fn fs_pin(self) -> bool {
        !self.fs_low
    }

    /// Electrical pin level of `~RP` (`true` = high, `false` = low/asserted).
    #[must_use]
    pub const fn rp_pin(self) -> bool {
        !self.rp_low
    }
}

/// Result of advancing the VDG by one dot (half colour clock).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent sync edge and fetch event flags"
)]
pub struct DotOutput {
    /// Native colour or blanking code emitted at `(line, dot)`.
    pub colour: Colour,
    /// Scanline index (`0..262`) of the emitted dot.
    pub line: u16,
    /// Dot index (`0..456`) of the emitted dot.
    pub dot: u16,
    /// Pin levels and raster status during `(line, dot)`.
    pub signals: Signals,
    /// `~HS` transitioned high → low on this dot.
    pub hs_fell: bool,
    /// `~HS` transitioned low → high on this dot.
    pub hs_rose: bool,
    /// `~FS` transitioned high → low on this dot.
    pub fs_fell: bool,
    /// `~FS` transitioned low → high on this dot.
    pub fs_rose: bool,
    /// A VRAM fetch occurred on this dot.
    pub fetched: bool,
}

/// Result of advancing the VDG by one colour clock (`CLK` period = 2 dots).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent sync edge and fetch event flags"
)]
pub struct ClockOutput {
    /// The two consecutive dots emitted during this colour clock.
    pub dots: [Colour; 2],
    /// Scanline index (`0..262`) of the first dot in this clock.
    pub line: u16,
    /// Colour clock index (`0..228`) of the first dot in this clock.
    pub clock: u16,
    /// Pin levels and raster status at the end of this colour clock.
    pub signals: Signals,
    /// `~HS` transitioned high → low during this colour clock.
    pub hs_fell: bool,
    /// `~HS` transitioned low → high during this colour clock.
    pub hs_rose: bool,
    /// `~FS` transitioned high → low during this colour clock.
    pub fs_fell: bool,
    /// `~FS` transitioned low → high during this colour clock.
    pub fs_rose: bool,
    /// A VRAM fetch occurred during this colour clock.
    pub fetched: bool,
}

/// Motorola MC6847 non-interlaced NTSC Video Display Generator state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mc6847 {
    line: u16,
    dot: u16,
    pins: ModePins,
    ms_low: bool,
    row_base: u16,
    address_counter: u16,
    row_line: u8,
    prefetched_first: bool,
    next_sample: FetchSample,
    active_sample: FetchSample,
    element_dot: u8,
    element_width: u8,
    rp_pending: bool,
    last_signals: Signals,
}

impl Mc6847 {
    /// Creates a new MC6847 in its deterministic power-on state.
    #[must_use]
    pub const fn new() -> Self {
        Self::power_on()
    }

    /// Returns the deterministic power-on state (line 0, dot 0, all mode pins
    /// low, `~MS` high, zeroed counters and latches).
    #[must_use]
    pub const fn power_on() -> Self {
        let initial_sample = FetchSample::new(0, ModePins::POWER_ON);
        Self {
            line: 0,
            dot: 0,
            pins: ModePins::POWER_ON,
            ms_low: false,
            row_base: 0,
            address_counter: 0,
            row_line: 0,
            prefetched_first: false,
            next_sample: initial_sample,
            active_sample: initial_sample,
            element_dot: 0,
            element_width: 8,
            rp_pending: false,
            last_signals: Signals {
                hs_low: false,
                fs_low: false,
                rp_low: false,
                hblank: true,
                vblank: false,
                active_display: false,
                address_driven: true,
            },
        }
    }

    /// Resets the VDG deterministically to power-on state.
    ///
    /// This also clears stored external inputs (`pins` and `ms_low`), so a
    /// family board must reapply any strapped or latched pin levels afterward.
    pub fn reset(&mut self) {
        *self = Self::power_on();
    }

    /// Returns the currently applied mode pins.
    #[must_use]
    pub const fn pins(&self) -> ModePins {
        self.pins
    }

    /// Updates the external mode pins (`A/G`, `A/S`, `INT/EXT`, `GM2..0`, `CSS`, `INV`).
    pub fn set_pins(&mut self, pins: ModePins) {
        self.pins = pins;
    }

    /// Returns `true` when `~MS` is pulled low (address bus tri-stated).
    #[must_use]
    pub const fn ms_low(&self) -> bool {
        self.ms_low
    }

    /// Sets the active-low Memory Select (`~MS`) input.
    ///
    /// When `ms_low` is `true`, the VDG immediately releases (tri-states) its
    /// `DA0..DA12` address lines so external logic can access shared RAM.
    pub fn set_ms_low(&mut self, ms_low: bool) {
        self.ms_low = ms_low;
        self.last_signals.address_driven = !ms_low;
    }

    /// Next scanline index (`0..262`) to be stepped.
    #[must_use]
    pub const fn line(&self) -> u16 {
        self.line
    }

    /// Next dot index (`0..456`) to be stepped.
    #[must_use]
    pub const fn dot(&self) -> u16 {
        self.dot
    }

    /// Next colour clock index (`0..228`) to be stepped (`dot / 2`).
    #[must_use]
    pub const fn clock(&self) -> u16 {
        self.dot / 2
    }

    /// Current 13-bit row-start address latch (`0..=0x1FFF`).
    #[must_use]
    pub const fn row_base(&self) -> u16 {
        self.row_base
    }

    /// Current scanline sub-row within the active character or graphics row.
    #[must_use]
    pub const fn row_line(&self) -> u8 {
        self.row_line
    }

    /// Current 13-bit internal display address counter (`0..=0x1FFF`).
    #[must_use]
    pub const fn address_counter(&self) -> u16 {
        self.address_counter
    }

    /// Last byte and pins fetched (power-on values before the first fetch).
    /// The fetch address is recoverable only until the row counter reloads.
    #[must_use]
    pub const fn fetch_latch(&self) -> (FetchSample, Option<u16>) {
        let address = if self.prefetched_first && self.dot < ACTIVE_END_DOT {
            Some(self.address_counter.wrapping_sub(1) & ADDRESS_MASK)
        } else {
            None
        };
        (self.next_sample, address)
    }

    /// Byte and pins held by the shifter, and the next dot within the element.
    #[must_use]
    pub const fn shifter(&self) -> (FetchSample, u8) {
        (self.active_sample, self.element_dot)
    }

    /// Value driven on `DA0..DA12`, or `None` when `~MS` is low (high-Z).
    #[must_use]
    pub const fn address_bus(&self) -> Option<u16> {
        if self.ms_low {
            None
        } else {
            Some(self.address_counter)
        }
    }

    /// Current output pin levels and raster status.
    #[must_use]
    pub const fn signals(&self) -> Signals {
        let mut s = self.last_signals;
        s.address_driven = !self.ms_low;
        s
    }

    /// Advances the VDG by one dot (half colour clock).
    pub fn step_dot(&mut self, bus: &mut impl VideoBus, rom: &impl CharacterRom) -> DotOutput {
        let cur_line = self.line;
        let cur_dot = self.dot;

        let horiz_sync_low = is_hs_low_dot(cur_dot);
        let field_sync_low = is_fs_low_line(cur_line);
        let row_preset_low = self.rp_pending && horiz_sync_low && !self.pins.ag();

        let horiz_sync_fell = !self.last_signals.hs_low && horiz_sync_low;
        let horiz_sync_rose = self.last_signals.hs_low && !horiz_sync_low;
        let field_sync_fell = !self.last_signals.fs_low && field_sync_low;
        let field_sync_rose = self.last_signals.fs_low && !field_sync_low;

        if field_sync_fell {
            self.row_base = 0;
            self.address_counter = 0;
            self.row_line = 0;
            self.prefetched_first = false;
            self.element_dot = 0;
        }

        let active_line = is_active_line(cur_line);
        let active_dot = is_active_dot(cur_dot);
        let horizontal_blank = is_hblank_dot(cur_dot);
        let vertical_blank = is_vblank_line(cur_line);
        let active_display = active_line && active_dot;

        let mut fetched = false;

        if active_line && !self.prefetched_first && cur_dot < ACTIVE_START_DOT && cur_dot % 2 == 0 {
            let lead_dots = u16::from(self.pins.mode().dots_per_byte());
            if cur_dot + lead_dots >= ACTIVE_START_DOT {
                self.perform_fetch(bus);
                self.prefetched_first = true;
                fetched = true;
            }
        }

        let colour = if active_display {
            let (dot_colour, elem_fetched) = self.eval_active_dot(cur_dot, bus, rom);
            fetched |= elem_fetched;
            dot_colour
        } else if horizontal_blank || vertical_blank {
            Colour::Blanking
        } else {
            self.pins.border_colour()
        };

        if active_line && cur_dot == ACTIVE_END_DOT - 1 {
            self.finish_active_line();
        }

        let signals = Signals {
            hs_low: horiz_sync_low,
            fs_low: field_sync_low,
            rp_low: row_preset_low,
            hblank: horizontal_blank,
            vblank: vertical_blank,
            active_display,
            address_driven: !self.ms_low,
        };
        self.last_signals = signals;

        self.advance_raster();

        DotOutput {
            colour,
            line: cur_line,
            dot: cur_dot,
            signals,
            hs_fell: horiz_sync_fell,
            hs_rose: horiz_sync_rose,
            fs_fell: field_sync_fell,
            fs_rose: field_sync_rose,
            fetched,
        }
    }

    /// Advances the VDG by one full colour clock (`CLK` period = 2 dots).
    ///
    /// Normally called when [`Self::dot`] is even (aligned to a `CLK` edge);
    /// if called on an odd dot, the two stepped dots span adjacent colour
    /// clocks (and across a line boundary at dot 455) while preserving every
    /// edge flag from both dots.
    pub fn step_clock(&mut self, bus: &mut impl VideoBus, rom: &impl CharacterRom) -> ClockOutput {
        let d0 = self.step_dot(bus, rom);
        let d1 = self.step_dot(bus, rom);
        ClockOutput {
            dots: [d0.colour, d1.colour],
            line: d0.line,
            clock: d0.dot / 2,
            signals: d1.signals,
            hs_fell: d0.hs_fell || d1.hs_fell,
            hs_rose: d0.hs_rose || d1.hs_rose,
            fs_fell: d0.fs_fell || d1.fs_fell,
            fs_rose: d0.fs_rose || d1.fs_rose,
            fetched: d0.fetched || d1.fetched,
        }
    }

    /// Steps `456` dots (one scanline duration), writing each emitted dot into
    /// `out[step.dot]`, and returns the scanline index of the first stepped dot.
    ///
    /// For a single unsplit scanline, call with [`Self::dot`] == `0`.
    pub fn render_scanline(
        &mut self,
        bus: &mut impl VideoBus,
        rom: &impl CharacterRom,
        out: &mut [Colour; DOTS_PER_LINE],
    ) -> u16 {
        let first_line = self.line;
        for _ in 0..DOTS_PER_LINE {
            let step = self.step_dot(bus, rom);
            out[usize::from(step.dot)] = step.colour;
        }
        first_line
    }

    /// Steps `119,472` dots (one 262-line NTSC field duration), filling every
    /// `(line, dot)` slot in `out` including borders and blanking.
    ///
    /// For a single unsplit field, call with `(line, dot) == (0, 0)`.
    pub fn render_field(
        &mut self,
        bus: &mut impl VideoBus,
        rom: &impl CharacterRom,
        out: &mut [[Colour; DOTS_PER_LINE]; LINES_PER_FIELD],
    ) {
        for _ in 0..DOTS_PER_FIELD {
            let step = self.step_dot(bus, rom);
            out[usize::from(step.line)][usize::from(step.dot)] = step.colour;
        }
    }

    /// Steps `119,472` dots (one 262-line NTSC field duration) and writes the
    /// canonical 372 × 243 visible aperture (left/right/top/bottom borders
    /// around the 256 × 192 active area) into `out`.
    ///
    /// For a single unsplit field, call with `(line, dot) == (0, 0)`.
    pub fn render_visible_field(
        &mut self,
        bus: &mut impl VideoBus,
        rom: &impl CharacterRom,
        out: &mut [[Colour; VISIBLE_WIDTH]; VISIBLE_HEIGHT],
    ) {
        for _ in 0..DOTS_PER_FIELD {
            let step = self.step_dot(bus, rom);
            if is_visible(step.line, step.dot) {
                let x = usize::from(step.dot - VISIBLE_START_DOT);
                let y = usize::from(step.line);
                out[y][x] = step.colour;
            }
        }
    }

    fn eval_active_dot(
        &mut self,
        cur_dot: u16,
        bus: &mut impl VideoBus,
        rom: &impl CharacterRom,
    ) -> (Colour, bool) {
        let mut fetched = false;
        if cur_dot == ACTIVE_START_DOT {
            self.element_dot = 0;
        }
        if self.element_dot == 0 {
            self.active_sample = self.next_sample;
            self.element_width = self.active_sample.pins.mode().dots_per_byte();
            if cur_dot + u16::from(self.element_width) < ACTIVE_END_DOT {
                self.perform_fetch(bus);
                fetched = true;
            }
        }
        let dot_colour = decode_dot(
            self.active_sample.data,
            self.active_sample.pins,
            self.element_dot,
            self.row_line,
            rom,
        );
        self.element_dot += 1;
        if self.element_dot >= self.element_width {
            self.element_dot = 0;
        }
        (dot_colour, fetched)
    }

    fn perform_fetch(&mut self, bus: &mut impl VideoBus) {
        let request = FetchRequest {
            address: self.address_counter,
            row_in_cell: self.row_line,
            pins: self.pins,
            address_driven: !self.ms_low,
        };
        self.next_sample = bus.fetch(request);
        self.address_counter = (self.address_counter + 1) & ADDRESS_MASK;
    }

    fn finish_active_line(&mut self) {
        let lines_per_row = self.pins.mode().lines_per_row();
        let next_row_line = self.row_line + 1;
        if next_row_line >= lines_per_row {
            self.row_base = self.address_counter;
            self.row_line = 0;
            self.rp_pending = !self.pins.ag();
        } else {
            self.row_line = next_row_line;
            self.address_counter = self.row_base;
            self.rp_pending = false;
        }
    }

    fn advance_raster(&mut self) {
        self.dot += 1;
        if self.dot >= DOTS_PER_LINE_U16 {
            self.dot = 0;
            self.prefetched_first = false;
            self.element_dot = 0;
            self.rp_pending = false;
            self.line += 1;
            if self.line >= LINES_PER_FIELD_U16 {
                self.line = 0;
            }
        }
    }
}

impl Default for Mc6847 {
    fn default() -> Self {
        Self::power_on()
    }
}
