// SPDX-License-Identifier: MPL-2.0
//! # Yamaha AICA sound chip
//!
//! Part of the Dreamcast plan (`docs/research/dc/plan.md`). [`chip`] joins the
//! sample playback of the slots ([`play`]), their envelopes ([`envelope`]),
//! two-pole low-pass filter ([`filter`]) and oscillators ([`lfo`]), the mixer
//! ([`mixer`]), the effects DSP ([`dsp`]), and the interrupts and timers
//! ([`common`]). The clock ([`clock`]) stands alone. The noise source does not
//! exist yet.
//!
//! ## Overview
//!
//! The AICA has 64 channels ("slots"). Each plays 16-bit PCM, 8-bit PCM or
//! 4-bit ADPCM from the 2 MiB sound memory, with a loop, a pitch given as
//! an octave and a fraction, an amplitude envelope, a low-pass filter with
//! its own envelope, and a low-frequency oscillator. Slots are mixed to a
//! stereo output and to 16 inputs of a DSP that runs a 128-step program
//! per sample over a ring buffer in sound memory. The output rate is
//! 44 100 Hz. An ARM7DI processor, held in reset by one register bit,
//! runs the sound driver from the same memory. Official \[1], \[5].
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
//! 4. The ARM sees sound memory at address zero and the register block at
//!    `0080_0000` of its own address space. Official \[5] table 4-8.
//! 5. The clock counts seconds from the start of 1950 and is written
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

#![no_std]
#![forbid(unsafe_code)]

pub mod arm_bus;
pub mod chip;
pub mod clock;
pub mod common;
pub mod dsp;
pub mod envelope;
pub mod filter;
pub mod lfo;
pub mod mixer;
pub mod play;
pub mod slot;

pub use arm_bus::{ArmClock, ArmTarget, Side};
pub use chip::Chip;
pub use clock::Clock;
pub use common::{CommonRegs, Effect, Interrupt};
pub use dsp::SoundMemory;
pub use filter::LowPass;
pub use play::Playback;
pub use slot::{SLOTS, SampleFormat, SlotRegs};

/// Output sample rate in hertz.
pub const SAMPLE_HZ: u32 = 44_100;
/// Sound memory size in bytes.
pub const SOUND_RAM_LEN: u32 = 0x0020_0000;
/// Address of the register block in the ARM's own address space.
pub const ARM_REGISTER_BASE: u32 = 0x0080_0000;
