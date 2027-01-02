// SPDX-License-Identifier: MPL-2.0
//! # Sound subsystem: geometry-aware AICA + ARM7DI pair
//!
//! ## Overview
//!
//! [`Sound`] composes the Yamaha AICA (`top_aica::Chip`) with its embedded
//! ARM7DI sound processor (`top_arm::armv3::Arm60` configured via
//! `top_arm::arm7di::aica`). Unlike Dreamcast's fixed 2 MiB wiring, every
//! host, ARM, internal DMA, voice fetch and DSP ring access is parameterised
//! by [`WaveRamGeometry`] (`2 MiB` on Dreamcast and Atomiswave; `8 MiB` on
//! NAOMI and NAOMI 2; `docs/research/atomiswave/plan.md` §2.3 R1,
//! `docs/research/naomi/plan.md` §2.3).
//!
//! ## Behaviour and quirks
//!
//! 1. **ARM reset and FIQ.** Holding `2C00` bit 0 keeps the ARM7DI in reset
//!    and clears clock overrun debt; clearing it starts execution at address 0
//!    (official \[1] §4.2.2). The chip's single ARM interrupt line drives FIQ
//!    (consensus, U-5253).
//! 2. **Per-sample ARM clock budget.** The ARM7DI executes 512 bus cycles per
//!    44.1 kHz output sample (`ArmClock::AUDIO_BLOCK.per_sample`), carrying
//!    any overrun into the next sample (provisional, U-5250).
//! 3. **Wave RAM geometry.** ARM addresses `0x0000_0000..=0x007F_FFFF`, SH-4
//!    host accesses, AICA internal DMA (`2880..=288C`), slot sample fetches
//!    and DSP ring accesses all wrap consistently through `geometry`
//!    (`WaveRamGeometry::DREAMCAST` or `WaveRamGeometry::NAOMI`).
//! 4. **External audio injection.** [`Sound::sample`] takes `[i16; 2]` from
//!    the board's endpoint adapter (CD-DA on Dreamcast / GD-ROM; `[0, 0]` on
//!    Atomiswave and NAOMI cartridge boards).
//!
//! ## Fast path
//!
//! [`Sound::sample_direct`] gives the ARM7DI to
//! `top_arm::armv3::Arm60::run_direct`, which makes the same bus cycles as the
//! model. The guards are in the header of that file. Class: Proved. Off
//! switch: [`Sound::sample`].
//!
//! ## Known unknowns
//!
//! - `U-5250`: ARM7DI clock rate and instruction timing relative to AICA.
//! - `U-5251`: ARM7DI bus holes and aborts.
//! - `U-5253`: write-only register readback and ARM interrupt edge details.
//! - `U-5259`: internal wave/register DMA duration and bus contention.
//!
//! ## References
//!
//! - \[1] Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!   §§4.2.2–4.2.3, 8.1.1, 8.4.5.
//! - \[2] `docs/research/atomiswave/plan.md` §2.1, §2.3 R1–R2.
//! - \[3] `docs/research/naomi/plan.md` §2.3.

use top_aica::{ArmClock, Chip, Effect, Side, SoundMemory, WaveRamGeometry};
use top_arm::armv3::{Arm60, Arm60Config, Arm60State, DirectBus};
use top_arm::{Bus, Cycle, Dir, Kind, Lines, Size, arm7di};
use top_state::{StateError, Stateful, pod_struct};

/// ARM7DI processor configuration for AICA (only master on its local bus).
const ARM: Arm60Config = arm7di::aica(0);
/// ARM bus cycles budgeted per 44.1 kHz output sample (quirk 2, U-5250).
const CLOCKS_PER_SAMPLE: u32 = ArmClock::AUDIO_BLOCK.per_sample;

/// Yamaha AICA paired with its ARM7DI processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sound {
    chip: Chip,
    arm: Arm60State,
    /// ARM bus cycles consumed ahead of the previous sample boundary.
    ahead: u32,
}

