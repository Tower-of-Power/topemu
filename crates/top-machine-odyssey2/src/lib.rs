// SPDX-License-Identifier: MPL-2.0
//! Magnavox Odyssey², Philips Videopac G7000 and C52, Brazilian
//! Philips Odyssey, Videopac+ G7400 and Brandt Jopac JO7400.
//!
//! **Used in** the boards of [`ConsoleModel`].
//!
//! ## Overview
//!
//! [`Machine`] wires an 8048 ([`top_mcs48`]) to an 8244 or 8245
//! ([`top_i8244`]) through the board units of [`top_odyssey2`]. Base models
//! use one crystal. Videopac+ boards use two. Time is counted in ticks
//! of the family grid (ADR-0048), from power-on.
//!
//! ## Behaviour
//!
//! 1. **Order inside a machine cycle.** The processor drives. Before each
//!    access the video chip runs to the position of that access in the
//!    cycle, and at the end of the cycle it runs to the end. The positions
//!    are those of the processor's manual (`top-mcs48` note 13): the pins
//!    are sampled after two states, `MOVX` acts at the end of its strobe,
//!    and port changes come at their state. A state is 12 ticks on NTSC and
//!    18 on base PAL boards. A `MOVX` strobe that ends on the tick of the
//!    pin sample comes first, so the pins show its effect. A half dot
//!    that starts on the tick of an access is drawn first (U-4191).
//! 2. **Undriven lines.** T0 is low without The Voice (`top-odyssey2`
//!    note 11). An external read that nothing answers gives `$FF`.
//! 3. **Luminance.** Port 1 b7 low makes every 8244 or 8245 colour bright
//!    from the half dot after the change (`top-odyssey2` note 7).
//! 4. **RESET.** The key resets the processor only. The video chip, the RAM
//!    and the bank latch keep their contents. Because port 1 returns high,
//!    reset also releases the C7010 chess module's `/RESET` line while
//!    keeping its latches and 2 KiB RAM.
//! 5. **Power-on.** Both RAMs and the video chip start at zero, so that a
//!    run is reproducible.
//!
//! 6. **Kernel and state.** [`Odyssey2`] runs the machine on the kernel. The
//!    processor runs whole machine cycles, so a cut is the first cycle start
//!    at or after the tick the host asks for. Both cycles of an instruction
//!    can be cut apart. The unit paths are those of ADR-0048 section 3 and
//!    the layouts are registered in `schemas/odyssey2.lock` and
//!    `schemas/shared.lock`. The port levels on the board, the position of
//!    the video chip in time and the last output levels follow from the
//!    chips and are not saved.
//! 7. **Picture.** One native code per half dot, blanking included: the tag
//!    of `SourceId::I8244` and either the colour index (b0 red, b1 green, b2
//!    blue, b3 bright) or `PixelCode::SOURCE_BLANK`. The unit is a half dot
//!    because a sprite can be shifted by half a dot and an NTSC line has an
//!    odd number of them. A line has 455 codes with an 8244 and 456 with an
//!    8245. The index is what reaches the colour encoder, with the
//!    luminance line of note 3; it is not a host colour. A field runs from
//!    the line after the last picture line to the same line of the next one.
//!    That boundary is inside vertical blank, so rounding it up to a machine
//!    cycle never divides a picture. Up to 19 blank codes of that line then
//!    close a field instead of opening the next.
//! 8. **Sound.** The chip's level is held and averaged over each interval of
//!    the 48 kHz grid that starts at power-on, by the mixer of
//!    [`top_audio::a2600`]. A volume step is 1,024 (U-4204). The stream is
//!    unipolar and the host removes the offset. The open interval is saved.
//! 9. **The Voice.** [`CartridgePort`] decides at power-on whether the
//!    module is there; a cartridge then sits in the module and gets the
//!    program bus and the bank lines of port 1, but no data access, so its
//!    bank latch and data window do not work (reference, `top-odyssey2`
//!    note 11). The speech processor makes 10,000 samples a second from its
//!    own crystal. Sample n is made n periods after power-on, on the next
//!    whole tick, before anything else on that tick; its position therefore
//!    follows from the time and is not saved. A converter step is 64, added
//!    to the chip's level with converter zero at 8,192 (U-4196). RESET does
//!    not reach the module. Its state, its ROMs and its wiring are in a
//!    state only when the module is there.
//!
//!    A cartridge's optional serial ROM is a separate medium in the launch
//!    identity. Only the module can read it, on the speech bus at `$8000`.
//!
//! 10. **C7010 chess module.** [`Cartridge::chess`] attaches a 2 KiB console
//!     ROM (`Board::Standard`) together with an 8 KiB ROM for the module's
//!     NSC800 processor (`top-z80`, CMOS mode, 4.433619 MHz T-state clock)
//!     and 2 KiB of static RAM. T-state edge `n` occurs `n` clock periods
//!     after power-on on the next whole tick; its position follows from the
//!     time grid. Port 1 b1 low holds the NSC800 in reset, and with port 1
//!     b0 and b4 low the two 8-bit latches bridge console `MOVX` accesses
//!     and NSC800 I/O ports (`top-odyssey2` note 12, U-4197). The module's
//!     state, processor and 2 KiB RAM join a state file only when the
//!     cartridge carries the module. The module is not intended to be
//!     combined with The Voice (behind The Voice its external reads and
//!     writes are unreachable, matching `data_offset` and `bank_latch`).
//! 11. **Videopac+.** [`Machine::new_plus`] adds the EF9340/EF9341 and
//!     8243 wiring of [`top_odyssey2::plus`] (single-source \[3]). The
//!     board combines RGBI and supplies CX after each 8245 half dot,
//!     before a coincident CPU strobe. The two grids use whole ticks per
//!     oscillator period and half dot, with no rounding at CPU cuts.
//!     The next video event is the first half-dot multiple at or after
//!     the cut. The EF line is saved because page RAM can change after
//!     its fetch. Board and chip paths are `[6,0,0,0]` and `[6,1,0,0]`.
//!
//! ## Known unknowns
//!
//! - U-4191 — latency of a video register write.
//! - U-4196 — crystal, ROM map and mix level of The Voice.
//! - U-4197 — C7010 chess module: schematic confirmation of clock, map,
//!   latches and handshake.
//! - U-4203 — sample point of T1 and length of interrupt entry.
//! - U-4204 — level and coupling of the sound output.
//! - U-4198, U-4209 — Videopac+ wiring, clock phase and line timing.
//!
//! ## References
//!
//! 1. `docs/adr/0048-odyssey2-family.md`, sections 2 to 5.
//! 2. The specifications of the three crates named above, with their
//!    citations.
//! 3. MAME at `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    `src/mame/philips/odyssey2.cpp:323-363,457-531,827-881` (Videopac+).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod chess;
pub mod debug;
mod machine;
mod output;
mod plus;
mod run;
mod state;
mod voice;

