// SPDX-License-Identifier: MPL-2.0
//! # Yamaha AICA sound chip (315-6232 / FQ8005)
//!
//! ## Used in
//!
//! - Sega Dreamcast (2 MiB wave RAM, [`WaveRamGeometry::DREAMCAST`])
//! - Sega NAOMI and NAOMI 2 (8 MiB wave RAM, [`WaveRamGeometry::NAOMI`])
//!
//! Part of the Dreamcast (`docs/research/dc/plan.md`) and NAOMI
//! (`docs/research/naomi/plan.md`) plans. [`chip`] joins the sample playback
//! of the slots ([`play`]), their envelopes ([`envelope`]), two-pole low-pass
//! filter ([`filter`]) and oscillators ([`lfo`]), the mixer ([`mixer`]), the
//! effects DSP ([`dsp`]), internal wave/register DMA ([`dma`]), physical wave
//! RAM geometry ([`geometry`]) and the interrupts and timers ([`common`]).
//! The clock ([`clock`]) stands alone. The noise source does not exist yet.
//!
//! ## Overview
//!
//! The AICA has 64 channels ("slots"). Each plays 16-bit PCM, 8-bit PCM or
//! 4-bit ADPCM from wave RAM (2 MiB on Dreamcast, 8 MiB on NAOMI and NAOMI 2),
//! with a loop, a pitch given as an octave and a fraction, an amplitude
//! envelope, a low-pass filter with its own envelope, and a low-frequency
//! oscillator. Slots are mixed to a stereo output and to 16 inputs of a DSP
//! that runs a 128-step program per sample over a ring buffer in sound memory.
//! The output rate is 44 100 Hz. An ARM7DI processor, held in reset by one
//! register bit, runs the sound driver from the same memory. Official \[1],
//! \[5]; NAOMI 8 MiB population single-source \[7]\[8].
//!
//! ## Register map
//!
//! Offsets from the start of the register block. Registers are spaced four
//! bytes apart and 16 bits wide. Official \[5].
//!
//! | Offset | Contents |
//! |---|---|
//! | `0000..=1FFF` | 64 slots of `80` bytes each: see [`slot`] |
//! | `2000..=2047` | DSP output mix: send level and pan for 16 effect outputs and 2 external inputs |
//! | `2800..=2817` | Common: master volume, ring buffer, MIDI, slot monitor |
//! | `2880..=28BF` | DMA, timers, interrupt enable / pending / reset for both processors |
//! | `2C00` | ARM reset and video register |
//! | `2D00..=2D07` | ARM interrupt request level and clear |
//! | `3000..=31FF` | DSP coefficients (128) |
//! | `3200..=32FF` | DSP memory addresses (64) |
//! | `3400..=3BFF` | DSP program (128 steps of four words) |
//! | `4000..=45C7` | DSP work registers: temporary, memory, mix, effect, external |
//!
//! The real-time clock is a separate block of three registers (seconds
//! high, seconds low, write enable): see [`clock`].
//!
//! ## Quirks
//!
//! 1. The key-on bit of a slot does nothing by itself: writing the key-on
//!    execute bit of any slot applies the key-on bits of all slots at
//!    once. Official \[5].
//! 2. Loop start and loop end are counted in samples, whatever the sample
//!    format; the sample address is in bytes. Official \[5].
//! 3. The same interrupt sources feed two independent sets of enable,
//!    pending and reset registers: one for the ARM (with a three-bit
//!    level per source built from three level registers) and one for the
//!    main processor. Sources 7 to 10 share the level of bit 7. Official
//!    \[5].
//! 4. The ARM sees sound memory at address zero (`0000_0000..=007F_FFFF`) and
//!    the register block at `0080_0000` of its own address space. On Dreamcast
//!    the 2 MiB RAM mirrors four times across `0000_0000..=007F_FFFF`; on
//!    NAOMI and NAOMI 2 the full 8 MiB is populated without aliasing.
//!    Official \[5] table 4-8; NAOMI population single-source \[7]\[8].
//! 5. Common register `2800` bit 9 (`MEM8MB`) records software's programmed
//!    memory-size mode independently of the physical board population
//!    ([`WaveRamGeometry`]). Single-source \[7]\[8].
//! 6. The clock counts seconds from the start of 1950 and is written
//!    only after the write-enable register is set. The low half is written
//!    first, because a write to the high half locks the clock again.
//!    Epoch from \[2] (single-source). Access rules official \[5] §4.2.3.
//!
//! ## Known unknowns
//!
//! - U-5250: the ARM's clock rate and its instruction timing as seen
//!   through the chip.
//! - U-5251: what the ARM7DI does here on a data abort or an address
//!   exception (nothing on the board can abort).
//! - U-5252: the exact envelope and filter arithmetic, and the rounding of
//!   the ADPCM decoder.
//! - U-5253: read-back of write-only registers, register `28` bit 6
//!   attenuation bypass, and details of the ARM's interrupt request.
//! - U-5258: memory and effect write timing and DSP state at sample boundaries.
//! - U-5259: internal wave/register DMA transfer duration and bus contention.
//!
//! ## References
//!
//! 1. *AICA (FQ8005) Sound-block User’s Manual*, version 1.00, register
//!    map, overview of registers and DSP timing diagrams.
//! 2. `KallistiOS` at `bc311e9a9c470a6c61df24e86e1465867d629c6d`,
//!    `kernel/arch/dreamcast/hardware/rtc.c:17–77,119–154`.
//! 3. Same revision, `kernel/arch/dreamcast/sound/arm/aica.c:132–160`.
//! 4. ARM Ltd, *ARM7DI Data Sheet* (ARM DDI 0027).
//! 5. Sega, *Dreamcast / Dev.Box System Architecture*, 2 September 1999,
//!    §§4.2.2–3 (memory map and RTC), 8.1.1 (sound functions) and
//!    8.4.5 (AICA registers).
//! 6. Flycast at `6c97987589022eb883dcdc02c02ed69f1c44d247`, under
//!    `core/hw/aica/`:
//!    `sgc_if.cpp:108–117,326–331,488–505,617–684,730–740,890–931,1309–1355,1444–1453`
//!    (filter, bypass and cutoff motion), `dsp.cpp:67–96` (step fields),
//!    `dsp_interp.cpp:33–87,163–187` (memory read timing).
//! 7. MAME at `163c0f30944484b8689670514e2d4e06ffbf1f40`,
//!    `src/mame/sega/naomi.cpp:1306–1309,1573–1579,2994–3024` (NAOMI and
//!    NAOMI 2 8 MiB wave RAM map, ARM7DI address space and AICA wiring).
//! 8. Flycast at `fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc`,
//!    `core/emulator.cpp:502–548` (NAOMI and NAOMI 2 8 MiB sound RAM
//!    population), audited in `docs/research/naomi/README.md` §§1, 3.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod arm_bus;
pub mod arm_play;
pub mod chip;
pub mod clock;
pub mod common;
pub mod dma;
pub mod dsp;
pub mod envelope;
pub mod filter;
pub mod geometry;
pub mod lfo;
pub mod mixer;
pub mod play;
pub mod slot;

