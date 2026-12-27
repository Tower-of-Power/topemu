// SPDX-License-Identifier: MPL-2.0
//! EF9340/EF9341 state, mailbox command/data interface, page memory mapping
//! and scanline/field rendering. Note numbers refer to the crate header.

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::{
    CHUNK, COLUMNS, DISPLAY_WIDTH, HEIGHT_50HZ, HEIGHT_60HZ, PAGE_RAM_LEN, REGULAR_ROWS,
    SERVICE_ROW, SERVICE_ROW_HEIGHT, VERSION,
    charset::{CharacterRom, ExtendedMemory},
    regs::{attr, cmd, delim, m, pixel, r, status, y0},
};

/// Buffer validation error returned by [`Ef934x::render_field`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenderError {
    /// `stride` is smaller than [`DISPLAY_WIDTH`] (320 pixels).
    StrideTooSmall,
    /// `out` cannot hold the full visible field without overlap or overflow.
    BufferTooSmall,
}

/// Serialized scalar and page RAM state for the EF9340/EF9341 pair.
///
/// Registered as chunk `EF93` v1 in `schemas/shared.lock`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    /// EF9341 mailbox register `TA`.
    #[id(1)]
    pub ta: u8,
    /// EF9341 mailbox register `TB`.
    #[id(2)]
    pub tb: u8,
    /// Column cursor `X` (`0..=63`).
    #[id(3)]
    #[range(0..64)]
    pub x: u8,
    /// Row cursor `Y` (`0..=31`).
    #[id(4)]
    #[range(0..32)]
    pub y: u8,
    /// Origin row and vertical zoom register `Y0` (`0..=63`).
    #[id(5)]
    #[range(0..64)]
    pub y0: u8,
    /// Display and timing control register `R`.
    #[id(6)]
    pub r: u8,
    /// Access mode and slice counter register `M`.
    #[id(7)]
    pub m: u8,
    /// Command status `BUSY` flag (note 2, U-4206). Always `false` between
    /// transfers in v1; validation rejects `true`.
    #[id(8)]
    pub busy: bool,
    /// Current flash phase toggled by `tick_frame`.
    #[id(9)]
    pub blink: bool,
    /// Frame counter driving the blink toggle (`0..32`).
    #[id(10)]
    #[range(0..32)]
    pub blink_prescaler: u8,
    /// Double-height vertical row parity across scanline groups (note 8).
    #[id(11)]
    pub h_parity: bool,
    /// Internal attribute page RAM bank `A` (1,024 bytes).
    #[id(12)]
    pub ram_a: [u8; PAGE_RAM_LEN],
    /// Internal character-code page RAM bank `B` (1,024 bytes).
    #[id(13)]
    pub ram_b: [u8; PAGE_RAM_LEN],
}

impl Registers {
    /// Deterministic power-on / reset state: all registers, counters and both
    /// page RAM banks cleared to zero.
    pub const POWER_ON: Self = Self {
        ta: 0,
        tb: 0,
        x: 0,
        y: 0,
        y0: 0,
        r: 0,
        m: 0,
        busy: false,
        blink: false,
        blink_prescaler: 0,
        h_parity: false,
        ram_a: [0; PAGE_RAM_LEN],
        ram_b: [0; PAGE_RAM_LEN],
    };
}

/// Decoded role of one page RAM `(attribute, code)` cell.
enum CellKind {
    /// Semigraphic glyph (`A.b7 = 1`, `B & $E0 != $80`).
    Graphic { fg: u8, bg: u8, code: u8 },
    /// Illegal semigraphic code (`A.b7 = 1`, `B & $E0 == $80`).
    IllegalGraphic,
    /// Serial attribute delimiter (`A.b7 = 0`, `B & $E0 == $80`).
    Delimiter { fg: u8, bg: u8, flags: u8 },
    /// Alphanumeric glyph (`A.b7 = 0`, `B & $E0 != $80`).
    Alphanumeric {
        fg: u8,
        code: u8,
        double_height: bool,
        double_width: bool,
        inverted: bool,
    },
}