#[cfg(test)]
mod chess_tests;
#[cfg(test)]
mod debug_tests;
#[cfg(test)]
mod plus_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod voice_tests;

pub use machine::{Cartridge, Firmware, LaunchError, Machine, Sink, SpeechRomLength};
pub use output::FieldTarget;
pub use run::{Odyssey2, Odyssey2Ext};
pub use state::{Parameters, Scalars};
/// The video and sound chip, for a debugger that reads its registers.
pub use top_i8244 as video;
pub use top_i8244::{CHARACTER_ROM_LEN, CharacterRom, HBLANK_START, LAST_PICTURE_LINE};
/// The processor, for a debugger that reads its registers.
pub use top_mcs48 as cpu;
pub use top_odyssey2::{
    FIRMWARE_LEN, MACHINE_TAG,
    cartridge::Board,
    chess::{
        CHESS_CLOCK_HZ, CHESS_CONSOLE_ROM_LEN, CHESS_CONSOLE_ROM_SHA1, CHESS_RAM_LEN,
        CHESS_ROM_LEN, CHESS_ROM_SHA1, ChessBoard,
    },
    controls::{Key, stick},
    plus::{PlusBoard, PlusKey, ef934x},
    profile::{
        CHARACTER_ROM_SHA1, ConsoleModel, Firmware as FirmwareIdentity, Model, PlusModel,
        VideoStandard,
    },
    voice::{
        CARTRIDGE_SPEECH_LEN, CARTRIDGE_SPEECH_MAX_LEN, VOICE_INTERNAL_LEN, VOICE_INTERNAL_SHA1,
        VOICE_ROM_LEN, VOICE_ROM_SHA1, VoiceBoard,
    },
};
pub use top_z80::Z80;
pub use voice::{CartridgePort, VoiceModule};

/// First behaviour profile of the board (ADR-0048 section 3).
pub const BEHAVIOUR_EPOCH: u16 = 1;