pub use arm_bus::{ArmClock, ArmTarget, Side};
pub use arm_play::{
    AicaArmBlock, AicaArmBlockExecutor, AicaArmDecodedOp, AicaArmHost, AicaArmOpClass,
    AicaArmPlayEngine, AicaArmStepResult, AicaPlayConfig, AicaPlayStats, IdleLoopKind,
    IdleLoopMatch, pack_arm_mode,
};
pub use chip::Chip;
pub use clock::Clock;
pub use common::{CommonRegs, Effect, Interrupt};
pub use dma::DmaRequest;
pub use dsp::SoundMemory;
pub use filter::LowPass;
pub use geometry::{WAVE_RAM_APERTURE, WaveRamGeometry};
pub use play::Playback;
pub use slot::{SLOTS, SampleFormat, SlotRegs};

/// Output sample rate in hertz.
pub const SAMPLE_HZ: u32 = 44_100;
/// Dreamcast sound memory size in bytes (2 MiB).
pub const SOUND_RAM_LEN: u32 = WaveRamGeometry::DREAMCAST.bytes();
/// NAOMI and NAOMI 2 sound memory size in bytes (8 MiB).
pub const NAOMI_SOUND_RAM_LEN: u32 = WaveRamGeometry::NAOMI.bytes();
/// Address of the register block in the ARM's own address space.
pub const ARM_REGISTER_BASE: u32 = 0x0080_0000;
