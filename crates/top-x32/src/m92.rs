// SPDX-License-Identifier: MPL-2.0
//! Live Irem M92 window for the `Mega EverDrive PRO`, physical bank 26.
//!
//! # Used in
//! R-Type Leo MD+FX V27 on 32X. The FPGA file identifies the board.
//!
//! # Overview
//! The guest stages the arcade program in PRO PSRAM, then arms an independent
//! M92 board. The window exchanges guest input, board RAM, pictures and sound
//! commands with that board. Time comes from the MD master timeline.
//!
//! # Register / port map
//! ```text
//! Bank byte offset  Function
//! 00000–3FFFF       Locked picture slot (slot 2 while unlocked)
//! 40000–400FF       Status, frame, sound cursor, effects busy; start on 40080
//! 40100–4017F       Lock a picture slot by word address (3 releases)
//! 40180/2/4         Pause/resume/reset
//! 41000–413FF       Board, DIP, crop and arm (two word writes per long)
//! 44000–47FFF       Load effects source address by reading
//! 48000–487FF       Mirrored 512-word effects buffer
//! 4C000–4C7FF       Encode a board RAM poke in the read address
//! 4E000–4E3FF       512-word sound command ring
//! 50000–5FFFF       Select a board RAM word by reading
//! 60000–67FFF       Latch P1 input by reading
//! 70000–77FFF       Latch P2 input by reading
//! ```
//!
//! # Behaviour and quirks
//! 1. Stage the first $B80000 PSRAM bytes in bus order at arm. Reads fall
//!    through before a successful arm. The configuration latch is shared
//!    by all longs in the write window \[1] (W:35–43,110–119,346–368).
//! 2. First frame is due on the advance after start. Each access can run
//!    at most four frames, 16,666 µs apart. Published and locked slots
//!    are excluded when choosing the next render destination \[1]
//!    (W:66–93,168–176,234–245,261–343).
//! 3. Crop the 320×240 picture to 320×224. Prefer a palette in colour
//!    discovery order, then fixed RGB332 on overflow. Long runs split at
//!    256 pixels and rows never share a run. Packed pairs replace runs
//!    above 35,840 runs \[1] (W:120–176,301–343).
//!
//! # Known unknowns
//! Direct SH-2 writes remain unsupported (U-0262). Bit 8 of the board
//! latch has no established meaning beyond the byte selector in \[1].
//! Console reset resets an armed host and requires fresh init on re-arm.
//! The physical reset sequence is unverified.
//! Physical board timing and pin behaviour have no measurements in \[1].
//!
//! # References
//! 1. [M92 live cartridge spec](../../../docs/specs/m92-live.md),
//!    single-source, pinned cd32x-v1.17. W and H are defined there.

use alloc::{boxed::Box, string::String, vec};

const WIDTH: usize = 320;
const HEIGHT: usize = 224;
const SOURCE_HEIGHT: usize = 240;
/// Number of pixels returned by the live board for each frame.
pub const PICTURE_PIXELS: usize = WIDTH * SOURCE_HEIGHT;
const STAGED_BYTES: usize = 0xb8_0000;
const PERIOD_US: u64 = 16_666;
const RAM_BASE: u32 = 0xe_0000;
const NO_SLOT: usize = 3;
const ARM: u32 = 0x4d39_324b;

/// Live board operations supplied by the embedder. Calls are synchronous and
/// ordered by emulated time. The picture destination is always 320×240 BGR555.
pub trait Host: Send + Sync {
    /// Initialise the selected board with the guest's staged PSRAM bytes.
    ///
    /// # Errors
    /// Returns why the board could not be initialised.
    fn init(&mut self, psram: &[u8], board: u8) -> Result<(), String>;
    fn reset(&mut self);
    fn inputs(&mut self, p1: u16, p2: u16, dip: u32);
    fn frame(&mut self);
    fn poke(&mut self, address: u32, byte: u8);
    fn peek(&mut self, address: u32) -> u8;
    fn sound_command(&mut self) -> Option<u8>;
    ///
    /// # Errors
    /// Returns why the live picture could not be delivered.
    fn picture(&mut self, output: &mut [u16]) -> Result<(), String>;
}

// One cartridge, one board. No dynamic loader or process-global state.
#[derive(Default)]
struct Native {
    board: Option<top_m92::Board>,
    failure: Option<String>,
}

impl Host for Native {
    fn init(&mut self, psram: &[u8], board: u8) -> Result<(), String> {
        self.board = None;
        self.failure = None;
        self.board = Some(top_m92::Board::new(psram, board)?);
        Ok(())
    }