/// Per-scanline serial display state carried from column 0 to column 39.
struct RowState {
    fg: u8,
    bg: u8,
    conceal: bool,
    boxed: bool,
    underline: bool,
    /// Right half of a double-width glyph pending for the next column.
    pending_right_half: Option<u8>,
}

impl RowState {
    const fn start(r_reg: u8) -> Self {
        Self {
            fg: 0,
            bg: 0,
            conceal: false,
            boxed: r_reg & r::BOXING != 0,
            underline: false,
            pending_right_half: None,
        }
    }

    fn apply_delimiter(&mut self, flags: u8, r_reg: u8) {
        self.conceal = (flags & delim::CONCEAL != 0) && (r_reg & r::CONCEAL != 0);
        self.boxed = (flags & delim::UNBOX == 0) && (r_reg & r::BOXING != 0);
        self.underline = flags & delim::UNDERLINE != 0;
    }
}

/// Thomson EF9340 (VIN) + EF9341 (GEN) display controller pair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ef934x {
    state: Registers,
}

impl Default for Ef934x {
    fn default() -> Self {
        Self::new()
    }
}

impl Ef934x {
    /// Creates a new EF9340/EF9341 pair in its deterministic power-on state.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: Registers::POWER_ON,
        }
    }

    /// Resets all registers, internal flags and page RAM banks to zero.
    pub fn reset(&mut self) {
        self.state = Registers::POWER_ON;
    }

    /// Returns a shared reference to the chip's internal registers and RAM.
    #[must_use]
    pub const fn registers(&self) -> &Registers {
        &self.state
    }

    /// Returns the attribute page RAM bank `A`.
    #[must_use]
    pub const fn ram_a(&self) -> &[u8; PAGE_RAM_LEN] {
        &self.state.ram_a
    }

    /// Returns the character-code page RAM bank `B`.
    #[must_use]
    pub const fn ram_b(&self) -> &[u8; PAGE_RAM_LEN] {
        &self.state.ram_b
    }

    /// Active display height in scanlines for the current `R.b6` mode:
    /// 250 in 50 Hz mode, 210 in 60 Hz mode.
    #[must_use]
    pub const fn visible_height(&self) -> u16 {
        if self.state.r & r::MODE_50HZ != 0 {
            HEIGHT_50HZ
        } else {
            HEIGHT_60HZ
        }
    }

    /// Performs a host write to the EF9341 mailbox interface.
    ///
    /// - `command = true, reg_b = false`: stages parameter byte in `TA`.
    /// - `command = true, reg_b = true`: latches `TB` and executes command.
    /// - `command = false, reg_b = false`: stages data byte in `TA`.
    /// - `command = false, reg_b = true`: latches `TB` and executes page RAM
    ///   or extended-memory slice write selected by `M[7:5]`.
    pub fn write(&mut self, command: bool, reg_b: bool, data: u8, exram: &mut impl ExtendedMemory) {
        if !reg_b {
            self.state.ta = data;
            return;
        }
        self.state.tb = data;
        self.state.busy = true;
        if command {
            self.exec_command(data);
        } else {
            self.exec_data_write(exram);
        }
        // Instantaneous completion in the current model (U-4206).
        self.state.busy = false;
    }

    /// Performs a host read from the EF9341 mailbox interface.
    ///
    /// - `command = true, reg_b = false`: returns status (`BUSY` on bit 7).
    /// - `command = true, reg_b = true`: returns `0`.
    /// - `command = false, reg_b = false`: returns `TA`.
    /// - `command = false, reg_b = true`: returns previous `TB` while
    ///   executing the page RAM or slice read selected by `M[7:5]`.
    #[must_use]
    pub fn read(
        &mut self,
        command: bool,
        reg_b: bool,
        charset: &CharacterRom,
        exram: &impl ExtendedMemory,
    ) -> u8 {
        if command {
            return if !reg_b && self.state.busy {
                status::BUSY
            } else {
                0
            };
        }
        if !reg_b {
            return self.state.ta;
        }
        let out = self.state.tb;
        self.state.busy = true;
        self.exec_data_read(charset, exram);
        // Instantaneous completion in the current model (U-4206).
        self.state.busy = false;
        out
    }

    /// Advances the blink prescaler by one video frame (~0.5 s period: 24
    /// frames in 50 Hz mode, 32 frames in 60 Hz mode; note 9).
    pub const fn tick_frame(&mut self) {
        self.state.blink_prescaler = self.state.blink_prescaler.wrapping_add(1) & 0x1f;
        if self.state.r & r::MODE_50HZ != 0 && self.state.blink_prescaler == 24 {
            self.state.blink_prescaler = 0;
        }
        if self.state.blink_prescaler == 0 {
            self.state.blink = !self.state.blink;
        }
    }

    /// Renders one scanline (`vpos`, zero-based from the top service row) into
    /// `out` (up to [`DISPLAY_WIDTH`] = 320 pixels). Each output byte packs
    /// `b0` red, `b1` green, `b2` blue and `b3` raw pin `I` (note 10).
    ///
    /// **Ordering contract.** Callers must invoke `render_scanline`
    /// sequentially once per scanline from `vpos = 0` through the field height
    /// because vertical double-height parity (`h_parity`) resets at `vpos = 0`
    /// and updates at the end of odd scanlines that finish slice 9 of a
    /// regular row. Skipping or repeating those boundary lines will alter
    /// subsequent double-height rows.
    pub fn render_scanline(
        &mut self,
        vpos: u16,
        out: &mut [u8],
        charset: &CharacterRom,
        exram: &impl ExtendedMemory,
    ) {
        if vpos == 0 {
            self.state.h_parity = false;
        }

        let line = out.iter_mut().take(DISPLAY_WIDTH);

        if self.state.r & r::DISPLAY_ENABLE == 0 || vpos >= self.visible_height() {
            for px in line {
                *px = 0;
            }
            let slice = self.scanline_slice(vpos);
            self.update_vertical_parity(vpos, slice, false);
            return;
        }

        let (slice, y_row_opt) = self.locate_scanline(vpos);

        let Some(y_row) = y_row_opt else {
            // Disabled service row outputs black with raw I asserted.
            for px in line {
                *px = pixel::INCRUSTATION;
            }
            return;
        };

        let saw_dh = self.render_row(y_row, slice, out, charset, exram);
        self.update_vertical_parity(vpos, slice, saw_dh);
    }

    /// Validates `stride` and `out` capacity, then renders the entire visible
    /// field (`0..self.visible_height()`) row by row into `out`, returning the
    /// number of scanlines rendered (250 for 50 Hz, 210 for 60 Hz).
    ///
    /// Does not modify chip state on error and does not call
    /// [`Self::tick_frame`]; call it once per frame so blink timing stays
    /// explicit.
    ///
    /// # Errors
    /// Returns [`RenderError::StrideTooSmall`] if `stride < DISPLAY_WIDTH`, or
    /// [`RenderError::BufferTooSmall`] if the required buffer length overflows
    /// or exceeds `out.len()`.
    pub fn render_field(
        &mut self,
        out: &mut [u8],
        stride: usize,
        charset: &CharacterRom,
        exram: &impl ExtendedMemory,
    ) -> Result<u16, RenderError> {
        if stride < DISPLAY_WIDTH {
            return Err(RenderError::StrideTooSmall);
        }
        let height = self.visible_height();
        let required = usize::from(height - 1)
            .checked_mul(stride)
            .and_then(|n| n.checked_add(DISPLAY_WIDTH))
            .ok_or(RenderError::BufferTooSmall)?;
        if out.len() < required {
            return Err(RenderError::BufferTooSmall);
        }
        for vpos in 0..height {
            let start = usize::from(vpos) * stride;
            let row = &mut out[start..start + DISPLAY_WIDTH];
            self.render_scanline(vpos, row, charset, exram);
        }
        Ok(height)
    }

    fn scanline_slice(&self, vpos: u16) -> u8 {
        let zoom_2x = (self.state.y0 & y0::ZOOM_2X != 0) && vpos >= SERVICE_ROW_HEIGHT;
        let slice = if zoom_2x {
            ((vpos - SERVICE_ROW_HEIGHT) % 20) / 2
        } else {
            vpos % 10
        };
        u8::try_from(slice).unwrap_or(0)
    }

    fn locate_scanline(&self, vpos: u16) -> (u8, Option<u8>) {
        let zoom_2x = (self.state.y0 & y0::ZOOM_2X != 0) && vpos >= SERVICE_ROW_HEIGHT;
        let slice_u8 = self.scanline_slice(vpos);
        if vpos < SERVICE_ROW_HEIGHT {
            let row = if self.state.r & r::SERVICE_ROW != 0 {
                Some(SERVICE_ROW)
            } else {
                None
            };
            return (slice_u8, row);
        }
        let row_step = if zoom_2x { 20 } else { 10 };
        let offset = (vpos - SERVICE_ROW_HEIGHT) / row_step;
        let row_sum = u16::from(self.state.y0 & y0::ORIGIN_MASK) + offset;
        let y_row = u8::try_from(row_sum % u16::from(REGULAR_ROWS)).unwrap_or(0);
        (slice_u8, Some(y_row))
    }

    fn update_vertical_parity(&mut self, vpos: u16, slice: u8, saw_double_height: bool) {
        if vpos >= SERVICE_ROW_HEIGHT && (vpos & 1 != 0) && slice == 9 {
            self.state.h_parity = saw_double_height && !self.state.h_parity;
        }
    }

    fn exec_command(&mut self, opcode: u8) {
        match opcode & cmd::MASK {
            cmd::BEGIN_ROW => {
                self.state.x = 0;
                self.state.y = self.state.ta & 0x1f;
            }
            cmd::LOAD_Y => {
                self.state.y = self.state.ta & 0x1f;
            }
            cmd::LOAD_X => {
                self.state.x = self.state.ta & 0x3f;
            }
            cmd::INC_CURSOR => {
                self.inc_cursor();
            }
            cmd::LOAD_M => {
                self.state.m = self.state.ta;
            }
            cmd::LOAD_R => {
                self.state.r = self.state.ta;
            }
            cmd::LOAD_Y0 => {
                self.state.y0 = self.state.ta & y0::VALID_MASK;
            }
            _ => {}
        }
    }

    fn exec_data_write(&mut self, exram: &mut impl ExtendedMemory) {
        let addr = page_addr(self.state.x, self.state.y);
        match self.state.m & m::OP_MASK {
            m::WRITE_INC => {
                self.state.ram_a[addr] = self.state.ta;
                self.state.ram_b[addr] = self.state.tb;
                self.inc_cursor();
            }
            m::WRITE => {
                self.state.ram_a[addr] = self.state.ta;
                self.state.ram_b[addr] = self.state.tb;
            }
            m::WRITE_SLICE => {
                let attr_byte = self.state.ram_a[addr];
                let code_byte = self.state.ram_b[addr];
                let slice = self.state.m & m::SLICE_MASK;
                if code_byte >= 0xa0 {
                    exram.write(exram_addr(attr_byte, code_byte, slice), self.state.ta);
                }
                self.state.m = (self.state.m & 0xf0) | ((slice + 1) % 10);
            }
            _ => {}
        }
    }

    fn exec_data_read(&mut self, charset: &CharacterRom, exram: &impl ExtendedMemory) {
        let addr = page_addr(self.state.x, self.state.y);
        match self.state.m & m::OP_MASK {
            m::READ_INC => {
                self.state.ta = self.state.ram_a[addr];
                self.state.tb = self.state.ram_b[addr];
                self.inc_cursor();
            }
            m::READ => {
                self.state.ta = self.state.ram_a[addr];
                self.state.tb = self.state.ram_b[addr];
            }
            m::READ_SLICE => {
                let attr_byte = self.state.ram_a[addr];
                let code_byte = self.state.ram_b[addr];
                let slice = self.state.m & m::SLICE_MASK;
                self.state.ta = 0xff;
                self.state.tb = 0xff;
                if code_byte >= 0xa0 {
                    self.state.ta = exram.read(exram_addr(attr_byte, code_byte, slice));
                } else if code_byte < 0x80 && slice < 10 {
                    self.state.ta = charset.slice((attr_byte & 0x80) | (code_byte & 0x7f), slice);
                }
                self.state.m = (self.state.m & 0xf0) | ((slice + 1) % 10);
            }
            _ => {}
        }
    }

    fn inc_cursor(&mut self) {
        self.state.x = self.state.x.wrapping_add(1);
        if matches!(self.state.x, 40 | 48 | 56 | 64) {
            self.state.y = (self.state.y + 1) & 0x1f;
            if self.state.y == REGULAR_ROWS {
                self.state.y = 0;
            }
            self.state.x = 0;
        }
    }

    fn render_row(
        &self,
        y_row: u8,
        slice: u8,
        out: &mut [u8],
        charset: &CharacterRom,
        exram: &impl ExtendedMemory,
    ) -> bool {
        let mut row = RowState::start(self.state.r);
        let mut saw_double_height = false;
        let mut cells = out.chunks_mut(8).take(COLUMNS);

        for x in 0..40u8 {
            let addr = page_addr(x, y_row);
            let attr_byte = self.state.ram_a[addr];
            let code_byte = self.state.ram_b[addr];
            let kind = decode_cell(attr_byte, code_byte);
            let on_cursor =
                (self.state.r & r::CURSOR != 0) && x == self.state.x && y_row == self.state.y;
            let blink_enabled = self.state.r & r::BLINK != 0;
            let mut blink_active = blink_enabled && self.state.blink;
            let mut invert = on_cursor && !blink_active;
            let mut pending_delim = None;
            let mut next_half = None;

            let mut pattern = match kind {
                CellKind::IllegalGraphic => 0xff,
                CellKind::Graphic { fg, bg, code } => {
                    row.fg = fg;
                    row.bg = bg;
                    fetch_graphic_slice(attr_byte, code, slice, charset, exram)
                }
                CellKind::Delimiter { fg, bg, flags } => {
                    row.fg = fg;
                    row.bg = bg;
                    pending_delim = Some(flags);
                    0xff
                }
                CellKind::Alphanumeric {
                    fg,
                    code,
                    double_height,
                    double_width,
                    inverted,
                } => {
                    row.fg = fg;
                    if double_height {
                        saw_double_height = true;
                    }
                    if inverted {
                        invert = !invert;
                        blink_active = blink_enabled && !self.state.blink;
                    }
                    if double_width {
                        if let Some(right_half) = row.pending_right_half.take() {
                            right_half
                        } else {
                            let scaled_slice =
                                scale_slice(slice, double_height, self.state.h_parity);
                            let glyph = fetch_alpha_slice(
                                attr_byte,
                                code,
                                scaled_slice,
                                row.underline,
                                charset,
                                exram,
                            );
                            let (left, right) = split_double_width(glyph);
                            next_half = Some(right);
                            left
                        }
                    } else {
                        let scaled_slice = scale_slice(slice, double_height, self.state.h_parity);
                        fetch_alpha_slice(
                            attr_byte,
                            code,
                            scaled_slice,
                            row.underline,
                            charset,
                            exram,
                        )
                    }
                }
            };

            let is_delim_code =
                matches!(kind, CellKind::Delimiter { .. } | CellKind::IllegalGraphic);
            if blink_active && !on_cursor && !is_delim_code && (attr_byte & attr::STEADY == 0) {
                pattern = 0;
            }
            if invert {
                pattern = !pattern;
            }

            row.pending_right_half = next_half;

            if let Some(cell) = cells.next() {
                emit_cell(cell, pattern, &row);
            }
            if let Some(flags) = pending_delim {
                row.apply_delimiter(flags, self.state.r);
            }
        }
        saw_double_height
    }
}

