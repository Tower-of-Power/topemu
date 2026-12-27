// SPDX-License-Identifier: MPL-2.0
//! Registers, transfers, the noise generator and the mixer (crate header,
//! register map and notes 1, 2, 10, 11 and 14).

use crate::envelope::Volume;
use crate::reverb::Reverb;
use crate::voice::{ADDRESS, Voice};
use crate::{SoundMemory, VOICES, Watch, saturate};
use top_state::{StateError, pod_struct};

/// Halfwords the transfer queue holds.
pub const QUEUE: usize = 32;
/// Registers that keep what software writes.
const REGISTERS: usize = 0x100;

/// Registers by halfword, from `0x1f80_1c00`.
mod register {
    pub(super) const MAIN_VOLUME: usize = 0xc0;
    pub(super) const REVERB_VOLUME: usize = 0xc2;
    pub(super) const KEY_ON: usize = 0xc4;
    pub(super) const KEY_OFF: usize = 0xc6;
    pub(super) const MODULATE: usize = 0xc8;
    pub(super) const NOISE: usize = 0xca;
    pub(super) const TO_REVERB: usize = 0xcc;
    pub(super) const ENDED: usize = 0xce;
    pub(super) const REVERB_BASE: usize = 0xd1;
    pub(super) const WATCH: usize = 0xd2;
    pub(super) const TRANSFER: usize = 0xd3;
    pub(super) const DATA: usize = 0xd4;
    pub(super) const CONTROL: usize = 0xd5;
    pub(super) const MEMORY: usize = 0xd6;
    pub(super) const STATUS: usize = 0xd7;
    pub(super) const DISC_VOLUME: usize = 0xd8;
    pub(super) const EXPANSION_VOLUME: usize = 0xda;
    pub(super) const PRESENT_MAIN: usize = 0xdc;
    pub(super) const REVERB: usize = 0xe0;
    pub(super) const PRESENT: usize = 0x100;
    pub(super) const SPARE: usize = 0x130;
    pub(super) const END: usize = 0x140;
}

/// Control register bits.
mod control {
    pub(super) const ENABLE: u16 = 1 << 15;
    pub(super) const UNMUTE: u16 = 1 << 14;
    pub(super) const REVERB: u16 = 1 << 7;
    pub(super) const INTERRUPT: u16 = 1 << 6;
}

/// Everything the chip stores besides sound memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    registers: [u16; REGISTERS],
    spare: [u16; 16],
    voices: [Voice; VOICES],
    main: [Volume; 2],
    reverb: Reverb,
    /// Voices to start and to release at the next sample.
    key_on: u32,
    key_off: u32,
    /// Voices that reached an end flag since their key on.
    ended: u32,
    interrupt: bool,
    /// Control bits 5..0 as applied at the last sample.
    mode: u8,
    /// Halfword address of the next transfer.
    transfer: u32,
    queue: [u16; QUEUE],
    queued: u8,
    /// Position in the capture buffers.
    capture: u16,
    noise: u16,
    noise_clock: u32,
}

pod_struct!(State {
    1 => registers: [u16; 256], 2 => spare: [u16; 16], 3 => voices: [Voice; 24],
    4 => main: [Volume; 2], 5 => reverb: Reverb, 6 => key_on: u32, 7 => key_off: u32,
    8 => ended: u32, 9 => interrupt: bool, 10 => mode: u8 => 0 .. 64, 11 => transfer: u32,
    12 => queue: [u16; 32], 13 => queued: u8 => 0 .. 33, 14 => capture: u16 => 0 .. 512,
    15 => noise: u16, 16 => noise_clock: u32,
});

impl State {
    /// Everything zero (`choice`; the hardware does not define it).
    pub const RESET: Self = Self {
        registers: [0; REGISTERS],
        spare: [0; 16],
        voices: [Voice::RESET; VOICES],
        main: [Volume::RESET; 2],
        reverb: Reverb::RESET,
        key_on: 0,
        key_off: 0,
        ended: 0,
        interrupt: false,
        mode: 0,
        transfer: 0,
        queue: [0; QUEUE],
        queued: 0,
        capture: 0,
        noise: 0,
        noise_clock: 0,
    };

    /// Voice decoders and envelopes in register order.
    #[must_use]
    pub const fn voices(&self) -> &[Voice; VOICES] {
        &self.voices
    }

