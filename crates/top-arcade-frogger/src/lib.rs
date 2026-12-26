// SPDX-License-Identifier: MPL-2.0
//! Konami Frogger (1981), two Z80s, two 8255As and one AY-3-8910.
//!
//! ## Used in
//! Parent cabinet and Sega licensed sets 1 and 2. Socket identities and
//! evidence qualifications are in docs/research/frogger/README.md.
//!
//! ## Overview
//! One tick is a dot (18.432 MHz / 3). The main CPU runs at half that.
//! The sound CPU and PSG share 14.31818 MHz / 8, accumulated without
//! rounding. Each 384 × 264 frame (2000/33 Hz) has 256 visible dots on
//! lines 16 through 239. RGB is in scan order before cabinet rotation.
//! Mono output is sampled every 128 dots. Official wiring \[1], nominal
//! frequencies and visible extent \[2], model choices U-5800.
//!
//! ## Register / port map
//! Addresses are hex. Unselected reads return FF. Single-source \[2],
//! chip interfaces official \[1]\[4]\[5]\[6].
//! ```text
//! Main memory
//! 0000-3fff R   program             8000-87ff RW work RAM
//! 8800-8fff R   pet watchdog        a800-afff RW 1 KiB tile RAM
//! b000-b7ff RW  object RAM (low 8 address bits)
//! b800-bfff W   D0 latches, decode only A4..2 within this window
//! b808          enable NMI          b80c/b810 flip Y/X
//! b818/b81c     coin meters 1/2
//! c000-ffff RW  A12 sound PPI, A13 cabinet PPI, A2..1 A/B/C/control
//! Sound memory (A15 ignored)
//! 0000-1fff R   program             4000-5fff RW 1 KiB RAM
//! 6000-7fff W   A6..11 filter pairs for A/B/C, low 220 nF, high 47 nF
//! Sound I/O     A6 AY data R/W, otherwise A7 address W
//! AY R14 input  command byte        R15 input divider taps
//! ```
//!
//! ## Behaviour and quirks
//! 1. VBlank at line 240 sets a held NMI if enabled. Disable clears it.
//!    The eighth unserviced blank resets the board. Single-source \[2].
//! 2. Both PPIs may be selected. AND their reads and broadcast writes.
//!    Mode 0 directions A/upper C/B/lower C are D4/3/1/0 (1 input).
//!    Mode set clears output latches. D7 clear changes C bit D3..1 to
//!    D0. Handshake modes are outside this model. Cabinet pins are
//!    active low except raw switch levels (see io.rs). Sound PA supplies
//!    the command, PB3 falling requests INT until acknowledge, PB4 mutes.
//!    Official \[1]\[5], overlap and unmapped levels single-source \[2].
//! 3. AY B7 toggles every 2560 sound clocks. Within a half period B6,
//!    B3, B4 tap bits 11, 10, 8. B5/2/1 float high, B0 low in this
//!    model. Official divider \[1], pin defaults single-source \[2].
//! 4. D0 and D1 cross on sound 0000–07ff and graphics 0800–0fff.
//!    Single-source for the three sets \[2]. Each 2 KiB plane contains
//!    256 MSB-first tiles. The first plane supplies the high pen bit.
//!    Object 00–3f holds 32 scroll/color pairs for the 32 × 32 map.
//!    Swap scroll nibbles before adding V. Color bits 0/2/1 select
//!    PROM A4/3/2. D0..2 red, D3..5 green, D6..7 blue. \[1]\[3]
//! 5. Object 40–5f holds eight sprites. Origin is (X+1, 240 minus
//!    nibble-exchanged Y), one line later for slots 0–2. Byte 1 selects
//!    four consecutive tiles with bits 0–5 and flips X/Y with bits 6/7.
//!    Byte 2 sets color, byte 3 X. First opaque slot wins outside the
//!    17-dot left clip. Pen zero exposes lower layers. Behind tile pen
//!    zero H<128 is blue, otherwise black. Mirror with screen flips.
//!    Offsets and clip single-source \[3].
//!
//! ## Known unknowns
//! - U-5800 reset fan-out, open pins and oscillator phase.
//! - U-5807 video levels, fetch and split timing.
//! - U-5814 analog response and floating sound pins.
//!
//! ## References
//! - \[1] Gremlin/Sega Frogger schematics, pp. 86–87, 89–92.
//!   <https://arcarc.xmission.com/PDF_Arcade_Manuals_and_Schematics/Frogger%20Schematics.pdf>
//! - \[2] MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/galaxian/galaxian.h:32-56,429 and
//!   src/mame/galaxian/galaxian.cpp:762-786,855-926,1142-1185,2416-2429,
//!   2878-2889,5228-5268,7391-7412,7484-7503,7525-7561,8054-8061,
//!   8685-8711,9515-9524,14096-14153,17007-17009.
//! - \[3] Same revision, src/mame/galaxian/galaxian_v.cpp:238-268,
//!   514-535,555-620,959-985,1076-1081,1275-1284.
//! - \[4] Zilog Z80 CPU User Manual UM008011-0816 pp. 5–17.
//! - \[5] Intel Peripheral Design Handbook (1979), 8255A Mode Selection,
//!   Mode 0 and Bit Set/Reset.
//! - \[6] General Instrument AY-3-8910/8912 Data Manual, bus control
//!   and registers 7, 14 and 15.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod audio;
mod bus;
mod io;
mod state;
#[cfg(test)]
mod tests;
mod video;

