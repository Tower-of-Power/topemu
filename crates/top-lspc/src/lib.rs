// SPDX-License-Identifier: MPL-2.0
//! Passive Neo Geo CD video device. The board owns bus decode, graphics RAM
//! arbitration, the zoom image and IRQ routing (LSPC §§1–7, ADR-0016).
#![no_std]
#![forbid(unsafe_code)]

mod raster;
mod render;

#[cfg(test)]
mod tests;

use raster::Raster;
pub use raster::{
    Beam, DOTS, Events, FIELD_CUT_LINE, FIRST_VISIBLE_DOT, FIRST_VISIBLE_LINE, LINE_SAMPLE, LINES,
    V_ADVANCE,
};
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_struct};
use top_time::NgcdTimebase as Grid;

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 224;
pub const SPRITE_BYTES: usize = 0x40_0000;
pub const FIX_BYTES: usize = 0x2_0000;
pub const ZOOM_BYTES: usize = 0x1_0000;
pub const PALETTE_BANK_BYTES: usize = 0x2000;
pub const PATH: [u8; 4] = *b"LSPC";
const VRAM_BYTES: usize = 0x8800 * 2;
const PIXEL_BYTES: usize = 4;
const INDEX_MASK: u16 = 0x0fff;
const BANK: u16 = 0x1000;
const SHADOW: u16 = 0x2000;
const ACTIVE: u16 = 0x4000;

/// Borrowed graphics inputs. CD RAM stores bytes in CPU/upload order.
pub struct Graphics<'a> {
    pub sprites: &'a [u8; SPRITE_BYTES],
    pub fix: &'a [u8; FIX_BYTES],
    pub zoom: &'a [u8; ZOOM_BYTES],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pixel {
    pub bank: bool,
    pub index: u16,
    pub word: u16,
    pub shadow: bool,
}

impl Pixel {
    #[must_use]
    pub const fn rgb5(self) -> [u8; 3] {
        let [hi, lo] = self.word.to_be_bytes();
        [
            ((hi & 15) << 1) | ((hi >> 6) & 1),
            ((lo >> 4) << 1) | ((hi >> 5) & 1),
            ((lo & 15) << 1) | ((hi >> 4) & 1),
        ]
    }

    #[must_use]
    pub const fn dark(self) -> bool {
        self.word & 0x8000 != 0
    }
}

/// Digital result at a beam position. Horizontal reference includes a
/// palette sample. Sync and vertical blank force blank DAC input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Signal {
    Active(Option<Pixel>),
    HorizontalReference(Pixel),
    Blank,
}

/// Borrowed row-major digital aperture. A pixel with no output history is blank.
#[derive(Clone, Copy)]
pub struct Surface<'a>(&'a [u8]);

impl Surface<'_> {
    #[must_use]
    pub fn pixel(self, x: usize, y: usize) -> Option<Pixel> {
        (x < WIDTH && y < HEIGHT)
            .then(|| decode_pixel(&self.0[(y * WIDTH + x) * PIXEL_BYTES..]))
            .flatten()
    }

    pub fn pixels(&self) -> impl ExactSizeIterator<Item = Option<Pixel>> + '_ {
        self.0.chunks_exact(PIXEL_BYTES).map(decode_pixel)
    }

    #[must_use]
    pub fn digest(self) -> u64 {
        top_state::xxh64(0, self.0)
    }
}

