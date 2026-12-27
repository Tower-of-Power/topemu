// SPDX-License-Identifier: MPL-2.0
//! Tomy Pyūta Jr. TP 2001 (Japan, NTSC), standalone Exact composition.
//!
//! # Overview
//!
//! One TMS9995NL, TMS9918ANL with 16 KiB VRAM and SN76489AN share a
//! nominal 10,738,635 Hz source. On `DomainId::Md` a crystal period is 15
//! ticks, a dot 30, a sound input 45 and CLKOUT 60. A 342 × 262 field
//! lasts 2,688,120 ticks. Ratios are official, board timing single-source
//! per model. The firmware socket is required even with a game. \[1–3\]
//!
//! # Register / port map
//!
//! The family board decodes bytes. 0000–3FFF holds the reset vectors and
//! system ROM. 4000–BFFF selects the fitted ROM board. E000 is VDP data,
//! E002 status/control, E110 reads zero and E200 writes sound. E800,
//! EA00, EC00 and EE00 read pad 1, functions, cursor/colour and pad 2.
//! F000–F0FB and FFFA–FFFF belong to the CPU. External CRU has no known
//! responder. See \[2\] for masks, mirrors and holes (single-source).
//!
//! # Behaviour and quirks
//!
//! 1. Cuts are exclusive. Video and sound edges precede contacts in
//!    insertion order, then the CPU strobe and the next bus grant. The
//!    first CLKOUT samples RESET release at tick 60. READY low selects
//!    no automatic wait. Word halves have independent byte strobes.
//! 2. Grant at the start of CLKOUT, sample and release a video byte eight
//!    quarter dots later (provisional). The VDP owns service deadlines.
//!    INT is observable and stays disconnected from CPU inputs. \[1,4\]
//! 3. Deliver one PSG byte on the first strobe. The board counts 32 more
//!    input edges and samples READY half a CLKOUT before CPU acceptance.
//!    CRU bits occupy two clocks each. The CPU timer keeps running.
//!    The return path is single-source (MiSTer), phase unknown. \[1–3\]
//! 4. Deliver the 192 active lines including horizontal borders and the
//!    time average of the mono PSG on both sides at 48 kHz. Frame zero
//!    is silent. The gain and zero-filled cold RAM are project choices.
//! 5. State paths 0–5 hold board, CPU, VDP, PSG, mixer and input queue.
//!    VRAM is a tracked block on path 2. The launch binds both original
//!    images in socket order, including an explicit empty cartridge. \[5\]
//!
//! # Known unknowns
//!
//! U-5820 through U-5829 cover reset phase, INT, READY, contacts, decode,
//! CPU revision, cold state, expansions, RF response and VDP strobes.
//! No retail compatibility or measured bus timing is assumed.
//!
//! # References
//!
//! 1. `docs/research/pyuta-jr/README.md:44–66,154–254,438–503`, including
//!    TI manuals and pinned board comparisons with confidence by claim.
//! 2. `crates/top-pyuta/src/lib.rs:10–119`, board wiring and evidence.
//! 3. `crates/top-tms9995/src/bus.rs:59–119,196–259`, CLKOUT handshake.
//! 4. `crates/top-vdp/src/ti.rs:85–118`, quarter-dot windows.
//! 5. `docs/research/pyuta-jr/README.md:371–413` and
//!    `docs/research/pyuta-jr/plan.md:102–108,139–165`, assembly contract.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod bus;
mod input;
mod output;
mod run;
mod state;
#[cfg(test)]
mod tests;

pub use input::{Contact, INPUT_CAPACITY, InputError};
pub use output::FieldTarget;
pub use run::{Pyuta, PyutaExt};
pub use state::{Parameters, Scalars};
pub use top_pyuta::{
    Board, Button, CPU_TICKS, Cartridge, DOT_TICKS, FIELD_TICKS, FIRMWARE_LEN, FIRMWARE_SHA1,
    Firmware, Geometry, Inputs, Key, LINE_TICKS, MediaError, PSG_TICKS, Player, Row,
    TICKS_PER_SECOND,
};
pub use top_tms9995::Width;

use top_audio::PsgMixer;
use top_bus::Transaction;
use top_psg::Psg;
use top_pyuta::SOUND;
use top_tms9995::{Config, Tms9995};
use top_vdp::ti::{self, PortTiming, TiVdp};

pub const BEHAVIOUR_EPOCH: u16 = 1;
pub const MACHINE_TAG: [u8; 4] = *b"PYJR";
const CPU: Config = Config {
    through_revision_b: false,
    overflow_interrupt: false,
};
const VIDEO: ti::Config = ti::Config {
    port: PortTiming {
        select_to_sample: 8,
        sample_to_release: 0,
    },
    ..top_pyuta::VIDEO
};
const VIDEO_PATH: [u8; 4] = [2, 0, 0, 0];
const MAX_CUT: u64 = u64::MAX - 2 * FIELD_TICKS;

/// All mutable hardware belongs to this instance. Output buffers are borrowed
/// only for the run that produces them.
pub struct Machine {
    params: Parameters,
    cpu: Tms9995,
    board: Board,
    video: TiVdp,
    sound: Psg,
    mixer: PsgMixer,
    inputs: input::Queue,
    next_clock: u64,
    transaction: Transaction,
}

impl Machine {
    #[must_use]
    pub fn new(firmware: Firmware, cartridge: Option<Cartridge>) -> Self {
        Self {
            params: Parameters::new(&firmware, cartridge.as_ref()),
            cpu: Tms9995::power_on(CPU),
            board: Board::new(firmware, cartridge),
            video: TiVdp::with_block_path(VIDEO, VIDEO_PATH),
            sound: Psg::power_on(SOUND),
            mixer: PsgMixer::SILENT,
            inputs: input::Queue::EMPTY,
            next_clock: CPU_TICKS,
            transaction: Transaction::default(),
        }
    }

    #[must_use]
    pub const fn cpu(&self) -> &Tms9995 {
        &self.cpu
    }

    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    #[must_use]
    pub const fn video(&self) -> &TiVdp {
        &self.video
    }

    #[must_use]
    pub const fn sound(&self) -> &Psg {
        &self.sound
    }

    #[must_use]
    pub const fn transaction(&self) -> &Transaction {
        &self.transaction
    }

    #[must_use]
    pub const fn audio_position(&self) -> u64 {
        self.mixer.index()
    }
}
