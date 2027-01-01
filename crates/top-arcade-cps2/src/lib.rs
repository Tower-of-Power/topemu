// SPDX-License-Identifier: MPL-2.0
//! Capcom CP System II (DL-1625, CPS-A/B-21 and DL-1425).
//!
//! ## Used in
//! Production two-board cabinets with digital JAMMA and kick harnesses.
//!
//! ## Overview
//! The 240 MHz rational grid puts the 16 MHz 68000, 8 MHz Z80 and dot,
//! 30 MHz DSP16A machine cycle and 48 kHz host samples on integer edges.
//! The picture is 384 × 224 before cabinet rotation. A complete raster
//! takes 512 × 262 dots. See the audio and video modules for the pin maps.
//!
//! ## Register / port map
//! ```text
//! 000000..3fffff R   program          400000..0b RW OBJ control
//! 618000..619fff RW  shared A (low)   700000..701fff W selected OBJ
//! 708000..70ffff RW  other OBJ ×4     800100..7f    A/B aliases
//! 804000/10/20   R   players/aux/system including EEPROM DO on D0
//! 804030         R   volume pins      8040e0 W      OBJ select D0
//! 804040         W   DI/SK/CS D12..14, locks D4..7, Z80 run D3, meters D0/1
//! 804100..7f         CPS-A/B          900000..92ffff RW graphics
//! ff0000..ffffff RW  work             fffff2..ffffff CPU-space IACK only
//! fffff0..fffffb RW  Phoenix only, second decode of 400000..40000b
//! ```
//!
//! ## Behaviour and quirks
//! 1. Scanout, EEPROM deadlines and DSP edges precede the CPUs. Sample
//!    interrupt lines, then commit main and sound transfers in that order.
//!    Hold each grant across exclusive cuts. Model \[1,2].
//! 2. Level 2 at line 240 and delayed level 4 combine as level 6. An
//!    autovector cycle clears both. Data reads leave them alone. Single-source \[1].
//! 3. P2 action six replaces coin 3. Separate byte strobes leave the
//!    opposite lane unchanged. Cross-checked \[3]. Only the ×16 EEPROM
//!    array is durable, with programming times supplied by the fitted part.
//! 4. Use erased reads for unassigned addresses and zero volatile RAM at
//!    power-on. Require explicit selection even for synthetic media \[2].
//! 5. On the documented digital Phoenix stack, the already-plain program
//!    drives both instruction and data cycles. Six words near the top of
//!    work RAM select the same OBJ latches as 400000. Neither neighbouring
//!    RAM nor CPU-space acknowledgements are remapped. Single-source \[4].
//! 6. A protected program reaches the processor deciphered in program space
//!    and as stored in data space. See the cipher module.
//!
//! ## Known unknowns
//! U-5640 timing and waits, U-5641 holes and reset levels, U-5642 EEPROM
//! sites and timing, U-5643 cipher watchdog, U-5650 raster phase, U-5651
//! OBJ arbitration, U-5652 colour, U-5660 sound handshakes, U-5661 output
//! gain, U-5670 special panels, U-5671 link and adapter RAM (absent on this
//! configuration).
//!
//! ## References
//! - \[1] docs/research/cps2/README.md:61-159, MAME
//!   ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps2.cpp:129-145,1339-1371,1809-1855,
//!   cps1.cpp:368-420,444-477,683-692 and cps1.h:39-47.
//! - \[2] docs/research/cps2/plan.md:85-174 and README.md:40-59,465-505.
//! - \[3] README.md:161-188, same MAME revision, cps2.cpp:1134-1202,
//!   1422-1476,1572-1654,1694-1706 and JTCORES
//!   559abcd0394fe5dc089321dde3a4717b1f26e77c, jtcps2_main.v:240-281.
//! - \[4] Same MAME revision, src/mame/capcom/cps2.cpp:1378-1403,1867-1872,
//!   11050-11059,12865,12904. Cycle kinds in crates/top-m68000/src/engine.rs:329-369.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

mod audio;
mod bus;
mod cipher;
mod input;
mod media;
mod state;
mod video;

pub use cipher::KEY_LEN;
pub use input::{Inputs, Outputs, Pad, Panel};
pub use media::{DEVICE_LEN, DEVICE_SHA1, Profile, RegionError, Regions};
pub use state::{Config, Registers, Scalars};
pub use top_eeprom_93c46::Timing as EepromTiming;
pub use video::{HEIGHT, WIDTH};

use top_bus::{CycleKind, Size};
use top_dsp16::{Dsp16, Fault};
use top_eeprom_93c46::Eeprom93c46;
use top_m68000::M68000;
use top_qsound::QSound;
use top_state::MemBlock;
use top_z80::Z80;