const fn decode_cell(attr_byte: u8, code_byte: u8) -> CellKind {
    let fg = attr_byte & attr::FG_MASK;
    let bg = (attr_byte & attr::BG_MASK) >> 4;
    let is_delim_code = code_byte & delim::MASK == delim::TAG;
    if attr_byte & attr::GRAPHICS != 0 {
        if is_delim_code {
            CellKind::IllegalGraphic
        } else {
            CellKind::Graphic {
                fg,
                bg,
                code: code_byte,
            }
        }
    } else if is_delim_code {
        CellKind::Delimiter {
            fg,
            bg,
            flags: code_byte,
        }
    } else {
        CellKind::Alphanumeric {
            fg,
            code: code_byte,
            double_height: attr_byte & attr::DOUBLE_HEIGHT != 0,
            double_width: attr_byte & attr::DOUBLE_WIDTH != 0,
            inverted: attr_byte & attr::INVERT != 0,
        }
    }
}

const fn scale_slice(slice: u8, double_height: bool, h_parity: bool) -> u8 {
    if !double_height {
        return slice;
    }
    let adjusted = if h_parity { slice + 10 } else { slice };
    if adjusted > 0 { (adjusted - 1) / 2 } else { 0 }
}

fn fetch_graphic_slice(
    attr_byte: u8,
    code_byte: u8,
    slice: u8,
    charset: &CharacterRom,
    exram: &impl ExtendedMemory,
) -> u8 {
    if code_byte & 0x80 != 0 {
        exram.read(exram_addr(attr_byte, code_byte, slice))
    } else {
        charset.slice(code_byte | 0x80, slice)
    }
}

