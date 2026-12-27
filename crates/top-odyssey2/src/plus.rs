// SPDX-License-Identifier: MPL-2.0
//! # Philips Videopac+ G7400 and Brandt Jopac JO7400
//!
//! **Used in** the two PAL Videopac+ boards, alongside the 8048 and 8245.
//!
//! ## Overview
//!
//! The Thomson EF9340/EF9341 pair adds a 40-column page and a programmable
//! character store. The pair shares the 8245 video clock. The 8048 has a
//! separate 5.911 MHz oscillator and its own 1 KiB mask ROM on each model.
//! Two colour decoders controlled by an Intel 8243 combine the RGB signals.
//! All board behaviour below is `single-source (MAME)` \[1]–\[5], following
//! the family's reference contract. Hardware verification is open in U-4198 and U-4209.
//!
//! ## Register / port map
//!
//! ```text
//! P1.5 low   MOVX A2 = direction at EF9341, A1 = command, A0 = B
//!   0..3     write data A, data B, command A, command B
//!   4..7     read  data A, data B, status,    zero     (A7..3 ignored)
//! P2.2..0    keyboard row 6: Ret Lock : | ] diaeresis , <  (columns 0..7)
//!                         7: Shift Break Ctrl - - - - Esc
//! P2 + PROG  P4/P5: EF colour bits 7..4/3..0, P6/P7: 8245 bits 7..4/3..0
//! Cart B     high requires EF pin I high to select the 8245
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Independent selects.** Both CPU strobes reach the mailbox, even
//!    in copy mode. A CPU read at A2 low transfers the byte driven by the
//!    other devices into the EF9341. At A2 high a CPU write still triggers
//!    the EF read side effects. Simultaneous reads combine by AND. \[1]
//! 2. **RAM.** The 128-byte CPU RAM stays as it was. In addition to the two
//!    page banks in the pair, a 2 KiB RAM supplies slices of user characters.
//!    From high to low its address lines carry attribute bit 7, slice bit 0,
//!    then a four-bit group and code bits 4..0. For slices 0..7 the group
//!    is code bits 6..5 followed by slice bits 2..1. Slices 8 and 9 use
//!    group 0..3 selected by code bits 6..5. These locations are free since
//!    the first extended code is $A0. \[1]\[2]
//! 3. **Expander.** Both masks start at $FF. The four internal latches
//!    start at zero for the first AND or OR. Even ports drive the high
//!    nibble. The callback wiring and decoder selection in \[1] put the
//!    EF mask on P4/P5 despite the reversed labels in the commentary.
//!    The reference CPU reads the keyboard pins on P2, so a MOVD read
//!    sees $F on the undriven low nibble. \[1]\[3]
//! 4. **Picture.** The EF line starts at half dot 15 of line 5. Outside
//!    its window RGB and I are zero. A set bit for the 8245 hue selects
//!    that chip if I is high or cartridge B is low. Only its output uses
//!    P1.7 luminance. A clear bit for the EF hue drives both EF brightness
//!    and the 8245 CX input, even behind an opaque 8245 pixel. B defaults
//!    low for a raw cartridge and is a board connection, independent of
//!    program bytes. \[1]\[2]\[4]
//! 5. **Timing.** G7400 video runs at twice 8.867 MHz divided by five,
//!    Jopac at 3.5625 MHz. Each pixel lasts half a video clock. The EF
//!    fetches a whole row of pixels at line start, so subsequent changes
//!    to page or character RAM cannot redraw it. Blink advances on field
//!    wrap. \[1]\[2]
//! 6. **Keyboard.** The two extra rows feed the same priority encoder as
//!    the original six. The highest pressed column wins. \[1]
//!
//! ## Known unknowns
//!
//! - U-4198 — physical decode, mask wiring and keyboard verification.
//! - U-4209 — clock phase, scanline fetch timing and 8243 power-on/readback.
//! - U-4206, U-4207, U-4208 — EF transfer timing, glyph ROM and attributes.
//!
//! ## References
//!
//! MAME at `43299ee947b34307404b8c726a19cefd1357d1ad`:
//!
//! 1. `src/mame/philips/odyssey2.cpp:40-52,224-226,253-261` (parts and
//!    initial levels), `:323-363` (mixer), `:373-400,412-432,457-531`
//!    (bus, decoders and RAM), `:707-722` (keys), `:827-881,924-932`
//!    (wiring, clocks and firmware).
//! 2. `src/devices/video/ef9340_1.cpp:62-68,106-114,147-305,310-488`
//!    (line and field events, slice address, pixel pins).
//! 3. `src/devices/machine/i8243.cpp:26-31,88-137` (latches),
//!    `src/devices/cpu/mcs48/mcs48.cpp:608-625` (P2 sample).
//! 4. `src/devices/bus/odyssey2/slot.cpp:140-162,252-268,280-284` (pin B).
//! 5. `src/devices/video/i8244.cpp:432-455` (CX and overlap).

