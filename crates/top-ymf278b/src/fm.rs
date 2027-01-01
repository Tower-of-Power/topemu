// SPDX-License-Identifier: MPL-2.0
//! Thirty-six FM operators in eighteen channels.
//! See behaviour notes 12 to 18 in the crate header.

use top_state::{pod_enum, pod_struct};
use top_synth::envelope;
use top_synth::fm::{EXPONENT, LOG_SINE};

pub(crate) const OPERATORS: usize = 36;
pub(crate) const CHANNELS: usize = 18;
/// Largest envelope loss, in 3/32 dB steps.
pub(crate) const LOSS_MAX: u16 = 0x3ff;
/// Phase of ten whole and ten fraction bits.
const PHASE_MASK: u32 = (1 << 20) - 1;
const NOISE_MASK: u32 = (1 << 23) - 1;
/// Updates in one turn of the tremolo.
const TREMOLO_TURN: u64 = 210 * 64;

/// Operators whose phase also shapes other rhythm sounds.
const HIGH_HAT: usize = 13;
const TOM: usize = 14;
const SNARE: usize = 16;
const CYMBAL: usize = 17;
/// Rhythm key bits of register BD with the operators they key.
const RHYTHM_KEYS: [(u8, usize); 6] = [
    (0x10, 12),
    (0x10, 15),
    (0x08, SNARE),
    (0x04, TOM),
    (0x02, CYMBAL),
    (0x01, HIGH_HAT),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum Stage {
    Off,
    Attack,
    Decay,
    Sustain,
    Release,
}

pod_enum!(Stage: u8 { Off = 0, Attack = 1, Decay = 2, Sustain = 3, Release = 4 });

/// The FM registers, read by operator or channel.
#[derive(Clone, Copy)]
struct Registers<'a>(&'a [u8; 512]);

impl Registers<'_> {
    fn operator(self, base: usize, operator: usize) -> u8 {
        let (bank, index) = (operator / 18, operator % 18);
        self.0[0x100 * bank + base + 8 * (index / 6) + index % 6]
    }

    fn channel(self, base: usize, channel: usize) -> u8 {
        self.0[0x100 * (channel / 9) + base + channel % 9]
    }

    fn rhythm(self) -> bool {
        self.0[0xbd] & 0x20 != 0
    }

    /// Whether `channel` is the first of a four-operator pair.
    fn leads(self, channel: usize) -> bool {
        let index = channel % 9;
        index < 3 && self.0[0x104] >> (channel / 9 * 3 + index) & 1 != 0
    }

    /// Channel that gives `channel` its pitch and its key.
    fn lead(self, channel: usize) -> usize {
        if matches!(channel % 9, 3..=5) && self.leads(channel - 3) {
            channel - 3
        } else {
            channel
        }
    }

    /// Key input of an operator: its channel, or a rhythm key.
    fn keyed(self, operator: usize) -> bool {
        let lead = self.lead(channel_of(operator));
        let rhythm = RHYTHM_KEYS
            .iter()
            .any(|&(bit, target)| target == operator && self.0[0xbd] & bit != 0);
        self.channel(0xb0, lead) & 0x20 != 0 || (self.rhythm() && rhythm)
    }

    fn voice(self, operator: usize) -> Voice {
        let lead = self.lead(channel_of(operator));
        let high = self.channel(0xb0, lead);
        let number = u16::from_be_bytes([high & 3, self.channel(0xa0, lead)]);
        let block = high >> 2 & 7;
        let low_bit = number >> (if self.0[8] & 0x40 == 0 { 9 } else { 8 }) & 1;
        Voice {
            control: self.operator(0x20, operator),
            level: self.operator(0x40, operator),
            attack: self.operator(0x60, operator),
            sustain: self.operator(0x80, operator),
            number,
            block,
            code: 2 * block + u8::from(low_bit != 0),
        }
    }
}

/// Channel of an operator. Each group of six holds three channels.
const fn channel_of(operator: usize) -> usize {
    operator / 6 * 3 + operator % 3
}