fn fetch_alpha_slice(
    attr_byte: u8,
    code_byte: u8,
    slice: u8,
    underline: bool,
    charset: &CharacterRom,
    exram: &impl ExtendedMemory,
) -> u8 {
    if code_byte & 0x80 != 0 {
        exram.read(exram_addr(attr_byte, code_byte, slice))
    } else if slice == 9 && underline {
        0xff
    } else {
        charset.slice(code_byte & 0x7f, slice)
    }
}

/// Expands an 8-pixel glyph row into left and right 8-pixel double-width halves
/// (bit 0 is leftmost in both halves).
const fn split_double_width(byte: u8) -> (u8, u8) {
    let mut left = 0u8;
    let mut right = 0u8;
    let mut i = 0u8;
    while i < 4 {
        if (byte >> i) & 1 != 0 {
            left |= 0b11 << (i * 2);
        }
        if (byte >> (i + 4)) & 1 != 0 {
            right |= 0b11 << (i * 2);
        }
        i += 1;
    }
    (left, right)
}

fn emit_cell(pixels: &mut [u8], pattern: u8, row: &RowState) {
    let incrust = if row.boxed { 0 } else { pixel::INCRUSTATION };
    let blank_rgb = row.conceal || row.boxed;
    for (bit, px) in pixels.iter_mut().enumerate() {
        let colour = if blank_rgb {
            0
        } else if (pattern >> bit) & 1 != 0 {
            row.fg
        } else {
            row.bg
        };
        *px = colour | incrust;
    }
}