pub use top_ef934x as ef934x;
use top_ef934x::{CharacterRom, DISPLAY_WIDTH, Ef934x, ExtendedMemory, pixel};
use top_state::Pod;

use crate::{
    controls::Keyboard,
    ports::{p1, p2, scan_enabled},
};

/// Additional keyboard contacts, numbered as row × 8 + column.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum PlusKey {
    Return = 48,
    Lock = 49,
    Colon = 50,
    Bar = 51,
    Bracket = 52,
    Diaeresis = 53,
    Comma = 54,
    Less = 55,
    Shift = 56,
    Break = 57,
    Control = 58,
    Escape = 63,
}

/// RGBI sent to the encoder and the independent external collision input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mixed {
    pub colour: u8,
    pub cx: bool,
}

/// The board state outside the two display controllers. The line buffer
/// is latched before a possible mid-line write to either RAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct PlusBoard {
    #[id(1)]
    glyphs: [u8; 2048],
    #[id(2)]
    line: [u8; DISPLAY_WIDTH],
    #[id(3)]
    keys: [u8; 2],
    #[id(4)]
    ef_mask: u8,
    #[id(5)]
    video_mask: u8,
    #[id(6)]
    written: u8,
}

impl Default for PlusBoard {
    fn default() -> Self {
        Self {
            glyphs: [0; 2048],
            line: [0; DISPLAY_WIDTH],
            keys: [0; 2],
            ef_mask: 0xff,
            video_mask: 0xff,
            written: 0,
        }
    }
}

impl PlusBoard {
    /// Reject unwired keys, impossible output levels and non-RGBI pixels.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.keys[1] & 0x78 == 0
            && self.written < 16
            && (4..=7).all(|port| self.driven(port) || self.nibble(port) == 15)
            && self.line.iter().all(|&value| value < 16)
    }

    /// Set one of the additional contacts (note 6).
    pub fn set_key(&mut self, key: PlusKey, pressed: bool) {
        let code = key as u8 - 48;
        let row = &mut self.keys[usize::from(code / 8)];
        let bit = 1 << (code % 8);
        if pressed {
            *row |= bit;
        } else {
            *row &= !bit;
        }
    }

    /// State of a contact before the encoder resolves simultaneous presses.
    #[must_use]
    pub const fn pressed(&self, key: PlusKey) -> bool {
        let code = key as u8 - 48;
        self.keys[(code / 8) as usize] & (1 << (code % 8)) != 0
    }

    /// Additional inputs sharing the base keyboard's encoder.
    #[must_use]
    pub fn port2_pins(&self, port1: u8, port2: u8) -> u8 {
        match port2 & p2::ROW_MASK {
            row @ 6..=7 if scan_enabled(port1) => Keyboard::encode(self.keys[usize::from(row - 6)]),
            _ => 0xff,
        }
    }

    /// Apply the mailbox strobe to the bus value so far (note 1).
    pub fn transfer(
        &mut self,
        chip: &mut Ef934x,
        rom: &CharacterRom,
        port1: u8,
        address: u8,
        data: u8,
    ) -> u8 {
        if port1 & p1::PLUS_VIDEO_N != 0 {
            return data;
        }
        let command = address & 2 != 0;
        let second = address & 1 != 0;
        if address & 4 == 0 {
            chip.write(command, second, data, self);
            data
        } else {
            data & chip.read(command, second, rom, self)
        }
    }

    const fn driven(&self, port: u8) -> bool {
        self.written & (1 << (port & 3)) != 0
    }

    const fn nibble(&self, port: u8) -> u8 {
        let mask = if port & 2 == 0 {
            self.ef_mask
        } else {
            self.video_mask
        };
        if port & 1 == 0 { mask >> 4 } else { mask & 15 }
    }

    /// Internal operand of ANLD and ORLD (note 3).
    #[must_use]
    pub const fn latch(&self, port: u8) -> u8 {
        if self.driven(port) {
            self.nibble(port)
        } else {
            0
        }
    }

    /// Drive one 8243 output, leaving the other three unchanged.
    pub fn drive(&mut self, port: u8, value: u8) {
        let mask = if port & 2 == 0 {
            &mut self.ef_mask
        } else {
            &mut self.video_mask
        };
        let shift = if port & 1 == 0 { 4 } else { 0 };
        *mask = (*mask & !(15 << shift)) | ((value & 15) << shift);
        self.written |= 1 << (port & 3);
    }

    /// Latch the EF pixels on the leading edge of each 8245 scanline.
    pub fn begin_line(&mut self, chip: &mut Ef934x, rom: &CharacterRom, line: u16) {
        if line == 0 {
            chip.tick_frame();
        }
        if let Some(y) = line.checked_sub(5) {
            // The EF only reads the external memory through this callback.
            let mut pixels = [0; DISPLAY_WIDTH];
            chip.render_scanline(y, &mut pixels, rom, self);
            self.line = pixels;
        } else {
            self.line.fill(0);
        }
    }

    /// Mix one active half dot. The 8245 value already includes P1.7.
    #[must_use]
    pub fn mix(&self, half_dot: u16, video: u8, pin_b: bool) -> Mixed {
        let raw = half_dot
            .checked_sub(15)
            .and_then(|x| self.line.as_slice().get(usize::from(x)))
            .copied()
            .unwrap_or(0);
        let hue = raw & pixel::COLOUR_MASK;
        let cx = self.ef_mask & (1 << hue) == 0;
        let opaque = self.video_mask & (1 << (video & 7)) != 0;
        let colour = if opaque && (!pin_b || raw & pixel::INCRUSTATION != 0) {
            video
        } else {
            hue | (u8::from(cx) << 3)
        };
        Mixed { colour, cx }
    }
}