use alloc::boxed::Box;
pub use io::Inputs;
pub use state::{Config, Latches, Scalars};
use top_ay::AyChip;
use top_state::MemBlock;
use top_z80::Z80;

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 224;
pub const PIXEL_HZ: u32 = 6_144_000;
pub const LINE_TICKS: u64 = 384;
pub const FRAME_TICKS: u64 = LINE_TICKS * 264;
pub const AUDIO_HZ: u32 = 48_000;
const SOUND_NUM: u32 = 3_579_545;
const SOUND_DEN: u32 = PIXEL_HZ * 2;

/// Raw socket order, unused program space filled with FF.
pub struct Regions {
    pub main: Box<[u8]>,
    pub sound: Box<[u8]>,
    pub graphics: Box<[u8]>,
    pub prom: Box<[u8]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionError {
    Main,
    Sound,
    Graphics,
    Prom,
}

pub struct Board {
    config: Config,
    regions: Regions,
    regs: state::Registers,
    cpus: [Z80; 2],
    ay: AyChip,
    work: MemBlock,
    sound_ram: MemBlock,
    tiles: MemBlock,
    objects: MemBlock,
    frame: MemBlock,
    palette: [[u8; 3]; 32],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event<'a> {
    /// Packed RGB triples at the start of vertical blanking.
    Frame(&'a [u8]),
    Mono(i16),
}

impl Board {
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.regs.tick
    }

    #[must_use]
    pub const fn meters(&self) -> [u64; 2] {
        self.regs.meters
    }

    #[must_use]
    pub fn frame_rgb(&self) -> &[u8] {
        self.frame.bytes()
    }

    pub fn set_inputs(&mut self, inputs: Inputs) {
        self.regs.contacts = inputs.contacts();
    }

    fn blank(&mut self) {
        self.regs.watchdog += 1;
        if self.regs.watchdog == 8 {
            self.reset();
        } else if self.regs.enabled && !self.regs.nmi {
            self.regs.nmi = true;
            self.regs.edges += 1;
        }
    }

    /// Advance by dot clocks. At ties scanout precedes main, sound and PCM.
    pub fn advance(&mut self, ticks: u64, mut emit: impl FnMut(u64, Event<'_>)) {
        let end = self.tick().saturating_add(ticks);
        while self.regs.tick < end {
            self.regs.tick += 1;
            let tick = self.regs.tick;
            let pos = tick % FRAME_TICKS;
            if pos == 240 * LINE_TICKS {
                self.blank();
                emit(tick, Event::Frame(self.frame_rgb()));
            }
            if (16 * LINE_TICKS..240 * LINE_TICKS).contains(&pos) && pos % LINE_TICKS < 256 {
                self.dot((pos % LINE_TICKS) as usize, (pos / LINE_TICKS) as usize);
            }
            if tick & 1 == 0 {
                self.clock_cpu(0);
            }
            self.regs.phase += SOUND_NUM;
            if self.regs.phase >= SOUND_DEN {
                self.regs.phase -= SOUND_DEN;
                self.ay.tick_clock(1);
                self.clock_cpu(1);
            }
            if tick % u64::from(PIXEL_HZ / AUDIO_HZ) == 0 {
                emit(tick, Event::Mono(self.mix()));
            }
        }
    }
}