/// Maps logical cell coordinates `(x, y)` into the 1,024-byte EF9340 page RAM
/// offset (`0..0x400`). See the crate header for the non-linear layout.
#[must_use]
pub const fn page_addr(x: u8, y: u8) -> usize {
    if y & 0x18 == 0x18 {
        0x318 | ((x as usize & 0x38) << 2) | (x as usize & 0x07)
    } else if x & 0x20 != 0 {
        0x300 | ((y as usize & 0x07) << 5) | (y as usize & 0x18) | (x as usize & 0x07)
    } else {
        ((y as usize & 0x1f) << 5) | (x as usize & 0x1f)
    }
}

/// Packs `(attr, code, slice)` into the 20-bit extended character memory bus
/// address (`ADR0..ADR3` in bits `0..=3`, `B` in `4..=11`, `A` in `12..=19`).
#[must_use]
pub const fn exram_addr(attr_byte: u8, code_byte: u8, slice: u8) -> u32 {
    ((attr_byte as u32) << 12) | ((code_byte as u32) << 4) | (slice as u32 & 0x0f)
}

impl Stateful for Ef934x {
    type Scalars = Registers;
    type Config = ();
    const CHUNK: [u8; 4] = CHUNK;
    const VERSION: u16 = VERSION;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut Registers) {
        *out = self.state;
    }

    fn load_scalars(&mut self, src: &Registers) {
        self.state = *src;
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Registers, _config: &()) -> Result<(), StateError> {
        if s.busy || s.x >= 64 || s.y >= 32 || s.y0 > y0::VALID_MASK || s.blink_prescaler >= 32 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