/// Physical glyph RAM index from the EF bus (note 2).
const fn glyph_index(address: u32) -> usize {
    let code = (address >> 4) as usize & 0x7f;
    let slice = address as usize & 15;
    let group = if slice < 8 {
        (code >> 5) * 4 + slice / 2
    } else {
        code >> 5
    };
    let bank = (address >> 19) as usize & 1;
    bank * 1024 + (slice & 1) * 512 + group * 32 + (code & 31)
}

impl ExtendedMemory for PlusBoard {
    fn read(&self, addr: u32) -> u8 {
        self.glyphs[glyph_index(addr)]
    }

    fn write(&mut self, addr: u32, data: u8) {
        self.glyphs[glyph_index(addr)] = data;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ef934x::exram_addr;

    // Single-source (MAME), note 2. Every legal extended slice is distinct.
    #[test]
    fn videopac_plus_glyph_ram_wires_both_banks_and_the_short_rows() {
        let mut used = [false; 2048];
        for attr in [0, 0x80] {
            for code in 0xa0..=0xff {
                for slice in 0..10 {
                    let index = glyph_index(exram_addr(attr, code, slice));
                    assert!(!used[index]);
                    used[index] = true;
                }
            }
        }
        assert_eq!(glyph_index(exram_addr(0, 0xa0, 0)), 0x080);
        assert_eq!(glyph_index(exram_addr(0, 0xa0, 8)), 0x020);
        assert_eq!(glyph_index(exram_addr(0x80, 0xff, 7)), 0x7ff);
        assert_eq!(glyph_index(exram_addr(0x80, 0xff, 9)), 0x67f);
        let mut board = PlusBoard::default();
        board.write(exram_addr(0xff, 0xff, 7), 0x3c);
        assert_eq!(board.read(exram_addr(0x80, 0xff, 7)), 0x3c);
        assert_eq!(board.read(exram_addr(0, 0xff, 7)), 0);
    }

    // Single-source (MAME), notes 3 and 4. Every decoder bit separately.
    #[test]
    fn videopac_plus_decoders_select_hues_and_drive_cx_independently() {
        for hue in 0..8 {
            let mut board = PlusBoard::default();
            board.line[0] = hue | 8;
            let (ef, video) = if hue < 4 { (5, 7) } else { (4, 6) };
            let mask = 15 ^ (1 << (hue % 4));
            board.drive(ef, mask);
            assert_eq!(
                board.mix(15, 11, false),
                Mixed {
                    colour: 11,
                    cx: true
                }
            );
            board.drive(video, mask);
            for input in 0..16 {
                let output = board.mix(15, input, true);
                assert_eq!(
                    output.colour,
                    if input & 7 == hue { hue | 8 } else { input }
                );
            }
            board.drive(ef, 15);
            assert_eq!(
                board.mix(15, hue | 8, false),
                Mixed {
                    colour: hue,
                    cx: false
                }
            );
            assert!(board.is_valid());
        }
    }

    // Single-source (MAME), note 6.
    #[test]
    fn videopac_plus_keyboard_scans_only_wired_contacts() {
        let mut board = PlusBoard::default();
        for (code, key) in (48..=58).chain([63]).zip([
            PlusKey::Return,
            PlusKey::Lock,
            PlusKey::Colon,
            PlusKey::Bar,
            PlusKey::Bracket,
            PlusKey::Diaeresis,
            PlusKey::Comma,
            PlusKey::Less,
            PlusKey::Shift,
            PlusKey::Break,
            PlusKey::Control,
            PlusKey::Escape,
        ]) {
            board.set_key(key, true);
            assert!(board.pressed(key));
            assert!(board.is_valid());
            assert_eq!(board.port2_pins(0xff, code / 8), 0xff);
            assert_eq!(
                board.port2_pins(0xfb, code / 8),
                0x0f | ((7 - code % 8) << 5)
            );
            assert_eq!(board.port2_pins(0xfb, 5), 0xff);
            board.set_key(key, false);
            assert!(!board.pressed(key));
            assert_eq!(board.port2_pins(0xfb, code / 8), 0xff);
        }
        board.keys[1] = 8;
        assert!(!board.is_valid());
    }
}