    fn reset(&mut self) {
        self.failure = None;
        if let Some(board) = &mut self.board {
            board.reset();
        }
    }

    fn inputs(&mut self, p1: u16, p2: u16, dip: u32) {
        if let Some(board) = &mut self.board {
            board.inputs(p1, p2, dip);
        }
    }

    fn frame(&mut self) {
        if let Some(board) = &mut self.board {
            self.failure = board.frame().err();
        }
    }

    fn poke(&mut self, address: u32, byte: u8) {
        if let Some(board) = &mut self.board {
            board.poke(address, byte);
        }
    }

    fn peek(&mut self, address: u32) -> u8 {
        self.board.as_ref().map_or(0, |board| board.peek(address))
    }

    fn sound_command(&mut self) -> Option<u8> {
        self.board.as_mut()?.sound_command()
    }

    fn picture(&mut self, output: &mut [u16]) -> Result<(), String> {
        if let Some(reason) = self.failure.take() {
            return Err(reason);
        }
        let board = self.board.as_ref().ok_or("M92 board is not armed")?;
        output.copy_from_slice(board.picture());
        Ok(())
    }
}

pub struct Window {
    host: Box<dyn Host>,
    failure: Option<String>,
    high: u16,
    board: u16,
    version: u16,
    dip: u32,
    first_line: usize,
    armed: bool,
    running: bool,
    paused: bool,
    now: u64,
    due: u64,
    pads: [u16; 2],
    ram_word: u32,
    effects_low: usize,
    effects_busy: u8,
    effects: [u16; 512],
    frame: u16,
    publications: u16,
    front: usize,
    locked: usize,
    next: usize,
    buffers: [Box<[u16]>; 3],
    picture: Box<[u16]>,
    palette_indices: Box<[u8]>,
    sound_cursor: usize,
    sound: [u16; 512],
}

impl Window {
    #[must_use]
    pub fn onboard() -> Self {
        Self::new(Box::<Native>::default())
    }

    #[must_use]
    pub fn new(host: Box<dyn Host>) -> Self {
        Self {
            host,
            failure: None,
            high: 0,
            board: 0,
            version: 0,
            dip: 0,
            first_line: 8,
            armed: false,
            running: false,
            paused: false,
            now: 0,
            due: 0,
            pads: [0; 2],
            ram_word: 0,
            effects_low: 0,
            effects_busy: 0,
            effects: [0; 512],
            frame: 0,
            publications: 0,
            front: NO_SLOT,
            locked: NO_SLOT,
            next: 0,
            buffers: core::array::from_fn(|_| vec![0; 0x2_0000].into_boxed_slice()),
            picture: vec![0; PICTURE_PIXELS].into_boxed_slice(),
            palette_indices: vec![0; 0x8000].into_boxed_slice(),
            sound_cursor: 0,
            sound: [0; 512],
        }
    }

