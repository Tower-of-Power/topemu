// SPDX-License-Identifier: MPL-2.0
//! The 6502 side: address decoder, the sound chips, their mixer and the
//! EEPROM (lib.rs, sound map and "Sound").

use top_6502::{Cpu, Direction, GrantPins, Lines, M6502, Registers};
use top_pokey::{Pokey, PotInput};
use top_state::{MemBlock, MemClass, MemId, Pod};
use top_tms5220::Tms5220;
use top_ym2151::Ym2151;

use crate::{
    SAMPLE,
    bus::{COMMAND_READ, Hardware, RESPONSE_WRITTEN},
    state::ram,
};

/// Half a 6502 cycle, which is one clock of the YM2151.
pub(crate) const HALF_CLOCK: u64 = 1408;
/// 20 MHz / 81,920 (U-6543).
pub(crate) const INTERRUPT: u64 = 20_643_840;

/// Clocks of the YM2151 per stereo sample.
const MUSIC_FRAME: u8 = 64;
const SPEECH_FAST: u8 = 0x20;
/// Time constant of the output coupling, in samples, as a power of two.
const COUPLING: i32 = 10;
/// Conductances against the 50 kilohm source, scaled by 65,536.
const R100K: u32 = 32_768;
const R47K: u32 = 69_719;
const R22K: u32 = 148_945;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct SoundRegisters {
    #[id(1)]
    pub(crate) irq: bool,
    #[id(2)]
    pub(crate) enabled: bool,
    /// Lamps, LETA resolution and speech clock.
    #[id(3)]
    pub(crate) latch: u8,
    #[id(4)]
    pub(crate) coin_counters: u8,
    #[id(5)]
    mixer: u8,
    /// Level of the YM2151 since its last frame.
    #[id(6)]
    music: [i16; 2],
    /// Level times clocks since the last sample: music, then the POKEYs.
    #[id(7)]
    areas: [i32; 4],
    /// The last clock edge of the speech chip.
    #[id(8)]
    pub(crate) speech_at: u64,
    #[id(9)]
    coupling: [i32; 2],
}

impl SoundRegisters {
    const fn new() -> Self {
        Self {
            irq: false,
            enabled: false,
            latch: 0,
            coin_counters: 0,
            mixer: 0,
            music: [0; 2],
            areas: [0; 4],
            speech_at: 0,
            coupling: [0; 2],
        }
    }

    /// Ticks in a clock of the speech chip: 625 or 833.3 kHz.
    const fn speech_clock(&self) -> u64 {
        if self.latch & SPEECH_FAST == 0 {
            8064
        } else {
            6048
        }
    }

    /// `now` is the last tick before the cut.
    pub(crate) fn valid(&self, now: u64, speech: bool) -> bool {
        let area = (SAMPLE / HALF_CLOCK + 1) << 15;
        let speech_at = if speech {
            self.speech_at <= now && now - self.speech_at < self.speech_clock()
        } else {
            self.speech_at == 0
        };
        speech_at
            && self.coin_counters < 4
            && self
                .areas
                .iter()
                .all(|sum| u64::from(sum.unsigned_abs()) <= area)
            && self
                .coupling
                .iter()
                .all(|level| level.unsigned_abs() < 1 << 28)
    }
}

pub(crate) struct Sound {
    pub cpu: Cpu<M6502>,
    pub pokeys: [Pokey; 2],
    pub music: Ym2151,
    pub speech: Tms5220,
    pub registers: SoundRegisters,
    pub work: MemBlock,
    pub eeprom: MemBlock,
}

/// Gain of a mixer stage in Q15. A 0 in the mixer register connects the
/// resistor to ground.
fn gain(mixer: u8, resistors: &[(u8, u32)]) -> i32 {
    let load: u32 = resistors
        .iter()
        .filter(|(bit, _)| mixer & bit == 0)
        .map(|(_, conductance)| conductance)
        .sum();
    i32::try_from((1 << 31) / (65_536 + load)).unwrap_or(0)
}