fn decode_pixel(bytes: &[u8]) -> Option<Pixel> {
    let tag = read_word(bytes, 0);
    (tag & ACTIVE != 0).then(|| Pixel {
        bank: tag & BANK != 0,
        index: tag & INDEX_MASK,
        word: read_word(bytes, 2),
        shadow: tag & SHADOW != 0,
    })
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independently wired latches.
pub struct Scalars {
    raster: Raster,
    address: u16,
    modulo: u16,
    last_address: Option<u64>,
    last_write: Option<u64>,
    bank: bool,
    shadow: bool,
    video_enabled: bool,
    sprite_disabled: bool,
    fix_disabled: bool,
    selected: bool,
}

pod_struct!(Scalars {
    1 => raster: Raster, 2 => address: u16, 3 => modulo: u16, 4 => last_address: Option<u64>,
    5 => last_write: Option<u64>, 6 => bank: bool, 7 => shadow: bool,
    8 => video_enabled: bool, 9 => sprite_disabled: bool, 10 => fix_disabled: bool,
    11 => selected: bool,
});

impl Scalars {
    const fn timer_deadline_on_grid(&self) -> bool {
        self.raster.expiry == u64::MAX || self.raster.expiry % Grid::DOT == 0
    }

    #[must_use]
    pub fn valid_at(self, cut: u64) -> bool {
        self.raster.expiry >= cut
            && self.timer_deadline_on_grid()
            && self.last_address.is_none_or(|at| at < cut)
            && self.last_write.is_none_or(|at| at < cut)
    }
}

pub struct Lspc {
    state: Scalars,
    vram: MemBlock,
    palette: MemBlock,
    prepared: MemBlock,
    picture: MemBlock,
}

impl Default for Lspc {
    fn default() -> Self {
        Self::new()
    }
}

impl Lspc {
    #[must_use]
    pub fn new() -> Self {
        let block = |key, len| MemBlock::new(MemId { path: PATH, key }, MemClass::Volatile, len);
        Self {
            state: reset_scalars(0),
            vram: block(1, VRAM_BYTES),
            palette: block(2, 2 * PALETTE_BANK_BYTES),
            prepared: block(3, 2 * WIDTH * 2),
            picture: block(4, WIDTH * HEIGHT * PIXEL_BYTES),
        }
    }

    /// Reset the controls and discard in-flight prepared lines.
    /// The published picture and VRAM/palette storage survive warm reset.
    ///
    /// # Panics
    /// If the internal line-buffer layout violates its fixed geometry.
    pub fn reset(&mut self, at: u64) {
        self.state = reset_scalars(at);
        assert!(self.prepared.fill(0, self.prepared.len(), 0));
    }

    #[must_use]
    pub const fn scalars(&self) -> Scalars {
        self.state
    }

    #[must_use]
    pub fn surface(&self) -> Surface<'_> {
        Surface(self.picture.bytes())
    }

    /// Combines the independent sync/blank flags with the digital output.
    /// The aperture is line-sampled, so active positions refer to the
    /// retained picture. The horizontal reference uses the current palette.
    #[must_use]
    pub fn signal(&self, at: u64) -> (Beam, Signal) {
        let beam = Beam::at(at);
        let x = beam.h.checked_sub(FIRST_VISIBLE_DOT);
        let y = beam.line.checked_sub(FIRST_VISIBLE_LINE);
        let signal = if beam.vblank || beam.vsync || beam.hsync {
            Signal::Blank
        } else if let (Some(x), Some(y)) = (x, y)
            && x < WIDTH
            && y < HEIGHT
        {
            Signal::Active(self.surface().pixel(x, y))
        } else {
            Signal::HorizontalReference(Pixel {
                bank: self.state.bank,
                index: 0,
                word: read_word(self.palette.bytes(), self.bank_offset()),
                shadow: self.state.shadow,
            })
        };
        (beam, signal)
    }

    pub fn set_shadow(&mut self, shadow: bool) {
        self.state.shadow = shadow;
    }

    pub fn select_bank(&mut self, bank: bool) {
        self.state.bank = bank;
    }

    #[must_use]
    pub const fn bank(&self) -> bool {
        self.state.bank
    }

    pub fn enable_video(&mut self, enabled: bool) {
        self.state.video_enabled = enabled;
    }

    pub fn disable_sprites(&mut self, disabled: bool) {
        self.state.sprite_disabled = disabled;
    }

    pub fn disable_fix(&mut self, disabled: bool) {
        self.state.fix_disabled = disabled;
    }

    #[must_use]
    pub fn palette_bytes(&self) -> &[u8] {
        self.palette.bytes()
    }

    /// Selects the write lane by the parity of the addressed word.
    ///
    /// # Panics
    /// If the internal palette layout violates its fixed geometry.
    pub fn palette_byte_write(&mut self, aperture_offset: usize, value: u8) {
        let word = aperture_offset & (PALETTE_BANK_BYTES - 2);
        let lane = (word >> 1) & 1;
        assert!(self.palette.set(self.bank_offset() + word + lane, value));
    }

    /// Full-word write through the selected CPU aperture.
    pub fn palette_word_write(&mut self, aperture_offset: usize, value: u16) {
        self.palette_dma_write(
            self.bank_offset() + (aperture_offset & (PALETTE_BANK_BYTES - 2)),
            value,
        );
    }

    /// Full-word write to a bank-qualified byte offset latched by the board DMA.
    ///
    /// # Panics
    /// If the internal palette layout violates its fixed geometry.
    pub fn palette_dma_write(&mut self, bank_offset: usize, value: u16) {
        assert!(
            self.palette
                .set16(bank_offset & (2 * PALETTE_BANK_BYTES - 2), value)
        );
    }

    const fn bank_offset(&self) -> usize {
        (self.state.bank as usize) * PALETTE_BANK_BYTES
    }

    #[must_use]
    pub fn port_read(&self, port: usize, at: u64) -> u16 {
        match port & 6 {
            4 => self.state.modulo,
            6 => self.state.raster.mode_read(at),
            _ => self.vram_word(usize::from(self.state.address)),
        }
    }

    /// Reports whether a word-equivalent strobe needs the immediate VRAM
    /// hypothesis. Ignored byte lanes should be filtered by the board.
    #[must_use]
    pub fn needs_immediate_vram(&self, port: usize, write: bool, value: u16, at: u64) -> bool {
        let within = |last: Option<u64>, cycles: u64| {
            last.is_some_and(|last| at.saturating_sub(last) < cycles * 2 * Grid::MASTER)
        };
        match (write, port) {
            (false, 0 | 2 | 8 | 10) => within(self.state.last_address, 16),
            (true, 0) => {
                let crossing = (value ^ self.state.address) & 0x8000 != 0;
                within(self.state.last_write, if crossing { 16 } else { 12 })
            }
            (true, 2) => within(self.state.last_write, 12),
            _ => false,
        }
    }

    /// Applies a word-equivalent strobe and returns the board IRQ clear mask.
    ///
    /// # Panics
    /// If the internal VRAM layout violates its fixed geometry.
    pub fn port_write(&mut self, port: usize, value: u16, at: u64) -> u16 {
        match port {
            0 => {
                self.state.address = value;
                self.state.last_address = Some(at);
            }
            2 => {
                let addr = self.state.address;
                if usize::from(addr) < VRAM_BYTES / 2 {
                    assert!(self.vram.set16w(usize::from(addr), value));
                }
                self.state.address =
                    (addr & 0x8000) | (addr.wrapping_add(self.state.modulo) & 0x7fff);
                if self.state.address != addr {
                    self.state.last_address = Some(at);
                }
                self.state.last_write = Some(at);
            }
            4 => self.state.modulo = value,
            6 => self.state.raster.mode_write(at, value),
            8 => self.state.raster.timer_high(value),
            10 => self.state.raster.timer_low(at, value),
            12 => return value,
            _ => {}
        }
        0
    }

    #[must_use]
    pub const fn timer_deadline(&self) -> u64 {
        self.state.raster.expiry
    }

    #[must_use]
    pub fn next(&self, from: u64) -> u64 {
        self.state.raster.next(from, self.state.video_enabled)
    }

    pub fn service(&mut self, at: u64, graphics: &Graphics<'_>) -> Events {
        self.service_with_scopes(at, graphics, || (), || ())
    }

    /// Bracket raster events and scanline production at their due edges.
    pub fn service_with_scopes<T, R>(
        &mut self,
        at: u64,
        graphics: &Graphics<'_>,
        timing_scope: impl FnOnce() -> T,
        render_scope: impl FnOnce() -> R,
    ) -> Events {
        let events = self.state.raster.service(at, timing_scope);
        if self.state.video_enabled && at % Grid::LINE == LINE_SAMPLE {
            let _scope = render_scope();
            self.render_slot(raster::line(at), graphics);
        }
        events
    }

    fn vram_word(&self, index: usize) -> u16 {
        if index < VRAM_BYTES / 2 {
            read_word(self.vram.bytes(), index * 2)
        } else {
            0xffff
        }
    }
}