pub const MASTER_HZ: u32 = 240_000_000;
pub const AUDIO_HZ: u32 = 48_000;
pub const LINE_TICKS: u64 = 512 * DOT_TICKS;
pub const FRAME_TICKS: u64 = 262 * LINE_TICKS;
const MAIN_TICKS: u64 = 15;
const DOT_TICKS: u64 = 30;
const DSP_TICKS: u64 = 8;
const AUDIO_TICKS: u64 = 5000;
const INT_TICKS: u64 = 960_000;
const VOLUME_TICKS: u64 = 24_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Bus {
        sound: bool,
        kind: CycleKind,
        address: u32,
        size: Size,
        clocks: u32,
        wait_clocks: u32,
        data: u32,
    },
    VBlank,
    Raster,
    SoundIrq,
    Ready,
    Sample {
        address: u32,
        value: u8,
    },
    Dac([i16; 2]),
    Audio([i16; 2]),
    DspFault(Fault),
}

pub struct Board {
    config: Config,
    media: media::Media,
    regs: Registers,
    main: M68000,
    z80: Z80,
    dsp: Dsp16,
    qsound: QSound,
    eeprom: Eeprom93c46,
    work: MemBlock,
    shared: MemBlock,
    private: MemBlock,
    video: video::Video,
}

fn dot_at(tick: u64) -> u16 {
    u16::try_from(tick % LINE_TICKS / DOT_TICKS).unwrap_or_default()
}

impl Board {
    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.regs.tick
    }

    #[must_use]
    pub const fn outputs(&self) -> Outputs {
        self.regs.outputs
    }

    #[must_use]
    pub const fn inputs(&self) -> Inputs {
        self.regs.inputs
    }

    #[must_use]
    pub fn nvram(&self) -> &[u8] {
        self.eeprom.bytes()
    }

    #[must_use]
    pub fn frame_rgb(&self) -> &[u8] {
        self.video.frame.bytes()
    }

    #[must_use]
    pub const fn dsp_stopped(&self) -> bool {
        self.regs.dsp_stopped
    }

    pub fn set_inputs(&mut self, inputs: Inputs) {
        self.regs.inputs = inputs.connected(self.config.panel);
    }

    fn raster(&mut self, emit: &mut impl FnMut(u64, Event)) {
        let tick = self.tick();
        let x = usize::from(dot_at(tick));
        let y = usize::try_from(tick % FRAME_TICKS / LINE_TICKS).unwrap_or_default();
        let raster = self.video.dot(&self.media.graphics, x, y);
        if x == 0 && y == 240 {
            emit(tick, Event::VBlank);
        }
        if raster {
            emit(tick, Event::Raster);
        }
        if tick != 0 && tick % INT_TICKS == 0 {
            self.regs.sound_irq = true;
            emit(tick, Event::SoundIrq);
        }
        if tick != 0 && tick % VOLUME_TICKS == 0 {
            self.regs.outputs.adjust(self.regs.inputs);
        }
    }

    /// Run for `ticks` on the board grid. Event times are absolute.
    /// The target is exclusive and saturates at the last representable cut.
    pub fn advance(&mut self, ticks: u64, mut emit: impl FnMut(u64, Event)) {
        let end = self.tick().saturating_add(ticks);
        let next = |step| self.tick().div_ceil(step).saturating_mul(step);
        let mut main = next(MAIN_TICKS);
        let mut dsp = next(DSP_TICKS);
        let mut audio = next(AUDIO_TICKS);
        loop {
            let busy = self
                .eeprom
                .busy_until()
                .unwrap_or(u64::MAX)
                .max(self.tick());
            let tick = main.min(dsp).min(audio).min(busy);
            if tick >= end {
                break;
            }
            self.regs.tick = tick;
            if tick == busy {
                self.eeprom.advance(tick);
            }
            if tick % DOT_TICKS == 0 {
                self.raster(&mut emit);
            }
            if tick == dsp {
                self.clock_dsp(&mut emit);
                dsp = dsp.saturating_add(DSP_TICKS);
            }
            if tick == audio {
                emit(
                    tick,
                    Event::Audio(self.regs.outputs.gain(self.qsound.samples())),
                );
                audio = audio.saturating_add(AUDIO_TICKS);
            }
            if tick == main {
                self.cpu_edges(&mut emit);
                main = main.saturating_add(MAIN_TICKS);
            }
        }
        self.regs.tick = end;
    }
}

#[cfg(test)]
mod tests;