/// First and second operator of a channel.
const fn operators_of(channel: usize) -> [usize; 2] {
    let first = channel / 3 * 6 + channel % 3;
    [first, first + 3]
}

/// Settings of one operator, with the pitch of its channel.
pub(crate) struct Voice {
    pub(crate) control: u8,
    pub(crate) level: u8,
    pub(crate) attack: u8,
    pub(crate) sustain: u8,
    /// Ten bits.
    pub(crate) number: u16,
    pub(crate) block: u8,
    /// Key code: the block and one bit of the number.
    pub(crate) code: u8,
}

impl Voice {
    pub(crate) fn rate(&self, register: u8) -> u8 {
        let code = register & 15;
        if code == 0 {
            return 0;
        }
        let correction = if self.control & 0x10 == 0 {
            self.code >> 2
        } else {
            self.code
        };
        (4 * code + correction).min(63)
    }

    fn sustain_loss(&self) -> u16 {
        match self.sustain >> 4 {
            15 => 31 << 5,
            code => u16::from(code) << 5,
        }
    }

    /// Phase gained in one update. `bend` is the vibrato in eighths.
    pub(crate) fn step(&self, bend: i32) -> u32 {
        let bend = if self.control & 0x40 == 0 { 0 } else { bend };
        let number = u32::from(self.number);
        let offset = (bend * i32::from(self.number >> 7)) >> 1;
        let number = (4 * number).wrapping_add_signed(offset) & 0xfff;
        let halves = [
            1, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 20, 24, 24, 30, 30_u32,
        ][usize::from(self.control & 15)];
        (((number << self.block) >> 2) * halves) >> 1
    }