    /// Current byte offset in the reverb work area.
    #[must_use]
    pub const fn reverb_address(&self) -> u32 {
        self.reverb.address * 2
    }

    /// The shift register of the noise generator.
    #[must_use]
    pub const fn noise(&self) -> u16 {
        self.noise
    }
}

impl Default for State {
    fn default() -> Self {
        Self::RESET
    }
}

/// The sound chip.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Spu {
    s: State,
}

impl Default for Spu {
    fn default() -> Self {
        Self::new()
    }
}

impl Spu {
    /// A chip after power-on.
    #[must_use]
    pub const fn new() -> Self {
        Self { s: State::RESET }
    }

    /// The stored state.
    #[must_use]
    pub const fn state(&self) -> &State {
        &self.s
    }

    /// Replaces the stored state.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if a counter or an address is outside its
    /// range. The live chip is untouched then.
    pub fn restore(&mut self, state: &State) -> Result<(), StateError> {
        let valid = state.voices.iter().all(Voice::is_valid)
            && state.reverb.is_valid()
            && state.transfer <= ADDRESS
            && usize::from(state.queued) <= QUEUE
            && state.capture < 0x200
            && state.mode < 0x40;
        if !valid {
            return Err(StateError::InvalidScalar);
        }
        self.s = *state;
        Ok(())
    }

