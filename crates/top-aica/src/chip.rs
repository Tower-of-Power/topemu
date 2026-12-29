// SPDX-License-Identifier: MPL-2.0
//! # The sound chip as one part
//!
//! ## Overview
//!
//! [`Chip`] joins the slots, the mixer, the DSP and the common registers. The
//! owner gives it the sound memory, asks for one output sample at a time, and
//! acts on the [`Effect`] of a register write. The sound processor, the memory
//! and the battery-backed [`crate::Clock`] are separate parts.
//!
//! ## One output sample
//!
//! 1. The slots play and give the direct output and the DSP inputs.
//! 2. The DSP runs its program over those inputs.
//! 3. Its outputs and the disc drive are added to the direct output.
//! 4. The master volume applies, and then the timers count.
//!
//! (inferred from the block diagram of \[5] §8.1.1; that the DSP uses the
//! inputs of the same sample is not documented, U-5258)
//!
//! ## Behaviour and quirks
//!
//! 1. **Key on execute** is bit 15 of the first register of any slot. It acts
//!    on all slots and is not kept. (official \[5], confidence high)
//! 2. **Monitor.** `280C` picks a slot and one of its two envelopes. `2810`
//!    shows the loop flag, the envelope phase and the envelope level, and
//!    reading it clears the flag. `2814` shows the position. (official \[5],
//!    confidence high) A debugger peek observes the same value without
//!    acknowledging the loop flag.
//! 3. **Closed memory.** Bits 0 and 1 of `2880` close the sound memory to the
//!    DSP and to the slots. (official \[5] that they do, confidence high; that
//!    a closed read gives zero to a slot and changes nothing in the DSP is
//!    provisional, U-5253)
//! 4. **Wave RAM geometry.** [`Chip`] holds only chip register, voice and DSP
//!    state; the board supplies the physical [`WaveRamGeometry`] (2 MiB on
//!    Dreamcast, 8 MiB on NAOMI and NAOMI 2) to the `_with`, DMA, host memory
//!    and ARM bus methods so all paths wrap consistently without altering the
//!    serialized chip layout. Official \[5] §4.2.2, single-source \[7]\[8].
//! 5. Other offsets read zero and ignore writes. (inferred, U-5253)
//!
//! References are those of the crate header.

use top_state::pod_struct;

use crate::arm_bus::{ArmTarget, Side, register_byte, with_register_byte};
use crate::common::{CommonRegs, Effect, MONITOR_ENVELOPE, MONITOR_POSITION};
use crate::dma;
use crate::dsp::{DSP_FIRST, DSP_LAST, Dsp, SoundMemory};
use crate::geometry::WaveRamGeometry;
use crate::mixer::{
    RETURNS, Voice, add_returns, execute_keys, execute_keys_with, master, mix, mix_with,
};
use crate::slot::{SLOT_STRIDE, SLOTS, SlotRegs};

/// Last offset of the slot registers.
const SLOT_LAST: u32 = 0x1FFF;
/// First offset of the levels of what comes back to the direct output.
const RETURN_FIRST: u32 = 0x2000;
/// Last offset of them.
const RETURN_LAST: u32 = 0x2047;
/// Key on execute (quirk 1).
const EXECUTE: u16 = 0x8000;
/// The send level and the pan of a return.
const RETURN_BITS: u16 = 0x0F1F;
/// Bit of `2880` that closes the memory to the DSP.
const INHIBIT_DSP: u16 = 1;
/// Bit of `2880` that closes the memory to the slots.
const INHIBIT_SLOTS: u16 = 1 << 1;
/// Both sides get every sound in full.
const MONO: u16 = 0x8000;

/// The slots, the mixer, the DSP and the common registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Chip {
    slots: [SlotRegs; SLOTS],
    voices: [Voice; SLOTS],
    returns: [u16; RETURNS],
    dsp: Dsp,
    /// Interrupts, timers and DMA.
    pub common: CommonRegs,
}