fn reset_scalars(at: u64) -> Scalars {
    Scalars {
        raster: Raster::new(at),
        address: 0,
        modulo: 0,
        last_address: None,
        last_write: None,
        bank: false,
        shadow: false,
        video_enabled: false,
        sprite_disabled: false,
        fix_disabled: false,
        selected: false,
    }
}

fn read_word(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

impl Stateful for Lspc {
    type Scalars = Scalars;
    type Config = ();
    const CHUNK: [u8; 4] = *b"LSPC";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Scalars) {
        self.state = *src;
    }
    fn validate(s: &Scalars, (): &()) -> Result<(), StateError> {
        if s.timer_deadline_on_grid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for block in [&self.vram, &self.palette, &self.prepared, &self.picture] {
            f(block);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        for block in [
            &mut self.vram,
            &mut self.palette,
            &mut self.prepared,
            &mut self.picture,
        ] {
            f(block);
        }
    }

    fn validate_block_wire(
        &self,
        id: MemId,
        wire: &[u8],
        _: &Scalars,
        _: top_time::Time,
    ) -> Result<(), StateError> {
        let valid = match id.key {
            3 => wire.chunks_exact(2).all(|word| {
                let index = read_word(word, 0);
                index == 0 || index < (BANK << 1) && index & 15 != 0
            }),
            4 => wire.chunks_exact(PIXEL_BYTES).all(|pixel| {
                let tag = read_word(pixel, 0);
                tag & 0xc000 == ACTIVE || pixel == [0; PIXEL_BYTES]
            }),
            _ => true,
        };
        if valid {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