    /// The level of the interrupt request.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.s.interrupt
    }

    const fn control(&self) -> u16 {
        self.s.registers[register::CONTROL]
    }

    /// The transfer mode in force: 0 stop, 1 queue, 2 DMA write, 3 DMA
    /// read.
    const fn transfer_mode(&self) -> u8 {
        self.s.mode >> 4
    }

    /// Whether the chip asks for a DMA transfer.
    #[must_use]
    pub const fn dma_request(&self) -> bool {
        self.transfer_mode() >= 2
    }

    /// Two registers as one flag per voice.
    const fn flags(&self, first: usize) -> u32 {
        let high = (self.s.registers[first + 1] & 0xff) as u32;
        self.s.registers[first] as u32 | (high << 16)
    }

    /// A register address from the start of the register area, halved, as
    /// voice and register.
    const fn voice_register(index: usize) -> (usize, usize) {
        (index / 8, index % 8)
    }

    /// Reads a register. `offset` counts bytes from `0x1f80_1c00`; bit 0
    /// is ignored.
    #[must_use]
    pub fn read(&self, offset: u32) -> u16 {
        let index = (offset as usize & 0x3ff) / 2;
        let s = &self.s;
        match index {
            0..register::MAIN_VOLUME => {
                let (voice, register) = Self::voice_register(index);
                match register {
                    6 => s.voices[voice].envelope.level as u16,
                    7 => s.voices[voice].repeat,
                    _ => s.registers[index],
                }
            }
            register::ENDED => s.ended as u16,
            0xcf => (s.ended >> 16) as u16,
            register::STATUS => self.status(),
            register::PRESENT_MAIN | 0xdd => s.main[index % 2].level as u16,
            register::PRESENT..register::SPARE => {
                let index = index - register::PRESENT;
                s.voices[index / 2].volume[index % 2].level as u16
            }
            register::SPARE..register::END => s.spare[index - register::SPARE],
            register::END.. => 0xffff,
            _ => s.registers[index],
        }
    }

    /// The status register.
    fn status(&self) -> u16 {
        let flag = |value: bool, bit: u32| u16::from(value) << bit;
        let mode = self.transfer_mode();
        let captures = self.s.registers[register::MEMORY] & 0xc != 0;
        u16::from(self.s.mode)
            | flag(self.s.interrupt, 6)
            | flag(mode >= 2, 7)
            | flag(mode == 2, 8)
            | flag(mode == 3, 9)
            | flag(mode == 1 && self.s.queued > 0, 10)
            | flag(captures && self.s.capture >= 0x100, 11)
    }

    /// Writes a register. `offset` counts bytes from `0x1f80_1c00`; bit 0
    /// is ignored.
    pub fn write(&mut self, offset: u32, value: u16) {
        let index = (offset as usize & 0x3ff) / 2;
        if let Some(register) = self.s.registers.get_mut(index) {
            *register = value;
        }
        let s = &mut self.s;
        let wide = u32::from(value);
        match index {
            0..register::MAIN_VOLUME => {
                let (voice, register) = Self::voice_register(index);
                match register {
                    6 => s.voices[voice].envelope.level = value as i16,
                    7 => s.voices[voice].hold_repeat(value),
                    _ => {}
                }
            }
            register::KEY_ON => s.key_on = (s.key_on & 0xff_0000) | wide,
            0xc5 => s.key_on = (s.key_on & 0xffff) | ((wide & 0xff) << 16),
            register::KEY_OFF => s.key_off = (s.key_off & 0xff_0000) | wide,
            0xc7 => s.key_off = (s.key_off & 0xffff) | ((wide & 0xff) << 16),
            register::REVERB_BASE => s.reverb.address = wide << 2,
            register::WATCH => self.check_transfer(),
            register::TRANSFER => {
                s.transfer = wide << 2;
                self.check_transfer();
            }
            register::DATA => {
                if let Some(slot) = s.queue.get_mut(usize::from(s.queued)) {
                    *slot = value;
                    s.queued += 1;
                }
            }
            register::CONTROL => {
                if value & control::INTERRUPT == 0 {
                    s.interrupt = false;
                }
                self.check_transfer();
            }
            register::PRESENT..register::SPARE => {
                let index = index - register::PRESENT;
                s.voices[index / 2].volume[index % 2].level = value as i16;
            }
            register::SPARE..register::END => s.spare[index - register::SPARE] = value,
            _ => {}
        }
    }

    /// The watched address under the present registers.
    const fn watch(&self) -> Watch {
        Watch {
            address: (self.s.registers[register::WATCH] as u32) << 2,
            armed: self.control() & control::INTERRUPT != 0,
            hit: false,
        }
    }

    /// Compares the transfer address with the watched one.
    fn check_transfer(&mut self) {
        let mut watch = self.watch();
        watch.check(self.s.transfer);
        self.s.interrupt |= watch.hit;
    }

    /// Stores one halfword at the transfer address.
    fn store(&mut self, value: u16, memory: &mut SoundMemory) {
        self.check_transfer();
        memory.set(self.s.transfer as usize, value);
        self.s.transfer = (self.s.transfer + 1) & ADDRESS;
    }

    /// Takes one word of a DMA transfer to sound memory (note 2).
    pub fn dma_write(&mut self, word: u32, memory: &mut SoundMemory) {
        self.store(word as u16, memory);
        self.store((word >> 16) as u16, memory);
        self.check_transfer();
    }

    /// Gives one word of a DMA transfer from sound memory (note 2).
    pub fn dma_read(&mut self, memory: &SoundMemory) -> u32 {
        let [low, high] = [(); 2].map(|()| {
            self.check_transfer();
            let value = memory.get(self.s.transfer as usize);
            self.s.transfer = (self.s.transfer + 1) & ADDRESS;
            u32::from(value)
        });
        self.check_transfer();
        low | (high << 16)
    }

    /// Produces one output sample, left and right, and advances the chip
    /// by 1/44100 s. `disc` and `expansion` are the two digital inputs.
    pub fn step(
        &mut self,
        memory: &mut SoundMemory,
        disc: [i16; 2],
        expansion: [i16; 2],
    ) -> [i16; 2] {
        let control = self.control();
        self.s.mode = (control & 0x3f) as u8;
        if self.transfer_mode() == 1 {
            let queued = usize::from(self.s.queued);
            let queue = self.s.queue;
            for &value in queue.iter().take(queued) {
                self.store(value, memory);
            }
            self.s.queued = 0;
            self.check_transfer();
        }

        let mut watch = self.watch();
        let (mut dry, mut wet, captured) = self.step_voices(memory, &mut watch);
        if control & control::UNMUTE == 0 {
            dry = [0; 2];
            wet = [0; 2];
        }
        self.capture(memory, &mut watch, disc, captured);

        let inputs = [
            (disc, register::DISC_VOLUME, 1, 4),
            (expansion, register::EXPANSION_VOLUME, 2, 8),
        ];
        for (input, volume, enabled, echoed) in inputs {
            if control & enabled == 0 {
                continue;
            }
            let factors = &self.s.registers[volume..volume + 2];
            let mut scaled = [0; 2];
            for ((scaled, sample), &factor) in scaled.iter_mut().zip(input).zip(factors) {
                *scaled = (i32::from(sample) * i32::from(factor as i16)) >> 15;
            }
            add(&mut dry, scaled);
            if control & echoed != 0 {
                add(&mut wet, scaled);
            }
        }
        self.step_noise();

        let echo = self.s.reverb.step(
            wet.map(saturate),
            &self.s.registers[register::REVERB..],
            u32::from(self.s.registers[register::REVERB_BASE]) << 2,
            control & control::REVERB != 0,
            memory,
            &mut watch,
        );
        self.s.interrupt |= watch.hit;

        let mut output = [0; 2];
        for (side, output) in output.iter_mut().enumerate() {
            let factor = i32::from(self.s.registers[register::REVERB_VOLUME + side] as i16);
            let sum = saturate(dry[side] + ((echo[side] * factor) >> 15));
            let volume = &mut self.s.main[side];
            *output = saturate(volume.apply(i32::from(sum)));
            volume.step(self.s.registers[register::MAIN_VOLUME + side]);
        }
        output
    }

    /// Runs all voices. Returns the mix, the part that goes to the reverb
    /// unit and the output of voices 1 and 3.
    fn step_voices(
        &mut self,
        memory: &mut SoundMemory,
        watch: &mut Watch,
    ) -> ([i32; 2], [i32; 2], [i32; 2]) {
        let modulated = self.flags(register::MODULATE) & !1;
        let noisy = self.flags(register::NOISE);
        let echoed = self.flags(register::TO_REVERB);
        let enabled = self.control() & control::ENABLE != 0;
        let s = &mut self.s;
        let (mut dry, mut wet, mut captured) = ([0; 2], [0; 2], [0; 2]);
        let mut previous = 0;
        for (number, voice) in s.voices.iter_mut().enumerate() {
            let bit = 1 << number;
            let registers = &s.registers[number * 8..number * 8 + 8];
            let output = voice.step(
                registers,
                memory,
                watch,
                (noisy & bit != 0).then_some(s.noise as i16),
                (modulated & bit != 0).then_some(previous),
            );
            previous = output.mono;
            if output.ended {
                s.ended |= bit;
            }
            if number == 1 || number == 3 {
                captured[number / 2] = output.mono;
            }
            add(&mut dry, output.sides);
            if echoed & bit != 0 {
                add(&mut wet, output.sides);
            }
            if s.key_off & bit != 0 {
                voice.stop();
            }
            if s.key_on & bit != 0 {
                voice.start(registers);
                s.ended &= !bit;
            }
            if !enabled {
                voice.envelope.cut();
            }
        }
        s.key_on = 0;
        s.key_off = 0;
        (dry, wet, captured)
    }

    /// Writes the four capture buffers (note 10).
    fn capture(
        &mut self,
        memory: &mut SoundMemory,
        watch: &mut Watch,
        disc: [i16; 2],
        voices: [i32; 2],
    ) {
        let watched = self.s.registers[register::MEMORY] & 0xc != 0;
        let values = [
            disc[0] as u16,
            disc[1] as u16,
            voices[0] as u16,
            voices[1] as u16,
        ];
        for (buffer, value) in (0..).zip(values) {
            let at = buffer * 0x200 + u32::from(self.s.capture);
            if watched {
                watch.check(at);
            }
            memory.set(at as usize, value);
        }
        self.s.capture = (self.s.capture + 1) % 0x200;
    }

    /// Advances the noise generator (note 11).
    const fn step_noise(&mut self) {
        let rate = (self.control() >> 8) & 0x3f;
        let clock = self.s.noise_clock;
        self.s.noise_clock = clock.wrapping_add(1);
        if rate < 0x3c {
            // One eighth of the period, as a power of two.
            let eighth = 14 - (rate >> 2);
            // The eighths that start with a new value.
            let starts = match rate & 3 {
                0 => 0b0101_0101,
                1 => 0b0101_0111,
                2 => 0b0111_0111,
                _ => 0b0111_1111,
            };
            let inside = clock & ((1 << eighth) - 1) != 0;
            if inside || (starts >> ((clock >> eighth) & 7)) & 1 == 0 {
                return;
            }
        }
        let noise = self.s.noise;
        let parity = ((noise >> 15) ^ (noise >> 12) ^ (noise >> 11) ^ (noise >> 10) ^ 1) & 1;
        self.s.noise = (noise << 1) | parity;
    }
}

/// Adds a stereo pair to a sum.
fn add(sum: &mut [i32; 2], pair: [i32; 2]) {
    for (sum, value) in sum.iter_mut().zip(pair) {
        *sum += value;
    }
}