impl Sound {
    pub(crate) fn new(dips: [u8; 2], eeprom: &[u8; 512]) -> Self {
        let mut kept = MemBlock::new(
            MemId {
                path: [3, 0, 0, 0],
                key: 1,
            },
            MemClass::Durable,
            eeprom.len(),
        );
        assert!(kept.write(0, eeprom));
        let mut cpu = Cpu::new(Registers::ZERO);
        cpu.reset(true);
        Self {
            cpu,
            pokeys: dips.map(|bank| {
                let mut pokey = Pokey::new();
                // A closed switch grounds the pin, which keeps it below
                // the threshold.
                pokey.set_pot_inputs(core::array::from_fn(|bit| {
                    PotInput::Level(bank >> bit & 1 == 0)
                }));
                pokey
            }),
            music: Ym2151::default(),
            speech: Tms5220::new(),
            registers: SoundRegisters::new(),
            work: ram(1, 7, 0x1000),
            eeprom: kept,
        }
    }

    /// Runs the sound chips up to and including `at`.
    ///
    /// A stop for the debugger can ask for a tick that the chips have passed.
    /// Nothing runs then, and the debugger repeats the run.
    pub(crate) fn settle(&mut self, at: u64, speech: bool) {
        let clocks = at / HALF_CLOCK;
        let elapsed = clocks.saturating_sub(self.pokeys[0].half_clock());
        if elapsed != 0 {
            let (music, effects) = self.registers.areas.split_at_mut(2);
            for (pokey, area) in self.pokeys.iter_mut().zip(effects) {
                advance_pokey(pokey, clocks, area);
            }
            if self.registers.enabled {
                let mut left = elapsed;
                while left != 0 {
                    let frame = MUSIC_FRAME - self.music.frame_phase();
                    let step = u8::try_from(left).map_or(frame, |left| left.min(frame));
                    for (area, level) in music.iter_mut().zip(self.registers.music) {
                        *area += i32::from(level) * i32::from(step);
                    }
                    let levels = &mut self.registers.music;
                    self.music.advance(u64::from(step), |frame| *levels = frame);
                    left -= u64::from(step);
                }
            }
        }
        if speech {
            let clock = self.registers.speech_clock();
            let clocks = at.saturating_sub(self.registers.speech_at) / clock;
            self.registers.speech_at += clocks * clock;
            self.speech.advance(u32::try_from(clocks).unwrap_or(0));
        }
    }

    /// The output for the sample period that ends at `at`, already settled.
    pub(crate) fn sample(&mut self, at: u64, speech: bool) -> [i16; 2] {
        let registers = &mut self.registers;
        let before = at.saturating_sub(SAMPLE) / HALF_CLOCK;
        let clocks = i32::try_from(at / HALF_CLOCK - before).unwrap_or(1).max(1);
        let level = core::mem::take(&mut registers.areas).map(|area| area / clocks);
        let mixer = registers.mixer;
        let music = gain(mixer, &[(1, R100K), (2, R47K), (4, R22K)]) * 60 / 100;
        let effects = gain(mixer, &[(8, R47K), (16, R22K)]) * 135 / 100;
        let voice = gain(mixer, &[(32, R100K), (64, R47K), (128, R22K)]) * 75 / 100;
        let words = if speech {
            (i32::from(self.speech.output()) * voice) >> 15
        } else {
            0
        };
        core::array::from_fn(|side| {
            // The DAC of a POKEY pulls its pin down.
            let sum = ((level[side] * music) >> 15) - ((level[side + 2] * effects) >> 15) + words;
            let coupling = &mut registers.coupling[side];
            *coupling += sum - (*coupling >> COUPLING);
            let output = sum - (*coupling >> COUPLING);
            i16::try_from(output.clamp(-32_768, 32_767)).unwrap_or(0)
        })
    }

    fn enable(&mut self, enabled: bool) {
        if self.registers.enabled == enabled {
            return;
        }
        self.registers.enabled = enabled;
        if enabled {
            self.speech = Tms5220::new();
            self.registers.mixer = 0;
        } else {
            self.music.reset();
            self.registers.music = [0; 2];
        }
    }
}

fn advance_pokey(pokey: &mut Pokey, until: u64, area: &mut i32) {
    loop {
        let left = until - pokey.half_clock();
        if left == 0 {
            return;
        }
        let level = i32::from(pokey.audio().mixed);
        let (span, quiet) = pokey.constant_half_clocks();
        let step = u16::try_from(left).map_or(span, |left| left.min(span));
        if step == 0 {
            pokey.clock_half(|_| (false, false));
            *area += level;
        } else {
            pokey.advance_constant(step, quiet);
            *area += level * i32::from(step);
        }
    }
}