pod_struct!(Chip {
    1 => slots: [SlotRegs; SLOTS],
    2 => voices: [Voice; SLOTS],
    3 => returns: [u16; RETURNS],
    4 => dsp: Dsp,
    5 => common: CommonRegs,
});

/// The slot that owns `offset`.
const fn slot_of(offset: u32) -> usize {
    (offset / SLOT_STRIDE) as usize % SLOTS
}

/// The return that owns `offset`.
const fn return_of(offset: u32) -> usize {
    (offset - RETURN_FIRST) as usize / 4 % RETURNS
}

impl Chip {
    /// Whether the values are ones that the chip can have. A saved state is
    /// checked with it.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.dsp.is_valid()
    }

    /// The chip after a reset: nothing plays, and the sound processor is held.
    pub const RESET: Self = Self {
        slots: [SlotRegs::cleared(); SLOTS],
        voices: [Voice::SILENT; SLOTS],
        returns: [0; RETURNS],
        dsp: Dsp::RESET,
        common: CommonRegs::power_on(),
    };

    /// The registers of the slots, for a viewer.
    #[must_use]
    pub const fn slots(&self) -> &[SlotRegs; SLOTS] {
        &self.slots
    }

    /// What the slots play, for a viewer.
    #[must_use]
    pub const fn voices(&self) -> &[Voice; SLOTS] {
        &self.voices
    }

    /// Reads the register at `offset`. Reading the monitored envelope changes
    /// the chip (quirk 2).
    pub fn read(&mut self, side: Side, offset: u32) -> u16 {
        let value = self.peek(side, offset);
        if offset == MONITOR_ENVELOPE {
            let slot = self.monitored();
            self.voices[slot].play.take_looped();
        }
        value
    }

    /// The value a read would return, leaving the selected slot untouched.
    #[must_use]
    pub fn peek(&self, side: Side, offset: u32) -> u16 {
        match offset {
            0..=SLOT_LAST => {
                SlotRegs::index(offset).map_or(0, |at| self.slots[slot_of(offset)].raw[at])
            }
            RETURN_FIRST..=RETURN_LAST => self.returns[return_of(offset)],
            MONITOR_ENVELOPE => self.monitored_envelope(),
            MONITOR_POSITION => {
                let [low, high, ..] = self.voices[self.monitored()].play.position().to_le_bytes();
                u16::from_le_bytes([low, high])
            }
            DSP_FIRST..=DSP_LAST => self.dsp.read(offset).unwrap_or(0),
            _ => self.common.read(side, offset).unwrap_or(0),
        }
    }

    /// Store one byte from the sound processor without issuing a bus read.
    /// Only the low half of each four-byte register location is wired.
    pub fn write_arm_byte(&mut self, offset: u32, byte: u8, memory: &[u8]) -> Effect {
        self.write_arm_byte_inner(offset, byte, None, memory)
    }

    /// As [`Self::write_arm_byte`], using an explicit [`WaveRamGeometry`] if
    /// the write triggers key-on execute.
    pub fn write_arm_byte_with(
        &mut self,
        offset: u32,
        byte: u8,
        geometry: WaveRamGeometry,
        memory: &[u8],
    ) -> Effect {
        self.write_arm_byte_inner(offset, byte, Some(geometry), memory)
    }

    fn write_arm_byte_inner(
        &mut self,
        offset: u32,
        byte: u8,
        geometry: Option<WaveRamGeometry>,
        memory: &[u8],
    ) -> Effect {
        if offset & 2 != 0 {
            return Effect::None;
        }
        let register = offset & !3;
        let old = match register {
            0..=RETURN_LAST | DSP_FIRST..=DSP_LAST => self.peek(Side::Arm, register),
            _ => self.common.arm_latch(register),
        };
        self.write_inner(
            Side::Arm,
            register,
            with_register_byte(old, offset, byte),
            geometry,
            memory,
        )
    }

    /// Writes the register at `offset`. `memory` is the sound memory, from
    /// which a slot that starts reads its first samples.
    pub fn write(&mut self, side: Side, offset: u32, value: u16, memory: &[u8]) -> Effect {
        self.write_inner(side, offset, value, None, memory)
    }

    /// As [`Self::write`], wrapping key-on sample fetches with an explicit
    /// physical [`WaveRamGeometry`].
    pub fn write_with(
        &mut self,
        side: Side,
        offset: u32,
        value: u16,
        geometry: WaveRamGeometry,
        memory: &[u8],
    ) -> Effect {
        self.write_inner(side, offset, value, Some(geometry), memory)
    }

    fn write_inner(
        &mut self,
        side: Side,
        offset: u32,
        value: u16,
        geometry: Option<WaveRamGeometry>,
        memory: &[u8],
    ) -> Effect {
        match offset {
            0..=SLOT_LAST => {
                let Some(at) = SlotRegs::index(offset) else {
                    return Effect::None;
                };
                let execute = at == 0 && value & EXECUTE != 0;
                let kept = if at == 0 { value & !EXECUTE } else { value };
                self.slots[slot_of(offset)].raw[at] = kept;
                if execute {
                    let memory = self.open_to(INHIBIT_SLOTS, memory);
                    match geometry {
                        Some(geometry) => {
                            execute_keys_with(&mut self.voices, &self.slots, memory, geometry);
                        }
                        None => execute_keys(&mut self.voices, &self.slots, memory),
                    }
                }
                Effect::None
            }
            RETURN_FIRST..=RETURN_LAST => {
                self.returns[return_of(offset)] = value & RETURN_BITS;
                Effect::None
            }
            DSP_FIRST..=DSP_LAST => {
                self.dsp.write(offset, value);
                Effect::None
            }
            _ => self.common.write(side, offset, value),
        }
    }

    /// Runs one output sample. `external` is the sample of the disc drive,
    /// left and right; so is the result.
    pub fn sample<M: SoundMemory + ?Sized>(
        &mut self,
        external: [i16; 2],
        memory: &mut M,
    ) -> [i16; 2] {
        self.sample_inner(external, None, memory)
    }

    /// As [`Self::sample`], wrapping voice sample fetches and DSP ring buffer
    /// accesses with an explicit physical [`WaveRamGeometry`].
    pub fn sample_with<M: SoundMemory + ?Sized>(
        &mut self,
        external: [i16; 2],
        geometry: WaveRamGeometry,
        memory: &mut M,
    ) -> [i16; 2] {
        self.sample_inner(external, Some(geometry), memory)
    }

    fn sample_inner<M: SoundMemory + ?Sized>(
        &mut self,
        external: [i16; 2],
        geometry: Option<WaveRamGeometry>,
        memory: &mut M,
    ) -> [i16; 2] {
        let mono = self.common.master & MONO != 0;
        let open = self.open_to(INHIBIT_SLOTS, memory.bytes());
        let mut mix = match geometry {
            Some(geometry) => mix_with(&mut self.voices, &self.slots, open, mono, geometry),
            None => mix(&mut self.voices, &self.slots, open, mono),
        };
        let ring = self.common.ring_buffer;
        if self.common.dma[0] & INHIBIT_DSP == 0 {
            match geometry {
                Some(geometry) => {
                    self.dsp
                        .sample_with(&mix.inputs, external, ring, geometry, memory);
                }
                None => self.dsp.sample(&mix.inputs, external, ring, memory),
            }
        } else {
            let closed: &mut [u8] = &mut [];
            match geometry {
                Some(geometry) => {
                    self.dsp
                        .sample_with(&mix.inputs, external, ring, geometry, closed);
                }
                None => self.dsp.sample(&mix.inputs, external, ring, closed),
            }
        }
        let outputs = self.dsp.outputs();
        add_returns(&mut mix.direct, outputs, external, &self.returns, mono);
        self.common.clock_sample();
        mix.direct.map(|sum| master(sum, self.common.master))
    }

    /// Runs the pending internal DMA (`2880..=288C`) immediately under
    /// `geometry` and signals completion.
    pub fn run_dma<M: SoundMemory + ?Sized>(&mut self, geometry: WaveRamGeometry, memory: &mut M) {
        dma::execute(self, geometry, memory);
    }

    /// Reads one byte of wave RAM for `side`, enforcing memory inhibits and
    /// wrapping `offset` with `geometry`.
    #[must_use]
    pub fn read_memory_byte(
        &self,
        side: Side,
        offset: u32,
        geometry: WaveRamGeometry,
        memory: &[u8],
    ) -> u8 {
        if !self.common.memory_readable(side) {
            return 0;
        }
        let at = geometry.wrap(offset) as usize;
        memory.get(at).copied().unwrap_or(0)
    }

    /// Writes one byte of wave RAM for `side`, enforcing memory inhibits and
    /// wrapping `offset` with `geometry`.
    pub fn write_memory_byte<M: SoundMemory + ?Sized>(
        &self,
        side: Side,
        offset: u32,
        value: u8,
        geometry: WaveRamGeometry,
        memory: &mut M,
    ) {
        if self.common.memory_writable(side) {
            let at = geometry.wrap(offset) as usize;
            memory.store(at, &[value]);
        }
    }

    /// Reads a little-endian 16-bit value from wave RAM for `side`, enforcing
    /// memory inhibits and wrapping each byte with `geometry`.
    #[must_use]
    pub fn read_memory_u16(
        &self,
        side: Side,
        offset: u32,
        geometry: WaveRamGeometry,
        memory: &[u8],
    ) -> u16 {
        u16::from_le_bytes([
            self.read_memory_byte(side, offset, geometry, memory),
            self.read_memory_byte(side, offset.wrapping_add(1), geometry, memory),
        ])
    }

    /// Writes a little-endian 16-bit value to wave RAM for `side`, enforcing
    /// memory inhibits and wrapping each byte with `geometry`.
    pub fn write_memory_u16<M: SoundMemory + ?Sized>(
        &self,
        side: Side,
        offset: u32,
        value: u16,
        geometry: WaveRamGeometry,
        memory: &mut M,
    ) {
        if !self.common.memory_writable(side) {
            return;
        }
        for (lane, byte) in (0_u32..).zip(value.to_le_bytes()) {
            let at = geometry.wrap(offset.wrapping_add(lane));
            memory.store(at as usize, &[byte]);
        }
    }

    /// Reads a little-endian 32-bit value from wave RAM for `side`, enforcing
    /// memory inhibits and wrapping each byte with `geometry`.
    #[must_use]
    pub fn read_memory_u32(
        &self,
        side: Side,
        offset: u32,
        geometry: WaveRamGeometry,
        memory: &[u8],
    ) -> u32 {
        u32::from_le_bytes([
            self.read_memory_byte(side, offset, geometry, memory),
            self.read_memory_byte(side, offset.wrapping_add(1), geometry, memory),
            self.read_memory_byte(side, offset.wrapping_add(2), geometry, memory),
            self.read_memory_byte(side, offset.wrapping_add(3), geometry, memory),
        ])
    }

    /// Writes a little-endian 32-bit value to wave RAM for `side`, enforcing
    /// memory inhibits and wrapping each byte with `geometry`.
    pub fn write_memory_u32<M: SoundMemory + ?Sized>(
        &self,
        side: Side,
        offset: u32,
        value: u32,
        geometry: WaveRamGeometry,
        memory: &mut M,
    ) {
        if !self.common.memory_writable(side) {
            return;
        }
        for (lane, byte) in (0_u32..).zip(value.to_le_bytes()) {
            let at = geometry.wrap(offset.wrapping_add(lane));
            memory.store(at as usize, &[byte]);
        }
    }

    /// Peeks one byte on the ARM7DI bus under `geometry` without side effects.
    #[must_use]
    pub fn peek_arm_byte(&self, address: u32, geometry: WaveRamGeometry, memory: &[u8]) -> u8 {
        match ArmTarget::of_with(address, geometry) {
            ArmTarget::Memory(at) => self.read_memory_byte(Side::Arm, at, geometry, memory),
            ArmTarget::Register(at) => register_byte(self.peek(Side::Arm, at & !3), at),
            ArmTarget::Open => 0,
        }
    }

    /// Reads one byte on the ARM7DI bus under `geometry`.
    pub fn read_arm_byte(&mut self, address: u32, geometry: WaveRamGeometry, memory: &[u8]) -> u8 {
        match ArmTarget::of_with(address, geometry) {
            ArmTarget::Memory(at) => self.read_memory_byte(Side::Arm, at, geometry, memory),
            ArmTarget::Register(at) => register_byte(self.read(Side::Arm, at & !3), at),
            ArmTarget::Open => 0,
        }
    }

    /// Reads an aligned 32-bit word on the ARM7DI bus under `geometry`.
    pub fn read_arm_word(&mut self, address: u32, geometry: WaveRamGeometry, memory: &[u8]) -> u32 {
        match ArmTarget::of_with(address, geometry) {
            ArmTarget::Memory(at) => self.read_memory_u32(Side::Arm, at & !3, geometry, memory),
            ArmTarget::Register(at) => u32::from(self.read(Side::Arm, at & !3)),
            ArmTarget::Open => 0,
        }
    }

    /// Writes one byte on the ARM7DI bus under `geometry`.
    pub fn write_arm_bus_byte<M: SoundMemory + ?Sized>(
        &mut self,
        address: u32,
        value: u8,
        geometry: WaveRamGeometry,
        memory: &mut M,
    ) -> Effect {
        match ArmTarget::of_with(address, geometry) {
            ArmTarget::Memory(at) => {
                self.write_memory_byte(Side::Arm, at, value, geometry, memory);
                Effect::None
            }
            ArmTarget::Register(at) => {
                self.write_arm_byte_with(at, value, geometry, memory.bytes())
            }
            ArmTarget::Open => Effect::None,
        }
    }

    /// Writes an aligned 32-bit word on the ARM7DI bus under `geometry`.
    pub fn write_arm_bus_word<M: SoundMemory + ?Sized>(
        &mut self,
        address: u32,
        value: u32,
        geometry: WaveRamGeometry,
        memory: &mut M,
    ) -> Effect {
        match ArmTarget::of_with(address, geometry) {
            ArmTarget::Memory(at) => {
                self.write_memory_u32(Side::Arm, at & !3, value, geometry, memory);
                Effect::None
            }
            ArmTarget::Register(at) => {
                let [low, high, ..] = value.to_le_bytes();
                let word = u16::from_le_bytes([low, high]);
                self.write_with(Side::Arm, at & !3, word, geometry, memory.bytes())
            }
            ArmTarget::Open => Effect::None,
        }
    }

    /// `memory`, or nothing when the bit `inhibit` closes it (quirk 3).
    const fn open_to<'a>(&self, inhibit: u16, memory: &'a [u8]) -> &'a [u8] {
        if self.common.dma[0] & inhibit == 0 {
            memory
        } else {
            &[]
        }
    }

    /// The slot that the monitor registers show.
    const fn monitored(&self) -> usize {
        (self.common.monitor >> 8) as usize % SLOTS
    }

    /// The register `2810` (quirk 2).
    fn monitored_envelope(&self) -> u16 {
        let voice = &self.voices[self.monitored()];
        let (stage, level) = if self.common.monitor & 0x4000 == 0 {
            (voice.amplitude.stage(), voice.amplitude.level())
        } else {
            (voice.filter.stage(), voice.filter.level())
        };
        let looped = u16::from(voice.play.loop_end_seen());
        (looped << 15) | (u16::from(stage) << 13) | (level & 0x1FFF)
    }
}