    #[must_use]
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    fn clear_published(&mut self) {
        self.frame = 0;
        self.publications = 0;
        self.front = NO_SLOT;
        self.locked = NO_SLOT;
        self.next = 0;
        self.sound_cursor = 0;
        self.sound.fill(0);
        for buffer in &mut self.buffers {
            buffer.fill(0);
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
        self.running = false;
        self.paused = false;
    }

    pub fn power_reset(&mut self) {
        if self.armed {
            self.host.reset();
        }
        self.disarm();
        self.failure = None;
        self.high = 0;
        self.board = 0;
        self.dip = 0;
        self.first_line = 8;
        self.now = 0;
        self.pads = [0; 2];
        self.ram_word = 0;
        self.effects_low = 0;
        self.effects_busy = 0;
        self.effects.fill(0);
        self.clear_published();
    }

    pub fn advance(&mut self, now: u64) {
        // A cooperative SH turn can arrive with an earlier local edge.
        self.now = self.now.max(now);
        if !self.running || self.paused {
            return;
        }
        for _ in 0..4 {
            if self.due > self.now {
                return;
            }
            self.host.inputs(self.pads[0], self.pads[1], self.dip);
            self.host.frame();
            self.frame = self.frame.wrapping_add(1);
            // Host watchdog, not a hardware limit. Never spin forever on
            // a library that fails to return its end-of-queue sentinel.
            let mut remaining = 65_536;
            while let Some(command) = self.host.sound_command() {
                if remaining == 0 {
                    self.failure = Some("m92 sound queue did not terminate.".into());
                    self.disarm();
                    return;
                }
                remaining -= 1;
                self.sound[self.sound_cursor] =
                    u16::from_be_bytes([self.frame.to_le_bytes()[0], command]);
                self.sound_cursor = (self.sound_cursor + 1) & 511;
            }
            if let Err(error) = self.host.picture(&mut self.picture) {
                self.failure = Some(error);
                self.disarm();
                return;
            }
            let start = self.first_line * WIDTH;
            encode(
                &self.picture[start..start + WIDTH * HEIGHT],
                self.frame,
                &mut self.buffers[self.next],
                &mut self.palette_indices,
            );
            self.front = self.next;
            self.publications = self.publications.wrapping_add(1);
            self.choose_next();
            self.due += PERIOD_US;
        }
        if self.due <= self.now {
            self.due = self.now + PERIOD_US;
        }
    }

    fn choose_next(&mut self) {
        self.next = (0..3)
            .find(|&slot| slot != self.front && slot != self.locked)
            .unwrap();
    }

    /// # Panics
    /// Panics when an arm command arrives and `psram` is shorter than the
    /// $B80000 staged bytes.
    pub fn write(&mut self, offset: u32, word: u16, psram: &[u8]) {
        if !(0x4_1000..=0x4_13fe).contains(&offset) {
            return;
        }
        if offset & 2 == 0 {
            self.high = word;
            return;
        }
        let value = u32::from(self.high) << 16 | u32::from(word);
        match (offset - 0x4_1000) / 4 {
            0 => self.board = u16::try_from(value & 0x1ff).unwrap(),
            1 => self.dip = value & 0xff_ffff,
            2 => self.first_line = value.min(16) as usize,
            0xff => {
                self.disarm();
                if value == ARM {
                    self.arm(psram);
                }
            }
            _ => {}
        }
    }

    fn arm(&mut self, psram: &[u8]) {
        let board = self.board.to_le_bytes()[0];
        let version = match board {
            0 => 0x0209,
            6 => 0x0219,
            _ => {
                self.failure = Some(alloc::format!("Unsupported live M92 board number {board}."));
                return;
            }
        };
        match self.host.init(&psram[..STAGED_BYTES], board) {
            Ok(()) => {
                self.failure = None;
                self.armed = true;
                self.version = version;
                self.clear_published();
            }
            Err(error) => self.failure = Some(error),
        }
    }

    /// # Panics
    /// Panics when an effects load reads past the end of `psram`.
    pub fn read(&mut self, offset: u32, psram: &[u8]) -> Option<u16> {
        if !self.armed {
            return None;
        }
        let word_address = offset / 2;
        match offset {
            0x4_0080 if !self.running => {
                self.running = true;
                self.due = self.now;
            }
            0x4_0100..=0x4_017e => {
                self.locked = (word_address & 3) as usize;
                self.choose_next();
            }
            0x4_0180 if self.running => self.paused = true,
            0x4_0182 if self.running => {
                self.paused = false;
                self.due = self.now;
            }
            0x4_0184 if self.running => {
                self.host.reset();
                self.clear_published();
            }
            0x4_4000..=0x4_5ffe => self.effects_low = (word_address & 0xfff) as usize,
            0x4_6000..=0x4_7ffe => {
                let from = (((word_address & 0x3ff) as usize) << 12 | self.effects_low) * 2;
                for (out, bytes) in self.effects.iter_mut().zip(psram[from..].chunks_exact(2)) {
                    *out = u16::from_be_bytes([bytes[0], bytes[1]]);
                }
                self.effects_busy = 2;
            }
            0x4_c000..=0x4_c7fe => {
                let byte = word_address.to_le_bytes()[0];
                let lane = word_address >> 8 & 3;
                let address = RAM_BASE + 2 * self.ram_word;
                if lane != 2 {
                    self.host.poke(address, byte);
                }
                if lane >= 2 {
                    self.host.poke(address + 1, byte);
                }
            }
            0x5_0000..=0x5_fffe => self.ram_word = word_address & 0x7fff,
            0x6_0000..=0x6_7ffe => self.pads[0] = u16::try_from(word_address & 0xfff).unwrap(),
            0x7_0000..=0x7_7ffe => self.pads[1] = u16::try_from(word_address & 0xfff).unwrap(),
            _ => {}
        }
        if (0x4_0000..=0x4_00fe).contains(&offset) && offset & 0x20 != 0 {
            let busy = u16::from(self.effects_busy != 0);
            self.effects_busy = self.effects_busy.saturating_sub(1);
            return Some(busy);
        }
        if (0x4_0000..=0x4_00fe).contains(&offset) && word_address & 15 == 8 {
            let address = RAM_BASE + 2 * self.ram_word;
            return Some(u16::from_le_bytes([
                self.host.peek(address),
                self.host.peek(address + 1),
            ]));
        }
        self.peek(offset)
    }

    /// # Panics
    /// Never: the published indices fit in 16 bits.
    #[must_use]
    pub fn peek(&self, offset: u32) -> Option<u16> {
        if !self.armed {
            return None;
        }
        let word = (offset / 2) as usize;
        Some(match offset {
            0..=0x3_fffe => self.buffers[self.locked.min(2)][word],
            0x4_0000..=0x4_00fe if offset & 0x20 != 0 => u16::from(self.effects_busy != 0),
            0x4_0000..=0x4_00fe => match word & 15 {
                0 => self.frame,
                1 => u16::try_from(self.front).unwrap(),
                2 => self.publications,
                3 => u16::try_from(self.sound_cursor).unwrap(),
                4 => 0x4d39,
                6 => self.version,
                7 => u16::from(self.running) | 2 | (u16::from(self.paused) << 2),
                8 => return None, // The live RAM read calls the board.
                _ => 0,
            },
            0x4_8000..=0x4_87fe => self.effects[word & 511],
            0x4_e000..=0x4_e3fe => self.sound[word & 511],
            _ => return None,
        })
    }
}

fn colour_index(colour: u16) -> u8 {
    // BGR555 stores red in the low five bits.
    ((colour << 3).to_le_bytes()[0] & 0xe0)
        | ((colour >> 5).to_le_bytes()[0] & 0x1c)
        | ((colour >> 13).to_le_bytes()[0] & 0x03)
}

fn fixed_colour(index: u8) -> u16 {
    let red = u16::from(index >> 5);
    let green = u16::from(index >> 2 & 7);
    let blue = u16::from(index & 3);
    let expand_three = |channel: u16| (channel << 2) | (channel >> 1);
    expand_three(red) | expand_three(green) << 5 | (blue << 3 | blue << 1 | blue >> 1) << 10
}

fn encode(pixels: &[u16], frame: u16, buffer: &mut [u16], indices: &mut [u8]) {
    const LINE_TABLE: usize = 0x200;
    const PAYLOAD: usize = 0x300;
    const PACKED_WORDS: usize = WIDTH * HEIGHT / 2;
    indices.fill(0);
    buffer.fill(0);
    let mut colours = 0;
    for &pixel in pixels {
        let colour = usize::from(pixel & 0x7fff);
        if colour != 0 && indices[colour] == 0 {
            colours += 1;
            if colours == 256 {
                break;
            }
            indices[colour] = u8::try_from(colours).unwrap();
            buffer[colours] = u16::try_from(colour).unwrap();
        }
    }
    let fixed = colours == 256;
    if fixed {
        for (index, colour) in buffer[..256].iter_mut().enumerate() {
            *colour = fixed_colour(u8::try_from(index).unwrap());
        }
    }
    let index = |pixel| {
        if fixed {
            colour_index(pixel)
        } else {
            indices[usize::from(pixel & 0x7fff)]
        }
    };
    let mut end = PAYLOAD;
    let mut packed = false;
    'rows: for (y, line) in pixels.chunks_exact(WIDTH).enumerate() {
        buffer[LINE_TABLE + y] = u16::try_from(end - LINE_TABLE).unwrap();
        let mut start = 0;
        while start < WIDTH {
            if end == PAYLOAD + PACKED_WORDS {
                packed = true;
                break 'rows;
            }
            let colour = index(line[start]);
            let count = 1 + line[start + 1..]
                .iter()
                .take(255)
                .take_while(|&&pixel| index(pixel) == colour)
                .count();
            buffer[end] = u16::from_be_bytes([u8::try_from(count - 1).unwrap(), colour]);
            end += 1;
            start += count;
        }
    }
    if packed {
        end = PAYLOAD + PACKED_WORDS;
        for (word, pair) in buffer[PAYLOAD..end].iter_mut().zip(pixels.chunks_exact(2)) {
            *word = u16::from_be_bytes([index(pair[0]), index(pair[1])]);
        }
        for y in 0..HEIGHT {
            buffer[LINE_TABLE + y] = u16::try_from(PAYLOAD - LINE_TABLE + y * (WIDTH / 2)).unwrap();
        }
    }
    buffer[0x100..0x104].copy_from_slice(&[
        u16::try_from(end - PAYLOAD).unwrap(),
        u16::try_from(colours).unwrap(),
        frame,
        (u16::from(fixed) << 1) | (u16::from(packed) << 2),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_v33_command_reaches_cartridge_ring() {
        let mut staged = vec![0; STAGED_BYTES];
        // FF: reset overlay at program byte 7FFF0. MOV AL,5A / OUT 0,AL / HLT.
        staged[0x13_fff8..0x13_fffc].copy_from_slice(&[0x5a, 0xb0, 0, 0xf4]);
        staged[0x83_fff8..0x83_fffa].copy_from_slice(&[0, 0xe6]);
        let mut window = Window::onboard();
        window.write(0x4_13fc, 0x4d39, &staged);
        window.write(0x4_13fe, 0x324b, &staged);
        window.read(0x4_0080, &staged);
        window.advance(1);
        assert_eq!(window.failure(), None);
        assert_eq!(window.peek(0x4_0000), Some(1));
        assert_eq!(window.peek(0x4_0006), Some(1));
        assert_eq!(window.peek(0x4_e000), Some(0x015a));
        window.advance(16_667);
        assert_eq!(window.peek(0x4_0000), Some(2));
        assert_eq!(window.peek(0x4_0006), Some(1));
    }

    // Single-source W, docs/specs/m92-live.md.
    #[test]
    fn m92_encoder_orders_colours_and_splits_runs_at_lines_and_256_pixels() {
        let mut pixels = vec![0; WIDTH * HEIGHT];
        pixels[0] = 0x7c00;
        pixels[1] = 0x001f;
        let mut buffer = vec![0; 0x2_0000];
        let mut indices = vec![0; 0x8000];
        encode(&pixels, 0xffff, &mut buffer, &mut indices);
        assert_eq!(&buffer[..5], &[0, 0x7c00, 0x001f, 0, 0]);
        assert_eq!(&buffer[0x100..0x104], &[450, 2, 0xffff, 0]);
        assert_eq!(&buffer[0x200..0x203], &[0x100, 0x104, 0x106]);
        assert_eq!(
            &buffer[0x300..0x306],
            &[1, 2, 0xff00, 0x3d00, 0xff00, 0x3f00]
        );
        assert_eq!(buffer[0x300 + 450], 0);
    }

    #[test]
    fn m92_encoder_switches_to_packed_pairs_only_past_the_word_limit() {
        let mut pixels = vec![0; WIDTH * HEIGHT];
        for (pair, row) in pixels.chunks_exact_mut(2).zip(0_u16..) {
            pair.fill(row & 1);
        }
        let mut buffer = vec![0; 0x2_0000];
        let mut indices = vec![0; 0x8000];
        encode(&pixels, 1, &mut buffer, &mut indices);
        assert_eq!(&buffer[0x100..0x104], &[35_840, 1, 1, 0]);
        pixels[0] = 1;
        encode(&pixels, 2, &mut buffer, &mut indices);
        assert_eq!(&buffer[0x100..0x104], &[35_840, 1, 2, 4]);
        assert_eq!(&buffer[0x300..0x303], &[0x0100, 0x0101, 0]);
        assert_eq!(buffer[0x201], 0x1a0);

        // A shorter frame reuses the same slot. Poison reserved words too.
        buffer[0x104..0x200].fill(0xffff);
        buffer[0x2e0..0x300].fill(0xffff);
        pixels.fill(0);
        encode(&pixels, 3, &mut buffer, &mut indices);
        assert_eq!(buffer[0x100], 448);
        for gap in [
            &buffer[0x104..0x200],
            &buffer[0x2e0..0x300],
            &buffer[0x300 + 448..],
        ] {
            assert!(gap.iter().all(|&word| word == 0));
        }
    }

    #[test]
    fn m92_palette_overflow_requantizes_the_whole_frame_in_rgb332() {
        let mut pixels = vec![0; WIDTH * HEIGHT];
        for (colour, pixel) in (1..=256).zip(&mut pixels) {
            *pixel = colour;
        }
        pixels[..4].copy_from_slice(&[0x001f, 0x03e0, 0x7c00, 0x7fff]);
        // Keep 256 distinct non-black colours even after replacing the first four.
        pixels[256..260].copy_from_slice(&[0x101, 0x102, 0x103, 0x104]);
        let mut buffer = vec![0; 0x2_0000];
        let mut indices = vec![0; 0x8000];
        encode(&pixels, 7, &mut buffer, &mut indices);
        assert_eq!(&buffer[0x101..0x104], &[256, 7, 2]);
        assert_eq!(&buffer[0x300..0x304], &[0xe0, 0x1c, 3, 0xff]);
        assert_eq!(buffer[0xe0], 0x001f);
        assert_eq!(buffer[0x1c], 0x03e0);
        assert_eq!(buffer[3], 0x7c00);
        assert_eq!(buffer[0x25], 0x2884);
    }
}