impl Hardware {
    /// Writing the reset latch also clears the three other sound latches.
    pub(crate) fn reset_sound(&mut self, at: u64, asserted: bool) {
        self.sound.settle(at, self.config.speech);
        self.sound.cpu.reset(asserted);
        self.sound.enable(false);
        self.sound.registers.coin_counters = 0;
        self.sound.registers.latch = 0;
    }

    /// One bus cycle of the 6502.
    pub(crate) fn sound_cycle(&mut self, at: u64) {
        let Some(cycle) = self.sound.cpu.proposal() else {
            return;
        };
        let address = cycle.pin_address;
        let data = match cycle.direction {
            Direction::Read => self.sound_read(at, address),
            Direction::Write(data) => {
                self.sound_write(at, address, data);
                data
            }
        };
        let lines = Lines {
            irq_low: self.sound.registers.irq,
            nmi_low: self.main.command_pending,
            so_low: false,
        };
        let done =
            self.sound
                .cpu
                .complete_uninterrupted(cycle.id, data, lines, GrantPins::RELEASED);
        debug_assert!(done.is_ok());
    }

    pub(crate) fn sound_read(&mut self, at: u64, address: u16) -> u8 {
        let register = address < 0x4000 && address & 0x1fff >= 0x1800;
        if register && matches!(address >> 4 & 7, 0 | 3..=5) {
            self.sound.settle(at, self.config.speech);
        }
        let data = self.look_sound(address);
        if register && address >> 4 & 7 == 6 {
            self.main.command_pending = false;
            self.main.latch(COMMAND_READ);
        }
        data
    }

    /// The byte that answers at an address, with the sound chips as they
    /// are. It changes nothing.
    pub(crate) fn look_sound(&self, address: u16) -> u8 {
        if address >= 0x4000 {
            return self.rom.sound[usize::from(address - 0x4000)];
        }
        let offset = usize::from(address & 0x1fff);
        match offset {
            0..0x1000 => self.sound.work.bytes()[offset],
            0x1000..0x1800 => self.sound.eeprom.bytes()[offset & 0x1ff],
            _ => self.look_sound_register(address),
        }
    }

    fn look_sound_register(&self, address: u16) -> u8 {
        let register = address.to_le_bytes()[0] & 0x0f;
        match address >> 4 & 7 {
            0 | 3 => self.sound.pokeys[usize::from(address >> 5 & 1)].read(register),
            1 => self.inputs.counters[usize::from(address & 3)],
            4 => {
                let busy = !self.config.speech || !self.sound.speech.is_ready();
                u8::from(self.main.command_pending)
                    | u8::from(self.main.response_pending) << 1
                    | u8::from(busy) << 2
                    | u8::from(!self.self_test()) << 4
                    | self.inputs.coins & 0xe0
            }
            5 => self.sound.music.read(register),
            6 => self.main.command,
            _ => 0,
        }
    }

    pub(crate) fn sound_write(&mut self, at: u64, address: u16, data: u8) {
        let offset = usize::from(address & 0x1fff);
        match offset {
            _ if address >= 0x4000 => {}
            0..0x1000 => assert!(self.sound.work.set(offset, data)),
            0x1000..0x1800 => assert!(self.sound.eeprom.set(offset & 0x1ff, data)),
            _ => self.write_sound_register(at, address, data),
        }
    }

    fn write_sound_register(&mut self, at: u64, address: u16, data: u8) {
        let register = address.to_le_bytes()[0] & 0x0f;
        match address >> 4 & 7 {
            0 | 3 => {
                self.sound.settle(at, self.config.speech);
                self.sound.pokeys[usize::from(address >> 5 & 1)].write(register, data);
            }
            5 => {
                self.sound.settle(at, self.config.speech);
                if self.sound.registers.enabled {
                    self.sound.music.write(register, data);
                }
            }
            7 => {
                self.sound.settle(at, self.config.speech);
                self.set_sound_latch(register, data);
            }
            _ => {}
        }
    }

    fn set_sound_latch(&mut self, register: u8, data: u8) {
        let sound = &mut self.sound;
        match register >> 1 {
            0 => sound.speech.set_data(data),
            1 => sound.speech.set_write_strobe(register & 1 != 0),
            2 => {
                self.main.response = data;
                self.main.response_pending = true;
                self.main.latch(RESPONSE_WRITTEN);
            }
            3 => sound.registers.coin_counters = data & 3,
            4 => sound.registers.irq = false,
            5 => sound.registers.mixer = data,
            6 => sound.registers.latch = data,
            _ => sound.enable(data & 1 != 0),
        }
    }
}