/// Serializable scalar state of the AICA chip and ARM overrun debt.
///
/// The ARM7DI processor state ([`Arm60State`]) is saved alongside this struct.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SoundState {
    chip: Chip,
    ahead: u32,
}

pod_struct!(SoundState {
    1 => chip: Chip,
    2 => ahead: u32 => 0..0x400,
});

impl SoundState {
    /// Reset state matching [`Sound::RESET`].
    #[must_use]
    pub const fn reset_state() -> Self {
        Self {
            chip: Chip::RESET,
            ahead: 0,
        }
    }

    /// Whether the chip and clock-debt scalars satisfy internal invariants.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.ahead < 0x400 && self.chip.is_valid()
    }
}

impl Sound {
    /// Power-on / reset state: chip silent and ARM7DI held in reset.
    pub const RESET: Self = Self {
        chip: Chip::RESET,
        arm: Arm60::power_on(ARM),
        ahead: 0,
    };

    /// Extracts the serializable chip and ARM7DI states.
    #[must_use]
    pub const fn state(&self) -> (SoundState, Arm60State) {
        let Self { chip, arm, ahead } = *self;
        (SoundState { chip, ahead }, arm)
    }

    /// Validates `state` and `arm` without mutating `self`.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::InvalidScalar`] when either the AICA chip state,
    /// overrun debt or ARM7DI state is invalid.
    pub fn validate(state: &SoundState, arm: &Arm60State) -> Result<(), StateError> {
        Arm60::validate(arm, &ARM)?;
        if !state.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Validates and restores the AICA chip and ARM7DI processor state.
    ///
    /// # Errors
    ///
    /// Returns an error without mutating `self` when validation fails.
    pub fn restore(&mut self, state: &SoundState, arm: &Arm60State) -> Result<(), StateError> {
        Self::validate(state, arm)?;
        *self = Self {
            chip: state.chip,
            arm: *arm,
            ahead: state.ahead,
        };
        Ok(())
    }

    /// Read-only access to the underlying AICA chip.
    #[must_use]
    pub const fn chip(&self) -> &Chip {
        &self.chip
    }

    /// Read-only access to the raw ARM7DI state.
    #[must_use]
    pub const fn arm(&self) -> &Arm60State {
        &self.arm
    }

    /// Detached ARM7DI instance for pipeline/register inspection.
    #[must_use]
    pub const fn arm_snapshot(&self) -> Arm60 {
        Arm60::from_state(ARM, self.arm)
    }

    /// Side-effect-free peek of a byte on the ARM7DI bus under `geometry`.
    #[must_use]
    pub fn peek_arm_byte(&self, address: u32, geometry: WaveRamGeometry, memory: &[u8]) -> u8 {
        self.chip.peek_arm_byte(address, geometry, memory)
    }

    /// Side-effect-free peek of a main-CPU AICA register at `offset`.
    #[must_use]
    pub fn peek_register(&self, offset: u32) -> u16 {
        self.chip.peek(Side::Main, offset)
    }

    /// Main-CPU register read at `offset` (acknowledges monitor loop flag on
    /// `2810`).
    pub fn read_register(&mut self, offset: u32) -> u16 {
        self.chip.read(Side::Main, offset)
    }

    /// Main-CPU register write at `offset`, running internal DMA or holding
    /// the ARM7DI when requested.
    pub fn write_register<M: SoundMemory + ?Sized>(
        &mut self,
        offset: u32,
        value: u16,
        geometry: WaveRamGeometry,
        memory: &mut M,
    ) {
        match self
            .chip
            .write_with(Side::Main, offset, value, geometry, memory.bytes())
        {
            Effect::StartDma => self.chip.run_dma(geometry, memory),
            Effect::HoldArm => self.hold_arm(),
            Effect::ReleaseArm | Effect::None => {}
        }
    }

    /// Main-CPU byte read from wave RAM under `geometry` (enforces memory
    /// inhibit).
    #[must_use]
    pub fn read_memory_byte(&self, offset: u32, geometry: WaveRamGeometry, memory: &[u8]) -> u8 {
        self.chip
            .read_memory_byte(Side::Main, offset, geometry, memory)
    }

    /// Main-CPU byte write to wave RAM under `geometry` (enforces memory
    /// inhibit).
    pub fn write_memory_byte<M: SoundMemory + ?Sized>(
        &mut self,
        offset: u32,
        value: u8,
        geometry: WaveRamGeometry,
        memory: &mut M,
    ) {
        self.chip
            .write_memory_byte(Side::Main, offset, value, geometry, memory);
    }

    /// Advances the ARM7DI for one sample budget and computes one stereo
    /// 44.1 kHz output sample under `geometry`.
    pub fn sample<M: SoundMemory + ?Sized>(
        &mut self,
        external: [i16; 2],
        geometry: WaveRamGeometry,
        memory: &mut M,
    ) -> [i16; 2] {
        if self.chip.common.arm_reset {
            self.hold_arm();
        } else {
            self.run_arm(geometry, memory, |arm, bus| {
                while let Some(lines) = bus.lines() {
                    arm.step_bus(bus, lines);
                }
            });
        }
        self.chip.sample_with(external, geometry, memory)
    }

    /// The same as [`Self::sample`] with the ARM7DI on its fast path.
    pub fn sample_direct<M: SoundMemory + ?Sized>(
        &mut self,
        external: [i16; 2],
        geometry: WaveRamGeometry,
        memory: &mut M,
    ) -> [i16; 2] {
        if self.chip.common.arm_reset {
            self.hold_arm();
        } else {
            self.run_arm(geometry, memory, |arm, bus| arm.run_direct(bus));
        }
        self.chip.sample_with(external, geometry, memory)
    }

    const fn hold_arm(&mut self) {
        self.arm = Arm60::power_on(ARM);
        self.ahead = 0;
    }

    fn run_arm<M: SoundMemory + ?Sized>(
        &mut self,
        geometry: WaveRamGeometry,
        memory: &mut M,
        run: impl FnOnce(&mut Arm60, &mut ArmBus<'_, M>),
    ) {
        let mut arm = self.arm_snapshot();
        let mut bus = ArmBus {
            chip: &mut self.chip,
            geometry,
            memory,
            clocks: self.ahead,
        };
        run(&mut arm, &mut bus);
        self.ahead = bus.clocks - CLOCKS_PER_SAMPLE;
        self.arm = *arm.state();
    }
}

struct ArmBus<'a, M: SoundMemory + ?Sized> {
    chip: &'a mut Chip,
    geometry: WaveRamGeometry,
    memory: &'a mut M,
    clocks: u32,
}

impl<M: SoundMemory + ?Sized> DirectBus for ArmBus<'_, M> {
    /// Until the ARM7DI has used the clocks of the sample (quirk 2).
    #[inline]
    fn lines(&mut self) -> Option<Lines> {
        (self.clocks < CLOCKS_PER_SAMPLE).then(|| Lines {
            irq: false,
            fiq: self.chip.common.arm_interrupt(),
        })
    }
}

impl<M: SoundMemory + ?Sized> Bus for ArmBus<'_, M> {
    #[inline]
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        self.clocks += 1;
        match (cycle.kind, cycle.dir) {
            (Kind::I, _) => 0,
            (_, Dir::Read) => {
                if cycle.size == Size::Byte {
                    u32::from(self.chip.read_arm_byte(
                        cycle.address,
                        self.geometry,
                        self.memory.bytes(),
                    ))
                } else {
                    self.chip
                        .read_arm_word(cycle.address, self.geometry, self.memory.bytes())
                }
            }
            (_, Dir::Write) => {
                let effect = if cycle.size == Size::Byte {
                    self.chip.write_arm_bus_byte(
                        cycle.address,
                        value.to_le_bytes()[0],
                        self.geometry,
                        self.memory,
                    )
                } else {
                    self.chip
                        .write_arm_bus_word(cycle.address, value, self.geometry, self.memory)
                };
                if effect == Effect::StartDma {
                    self.chip.run_dma(self.geometry, self.memory);
                }
                0
            }
        }
    }
}