    /// Loss of the total level and the key scaling.
    pub(crate) fn fixed_loss(&self) -> u16 {
        let scaling = match self.level >> 6 {
            0 => 0,
            code => {
                let top = [
                    0, 24, 32, 37, 40, 43, 45, 47, 48, 50, 51, 52, 53, 54, 55, 56_u16,
                ][usize::from(self.number >> 6)];
                let base = top.saturating_sub(8 * u16::from(7 - self.block));
                // Codes 1 and 2 are 3 and 1.5 dB per octave, in that order.
                base << [0, 2, 1, 3][usize::from(code)]
            }
        };
        8 * u16::from(self.level & 0x3f) + scaling
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Operator {
    pub(crate) phase: u32,
    pub(crate) level: u16,
    pub(crate) stage: Stage,
    pub(crate) keyed: bool,
    /// Waveform taken over at the last write of its register.
    pub(crate) wave: u8,
}

pod_struct!(Operator {
    1 => phase: u32 => 0..1_048_576,
    2 => level: u16 => 0..1024,
    3 => stage: Stage,
    4 => keyed: bool,
    5 => wave: u8 => 0..8,
});

impl Operator {
    const RESET: Self = Self {
        phase: 0,
        level: LOSS_MAX,
        stage: Stage::Off,
        keyed: false,
        wave: 0,
    };

    fn set_key(&mut self, keyed: bool, voice: &Voice) {
        if keyed && !self.keyed {
            self.phase = 0;
            self.stage = Stage::Attack;
            if voice.rate(voice.attack >> 4) >= 62 {
                self.level = 0;
            }
        } else if self.keyed && !keyed && self.stage != Stage::Off {
            self.stage = Stage::Release;
        }
        self.keyed = keyed;
    }

    /// One envelope step, where `count` is the number of updates completed.
    fn clock_envelope(&mut self, voice: &Voice, count: u64) {
        if self.stage == Stage::Attack && self.level == 0 {
            self.stage = Stage::Decay;
        }
        if self.stage == Stage::Decay && self.level >= voice.sustain_loss() {
            self.stage = Stage::Sustain;
        }
        let rate = match self.stage {
            Stage::Off => return,
            Stage::Attack => voice.rate(voice.attack >> 4),
            Stage::Decay => voice.rate(voice.attack),
            Stage::Sustain if voice.control & 0x20 != 0 => return,
            Stage::Sustain | Stage::Release => voice.rate(voice.sustain),
        };
        let quarter = rate >> 2;
        // The instant attack rates only act on a key edge.
        if quarter == 0 || (self.stage == Stage::Attack && rate >= 62) {
            return;
        }
        let shift = 11_u8.saturating_sub(quarter);
        if count & ((1 << shift) - 1) != 0 {
            return;
        }
        let index = u8::try_from((count >> shift) & 7).expect("three bits");
        let increment = match quarter {
            1..=11 => u16::from(envelope::moves(rate, index)),
            12..=14 => (1 + u16::from(envelope::doubles(rate, index))) << (quarter - 12),
            _ => 8,
        };
        if self.stage == Stage::Attack {
            self.level -= ((self.level + 1) * increment).div_ceil(16);
            return;
        }
        self.level = (self.level + increment).min(LOSS_MAX);
        if self.level == LOSS_MAX {
            self.stage = Stage::Off;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Channel {
    /// Last two outputs of the first operator, newest first.
    pub(crate) history: [i16; 2],
    /// Outputs A to D in bits 0 to 3, taken over at the last write.
    pub(crate) outputs: u8,
}

pod_struct!(Channel {
    1 => history: [i16; 2],
    2 => outputs: u8 => 0..16,
});

/// Loss in 1/256 of 6 dB and sign of a waveform at a ten-bit phase. None is zero
/// amplitude.
pub(crate) fn waveform(wave: u8, phase: u32) -> Option<(u32, bool)> {
    let second_half = phase & 0x200 != 0;
    let sine = |phase: u32| {
        let [low, ..] = phase.to_le_bytes();
        let quarter = if phase & 0x100 == 0 { low } else { !low };
        u32::from(LOG_SINE[usize::from(quarter)])
    };
    let position = phase & 0x1ff;
    match wave {
        0 => Some((sine(phase), second_half)),
        1 => (!second_half).then(|| (sine(phase), false)),
        2 => Some((sine(phase), false)),
        3 => (phase & 0x100 == 0).then(|| (sine(phase), false)),
        4 => (!second_half).then(|| (sine(2 * phase), phase & 0x100 != 0)),
        5 => (!second_half).then(|| (sine(2 * phase), false)),
        6 => Some((0, second_half)),
        _ if second_half => Some((8 * (0x1ff - position), true)),
        _ => Some((8 * position, false)),
    }
}

/// Everything the output of an operator depends on besides its modulation.
struct Sound<'a> {
    registers: Registers<'a>,
    operators: &'a [Operator; OPERATORS],
    tremolo: u16,
}

impl Sound<'_> {
    fn phase(&self, operator: usize) -> u32 {
        self.operators[operator].phase >> 10
    }

    /// Output of an operator at a given ten-bit phase.
    fn at(&self, operator: usize, phase: u32) -> i32 {
        let state = &self.operators[operator];
        if state.stage == Stage::Off {
            return 0;
        }
        let Some((shape, negative)) = waveform(state.wave, phase & 0x3ff) else {
            return 0;
        };
        let voice = self.registers.voice(operator);
        let tremolo = if voice.control & 0x80 == 0 {
            0
        } else {
            self.tremolo
        };
        let loss = (state.level + voice.fixed_loss() + tremolo).min(LOSS_MAX);
        let log = 4 * u32::from(loss) + shape;
        if log >= 13 << 8 {
            return 0;
        }
        let [fine, octaves, ..] = log.to_le_bytes();
        let amplitude = (4 * i32::from(EXPONENT[usize::from(fine)])) >> octaves;
        if negative { !amplitude } else { amplitude }
    }

    /// Output of an operator at its own phase plus `modulation`.
    fn modulated(&self, operator: usize, modulation: i32) -> i32 {
        self.at(
            operator,
            self.phase(operator).wrapping_add_signed(modulation),
        )
    }

    fn silent(&self, channel: usize) -> bool {
        operators_of(channel)
            .iter()
            .all(|&operator| self.operators[operator].stage == Stage::Off)
    }

    /// The four operators of the pair led by `channel`, split by the channel
    /// whose output carries them. `first` is the output of the first operator.
    fn four(&self, channel: usize, first: i32, additive: [bool; 2]) -> [i32; 2] {
        let [_, second] = operators_of(channel);
        let [third, fourth] = operators_of(channel + 3);
        let modulate = |operator: usize, by: i32| self.modulated(operator, by >> 1);
        match additive {
            [false, false] => {
                let chain = modulate(third, modulate(second, first));
                [0, modulate(fourth, chain)]
            }
            [false, true] => [
                modulate(second, first),
                modulate(fourth, modulate(third, 0)),
            ],
            [true, false] => {
                let chain = modulate(third, modulate(second, 0));
                [first, modulate(fourth, chain)]
            }
            [true, true] => {
                let chain = modulate(third, modulate(second, 0));
                [first, chain + modulate(fourth, 0)]
            }
        }
    }

    /// Channels 7 and 8 in rhythm mode, before the gain of two.
    fn percussion(&self, noise: u32) -> [i32; 2] {
        let hat = self.phase(HIGH_HAT);
        let cymbal = self.phase(CYMBAL);
        let select = ((hat >> 2 ^ hat >> 7) | hat >> 3 | (cymbal >> 5 ^ cymbal >> 3)) & 1;
        let hat_phase = select << 9 | 0xd0 >> (2 * (noise ^ select));
        let snare_phase = (0x100 << (hat >> 8 & 1)) ^ noise << 8;
        [
            self.at(HIGH_HAT, hat_phase) + self.at(SNARE, snare_phase),
            self.modulated(TOM, 0) + self.at(CYMBAL, 0x100 | select << 9),
        ]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Fm {
    pub(crate) operators: [Operator; OPERATORS],
    pub(crate) channels: [Channel; CHANNELS],
    pub(crate) noise: u32,
    /// Sums on outputs A to D after the latest update.
    pub(crate) output: [i32; 4],
}

pod_struct!(Fm {
    1 => operators: [Operator; 36],
    2 => channels: [Channel; 18],
    3 => noise: u32 => 0..8_388_608,
    4 => output: [i32; 4],
});

impl Fm {
    pub(crate) const RESET: Self = Self {
        operators: [Operator::RESET; OPERATORS],
        channels: [Channel {
            history: [0; 2],
            outputs: 3,
        }; CHANNELS],
        noise: 1,
        output: [0; 4],
    };

    pub(crate) fn valid(&self) -> bool {
        // Eighteen channels of at most two full operators, rhythm included.
        let range = -0x10_0000..=0x10_0000;
        (1..=NOISE_MASK).contains(&self.noise)
            && self.output.iter().all(|sum| range.contains(sum))
            && self.channels.iter().all(|channel| channel.outputs < 16)
            && self.operators.iter().all(|operator| {
                operator.phase <= PHASE_MASK
                    && operator.level <= LOSS_MAX
                    && operator.wave < 8
                    && (operator.stage != Stage::Off || operator.level == LOSS_MAX)
            })
    }

    /// Take over a register that was just stored in `registers`.
    pub(crate) fn written(&mut self, registers: &[u8; 512], register: usize) {
        let data = registers[register];
        let opl3 = registers[0x105] & 1 != 0;
        let (bank, low) = (register >> 8, register & 0xff);
        match low {
            0xe0..=0xf5 if low & 7 < 6 => {
                let index = (low & 0x1f) / 8 * 6 + (low & 7);
                self.operators[18 * bank + index].wave = data & if opl3 { 7 } else { 3 };
            }
            0xc0..=0xc8 => {
                self.channels[9 * bank + (low & 15)].outputs = if opl3 { data >> 4 } else { 3 };
            }
            0xb0..=0xb8 | 0xbd | 0x04 => {
                let registers = Registers(registers);
                for (index, operator) in self.operators.iter_mut().enumerate() {
                    let keyed = registers.keyed(index);
                    if keyed != operator.keyed {
                        operator.set_key(keyed, &registers.voice(index));
                    }
                }
            }
            _ => {}
        }
    }

    /// Update number `index`, counting from zero.
    pub(crate) fn update(&mut self, registers: &[u8; 512], index: u64) {
        let depth = registers[0xbd];
        let registers = Registers(registers);
        let vibrato = vibrato(index, depth & 0x40 != 0);
        for (number, operator) in self.operators.iter_mut().enumerate() {
            if operator.stage == Stage::Off && !matches!(number, HIGH_HAT | CYMBAL) {
                continue;
            }
            let voice = registers.voice(number);
            operator.clock_envelope(&voice, index + 1);
            operator.phase = (operator.phase + voice.step(vibrato)) & PHASE_MASK;
        }
        let noise = self.noise >> 22;
        let feedback = (noise ^ self.noise >> 8 ^ self.noise >> 7 ^ self.noise) & 1;
        self.noise = (self.noise << 1 | feedback) & NOISE_MASK;

        let sound = Sound {
            registers,
            operators: &self.operators,
            tremolo: tremolo(index, depth & 0x80 != 0),
        };
        let mut sums = [0; 4];
        let mut add = |outputs: u8, sample: i32| {
            for (bit, sum) in sums.iter_mut().enumerate() {
                if outputs >> bit & 1 != 0 {
                    *sum += sample;
                }
            }
        };
        let rhythm = registers.rhythm();
        for channel in 0..CHANNELS {
            if registers.lead(channel) != channel || (rhythm && matches!(channel, 7 | 8)) {
                continue;
            }
            let four = registers.leads(channel);
            let history = self.channels[channel].history;
            if history == [0; 2] && sound.silent(channel) && (!four || sound.silent(channel + 3)) {
                continue;
            }
            let control = registers.channel(0xc0, channel);
            let additive = control & 1 != 0;
            let modulation = match control >> 1 & 7 {
                0 => 0,
                depth => (i32::from(history[0]) + i32::from(history[1])) >> (10 - depth),
            };
            let [first, second] = operators_of(channel);
            let output = sound.modulated(first, modulation);
            self.channels[channel].history =
                [i16::try_from(output).expect("fourteen bits"), history[0]];
            let outputs = self.channels[channel].outputs;
            if four {
                let other = registers.channel(0xc0, channel + 3) & 1 != 0;
                let [own, paired] = sound.four(channel, output, [additive, other]);
                add(outputs, own);
                add(self.channels[channel + 3].outputs, paired);
            } else if rhythm && channel == 6 {
                let by = if additive { 0 } else { output >> 1 };
                add(outputs, 2 * sound.modulated(second, by));
            } else if additive {
                add(outputs, output + sound.modulated(second, 0));
            } else {
                add(outputs, sound.modulated(second, output >> 1));
            }
        }
        if rhythm {
            let [seventh, eighth] = sound.percussion(noise);
            add(self.channels[7].outputs, 2 * seventh);
            add(self.channels[8].outputs, 2 * eighth);
        }
        self.output = sums;
    }
}

/// Vibrato at an update, in eighths of the largest bend.
pub(crate) fn vibrato(index: u64, deep: bool) -> i32 {
    let step = usize::try_from(index >> 10 & 7).expect("three bits");
    [8, 4, 0, -4, -8, -4, 0, 4][step] >> u8::from(!deep)
}

/// Tremolo loss at an update, in 3/32 dB steps.
pub(crate) fn tremolo(index: u64, deep: bool) -> u16 {
    let position = index % TREMOLO_TURN;
    let height = if position < TREMOLO_TURN / 2 {
        position
    } else {
        TREMOLO_TURN + 63 - position
    };
    u16::try_from(height >> if deep { 7 } else { 9 }).expect("at most 52")
}
