// SPDX-License-Identifier: MPL-2.0
//! Four-channel, sample-level FM (OPNB spec §2).
use crate::{
    StemMask,
    adpcm::pan_add,
    arithmetic::{PHASE_MASK, key_code, operator_sample, phase_increment},
    inspect::{
        FmChannelSnapshot, FmEnvelopeStage, FmOperatorSnapshot, FmPitchSnapshot, LfoSnapshot,
    },
};
use top_state::{pod_enum, pod_struct};

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Stage {
    Attack,
    Decay,
    Sustain,
    Release,
}

pod_enum!(Stage: u8 { Attack = 0, Decay = 1, Sustain = 2, Release = 3 });

#[derive(Clone, Copy)]
struct Operator {
    phase: u32,
    level: u16,
    stage: Stage,
    key: bool,
    inverted: bool,
    rate: [u8; 7],
}

pod_struct!(Operator {
    1 => phase: u32 => 0..1_048_576, 2 => level: u16 => 0..1024, 3 => stage: Stage,
    4 => key: bool, 5 => inverted: bool, 6 => rate: [u8; 7],
});

impl Operator {
    const RESET: Self = Self {
        phase: 0,
        level: 1023,
        stage: Stage::Release,
        key: false,
        inverted: false,
        rate: [0; 7],
    };

    fn rate(&self, stage: Stage, code: u8) -> u8 {
        let base = match stage {
            Stage::Attack => (self.rate[2] & 31) * 2,
            Stage::Decay => (self.rate[3] & 31) * 2,
            Stage::Sustain => (self.rate[4] & 31) * 2,
            Stage::Release => (self.rate[5] & 15) * 4 + 2,
        };
        if base == 0 {
            0
        } else {
            (base + (code >> (3 - (self.rate[2] >> 6)))).min(63)
        }
    }

    fn envelope_level(&self) -> u16 {
        if self.inverted && self.rate[6] & 8 != 0 {
            512_u16.wrapping_sub(self.level) & 1023
        } else {
            self.level
        }
    }

    fn attack(&mut self, code: u8) {
        if self.stage != Stage::Attack {
            self.stage = Stage::Attack;
            if self.rate(Stage::Attack, code) >= 62 {
                self.level = 0;
            }
        }
    }

    fn envelope(&mut self, key: bool, code: u8, eg: Option<u16>) {
        let shape = self.rate[6] & 15;
        if key && !self.key {
            self.phase = 0;
            self.inverted = shape & 4 != 0;
            self.attack(code);
        } else if !key && self.key {
            self.level = self.envelope_level();
            self.inverted = false;
            self.stage = Stage::Release;
        }
        self.key = key;

        if shape & 8 != 0 && self.level >= 512 {
            match self.stage {
                Stage::Attack => {}
                Stage::Release => self.level = 1023,
                Stage::Decay | Stage::Sustain => {
                    let alternate = shape & 2 != 0;
                    if shape & 1 != 0 {
                        self.inverted = (shape & 4 != 0) ^ alternate;
                        self.level = if self.inverted { 512 } else { 1023 };
                        return;
                    }
                    if alternate {
                        self.inverted = !self.inverted;
                    } else {
                        self.phase = 0;
                    }
                    self.attack(code);
                }
            }
        }

        let Some(count) = eg else { return };
        if self.stage == Stage::Attack && self.level == 0 {
            self.stage = Stage::Decay;
        }
        let sustain = self.rate[5] >> 4;
        let sustain = u16::from(if sustain == 15 { 31 } else { sustain }) * 32;
        if self.stage == Stage::Decay && self.level >= sustain {
            self.stage = Stage::Sustain;
        }
        let rate = self.rate(self.stage, code);
        let inc = increment(rate, count);
        if self.stage == Stage::Attack {
            if rate < 62 {
                self.level -= ((self.level + 1) * inc).div_ceil(16);
            }
        } else if shape & 8 == 0 {
            self.level = (self.level + inc).min(1023);
        } else if self.level < 512 {
            self.level += 4 * inc;
        }
    }

    fn output(&self, modulation: i16, am: u8) -> i16 {
        let level = self.envelope_level();
        if self.level > 0x380 {
            return 0;
        }
        let am = if self.rate[3] & 0x80 == 0 { 0 } else { am };
        operator_sample(
            self.phase,
            modulation,
            level + 8 * u16::from(self.rate[1] & 127) + u16::from(am),
        )
    }
}

fn increment(rate: u8, count: u16) -> u16 {
    const SLOW: [[u16; 8]; 4] = [
        [0, 1, 0, 1, 0, 1, 0, 1],
        [0, 1, 0, 1, 1, 1, 0, 1],
        [0, 1, 1, 1, 0, 1, 1, 1],
        [0, 1, 1, 1, 1, 1, 1, 1],
    ];
    const FAST: [[u16; 8]; 4] = [
        [1; 8],
        [1, 1, 1, 2, 1, 1, 1, 2],
        [1, 2, 1, 2, 1, 2, 1, 2],
        [1, 2, 2, 2, 1, 2, 2, 2],
    ];
    let q = rate / 4;
    let scaled = u32::from(count) << q;
    if scaled % 2048 != 0 {
        return 0;
    }
    let position = if q <= 11 {
        scaled >> 11
    } else {
        u32::from(count)
    };
    let i = (position & 7) as usize;
    let low = usize::from(rate & 3);
    match rate {
        0..=1 => 0,
        2..=5 => SLOW[0][i],
        6..=7 => SLOW[2][i],
        8..=47 => SLOW[low][i],
        48..=59 => FAST[low][i] << (q - 12),
        _ => 8,
    }
}

// One bit per source in musical operator order.
const MODULATION: [[u8; 3]; 8] = [
    [1, 2, 4],
    [0, 3, 4],
    [0, 2, 5],
    [1, 0, 6],
    [1, 0, 4],
    [1, 1, 1],
    [1, 0, 0],
    [0, 0, 0],
];
const CARRIERS: [u8; 8] = [8, 8, 8, 8, 10, 14, 14, 15];

#[derive(Clone, Copy)]
struct Channel {
    pitch: u16,
    algorithm_feedback: u8,
    pan_depth: u8,
    manual: u8,
    history: [i16; 2],
    operators: [Operator; 4],
}

pod_struct!(Channel {
    1 => pitch: u16 => 0..16384, 2 => algorithm_feedback: u8, 3 => pan_depth: u8,
    4 => manual: u8 => 0..16, 5 => history: [i16; 2], 6 => operators: [Operator; 4],
});

impl Channel {
    const RESET: Self = Self {
        pitch: 0,
        algorithm_feedback: 0,
        pan_depth: 0xc0,
        manual: 0,
        history: [0; 2],
        operators: [Operator::RESET; 4],
    };

    fn clock(&mut self, pitches: [u16; 4], keys: u8, eg: Option<u16>, am: u8, pm: u8) -> i32 {
        for (i, (op, pitch)) in self.operators.iter_mut().zip(pitches).enumerate() {
            op.envelope(keys & (1 << i) != 0, key_code(pitch), eg);
            let delta = phase_increment(pitch, pm, self.pan_depth & 7, op.rate[0]);
            op.phase = (op.phase + delta) & PHASE_MASK;
        }
        let am = am >> [7, 3, 1, 0][usize::from((self.pan_depth >> 4) & 3)];
        let feedback = (self.algorithm_feedback >> 3) & 7;
        let modulation = if feedback == 0 {
            0
        } else {
            (self.history[0] + self.history[1]) >> (10 - feedback)
        };
        let mut results = [0; 4];
        results[0] = self.operators[0].output(modulation, am);
        self.history = [results[0], self.history[0]];
        let algorithm = usize::from(self.algorithm_feedback & 7);
        for (i, sources) in MODULATION[algorithm].into_iter().enumerate() {
            let input: i16 = results[..=i]
                .iter()
                .enumerate()
                .filter_map(|(j, &sample)| (sources & (1 << j) != 0).then_some(sample))
                .sum();
            results[i + 1] = self.operators[i + 1].output(input >> 1, am);
        }
        results
            .iter()
            .enumerate()
            .filter_map(|(i, &sample)| {
                (CARRIERS[algorithm] & (1 << i) != 0).then_some(i32::from(sample >> 1))
            })
            .sum()
    }
}

#[derive(Clone, Copy)]
pub(super) struct Fm {
    channels: [Channel; 4],
    pitch_high: u8,
    split_high: u8,
    split_pitch: [u16; 3],
    eg_phase: u8,
    eg_steps: u16,
    lfo: u8,
    lfo_count: i8,
    lfo_phase: u8,
}

pod_struct!(Fm {
    1 => channels: [Channel; 4], 2 => pitch_high: u8 => 0..64, 3 => split_high: u8 => 0..64,
    4 => split_pitch: [u16; 3], 5 => eg_phase: u8 => 0..3, 6 => eg_steps: u16,
    7 => lfo: u8 => 0..16, 8 => lfo_count: i8 => (-2)..108, 9 => lfo_phase: u8 => 0..128,
});

impl Fm {
    pub(super) const RESET: Self = Self {
        channels: [Channel::RESET; 4],
        pitch_high: 0,
        split_high: 0,
        split_pitch: [0; 3],
        eg_phase: 0,
        eg_steps: 0,
        lfo: 0,
        lfo_count: -2,
        lfo_phase: 0,
    };

    pub(super) fn write(&mut self, bank: usize, addr: u8, data: u8) {
        if bank == 0 {
            match addr {
                0x22 => {
                    self.lfo = data & 15;
                    if self.lfo & 8 == 0 {
                        self.lfo_count = -2;
                        self.lfo_phase = 0;
                    }
                    return;
                }
                0x28 => {
                    if let Some(ch) = channel((usize::from(data) >> 2) & 1, data & 3) {
                        self.channels[ch].manual = data >> 4;
                    }
                    return;
                }
                0xa8..=0xaa => {
                    self.split_pitch[usize::from(addr - 0xa8)] =
                        u16::from_le_bytes([data, self.split_high]);
                    return;
                }
                0xac..=0xae => {
                    self.split_high = data & 63;
                    return;
                }
                _ => {}
            }
        }
        let Some(index) = channel(bank, addr & 3) else {
            return;
        };
        let ch = &mut self.channels[index];
        match addr {
            0x30..=0x9f => {
                let op = [0, 2, 1, 3][usize::from((addr >> 2) & 3)];
                ch.operators[op].rate[usize::from((addr >> 4) - 3)] = data;
            }
            0xa0..=0xa3 => ch.pitch = u16::from_le_bytes([data, self.pitch_high]),
            0xa4..=0xa7 => self.pitch_high = data & 63,
            0xb0..=0xb3 => ch.algorithm_feedback = data,
            0xb4..=0xb7 => ch.pan_depth = data,
            _ => {}
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.split_pitch.iter().all(|&pitch| pitch < 16384)
            && self
                .channels
                .iter()
                .all(|ch| ch.history.iter().all(|&x| (-8192..8192).contains(&x)))
            && (self.lfo & 8 != 0 || (self.lfo_count == -2 && self.lfo_phase == 0))
    }

    /// Clock every channel identically; `solo` only selects which channel
    /// accumulates into the stereo output (`None` accumulates all, an
    /// out-of-range index accumulates none).
    pub(super) fn clock_solo(&mut self, mode: u8, csm: bool, solo: Option<usize>) -> [i32; 2] {
        if self.lfo & 8 != 0 {
            let period = [108, 77, 71, 67, 62, 44, 8, 5][usize::from(self.lfo & 7)];
            self.lfo_count += 1;
            if self.lfo_count >= period {
                self.lfo_count = 0;
                self.lfo_phase = (self.lfo_phase + 1) & 127;
            }
        }
        let phase = self.lfo_phase;
        let am = 2 * if phase < 64 { 63 - phase } else { phase - 64 };
        let pm = phase >> 2;
        self.eg_phase = (self.eg_phase + 1) % 3;
        let mut eg = None;
        if self.eg_phase == 0 {
            self.eg_steps = self.eg_steps.wrapping_add(1);
            eg = Some(self.eg_steps);
        }
        let mut stereo = [0; 2];
        for (i, ch) in self.channels.iter_mut().enumerate() {
            let pitches = if i == 1 && mode != 0 {
                let [o3, o1, o2] = self.split_pitch;
                [o1, o2, o3, ch.pitch]
            } else {
                [ch.pitch; 4]
            };
            let keys = if i == 1 && csm { 15 } else { ch.manual };
            let output = ch.clock(pitches, keys, eg, am, pm);
            if solo.is_none_or(|selected| selected == i) {
                pan_add(ch.pan_depth, output, &mut stereo);
            }
        }
        stereo
    }

    /// Clock every channel identically to [`Self::clock_solo`], returning both
    /// the full canonical stereo mix and the stem-masked preview stereo mix.
    pub(super) fn clock_with_preview(
        &mut self,
        mode: u8,
        csm: bool,
        preview: StemMask,
    ) -> ([i32; 2], [i32; 2]) {
        if self.lfo & 8 != 0 {
            let period = [108, 77, 71, 67, 62, 44, 8, 5][usize::from(self.lfo & 7)];
            self.lfo_count += 1;
            if self.lfo_count >= period {
                self.lfo_count = 0;
                self.lfo_phase = (self.lfo_phase + 1) & 127;
            }
        }
        let phase = self.lfo_phase;
        let am = 2 * if phase < 64 { 63 - phase } else { phase - 64 };
        let pm = phase >> 2;
        self.eg_phase = (self.eg_phase + 1) % 3;
        let mut eg = None;
        if self.eg_phase == 0 {
            self.eg_steps = self.eg_steps.wrapping_add(1);
            eg = Some(self.eg_steps);
        }
        let mut canonical = [0; 2];
        let mut filtered = [0; 2];
        for (i, ch) in self.channels.iter_mut().enumerate() {
            let pitches = if i == 1 && mode != 0 {
                let [o3, o1, o2] = self.split_pitch;
                [o1, o2, o3, ch.pitch]
            } else {
                [ch.pitch; 4]
            };
            let keys = if i == 1 && csm { 15 } else { ch.manual };
            let output = ch.clock(pitches, keys, eg, am, pm);
            pan_add(ch.pan_depth, output, &mut canonical);
            if preview.fm(u8::try_from(i).unwrap_or(u8::MAX)) {
                pan_add(ch.pan_depth, output, &mut filtered);
            }
        }
        (canonical, filtered)
    }

    /// Read-only inspection snapshot of the four FM channels, split pitches and LFO.
    pub(super) fn inspect(
        &self,
        mode: u8,
    ) -> ([FmChannelSnapshot; 4], [FmPitchSnapshot; 3], LfoSnapshot) {
        let phase = self.lfo_phase;
        let am_base = 2 * if phase < 64 { 63 - phase } else { phase - 64 };
        let pm = phase >> 2;
        let [o3, o1, o2] = self.split_pitch;
        let split_pitches = [
            FmPitchSnapshot::from_word(o1),
            FmPitchSnapshot::from_word(o2),
            FmPitchSnapshot::from_word(o3),
        ];
        let channels = core::array::from_fn(|i| {
            let ch = &self.channels[i];
            let pitches = if i == 1 && mode != 0 {
                [o1, o2, o3, ch.pitch]
            } else {
                [ch.pitch; 4]
            };
            let am = am_base >> [7, 3, 1, 0][usize::from((ch.pan_depth >> 4) & 3)];
            let feedback = (ch.algorithm_feedback >> 3) & 7;
            let modulation = if feedback == 0 {
                0
            } else {
                (ch.history[0] + ch.history[1]) >> (10 - feedback)
            };
            let mut results = [0i16; 4];
            results[0] = ch.operators[0].output(modulation, am);
            let algorithm = usize::from(ch.algorithm_feedback & 7);
            for (slot, sources) in MODULATION[algorithm].into_iter().enumerate() {
                let input: i16 = results[..=slot]
                    .iter()
                    .enumerate()
                    .filter_map(|(j, &sample)| (sources & (1 << j) != 0).then_some(sample))
                    .sum();
                results[slot + 1] = ch.operators[slot + 1].output(input >> 1, am);
            }
            let sum: i32 = results
                .iter()
                .enumerate()
                .filter_map(|(slot, &sample)| {
                    (CARRIERS[algorithm] & (1 << slot) != 0).then_some(i32::from(sample >> 1))
                })
                .sum();
            let output =
                i16::try_from(sum.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).unwrap_or(0);
            let operators = core::array::from_fn(|slot| {
                let op = &ch.operators[slot];
                let op_am = if op.rate[3] & 0x80 == 0 { 0 } else { am };
                let effective =
                    (op.envelope_level() + 8 * u16::from(op.rate[1] & 127) + u16::from(op_am))
                        .min(1023);
                FmOperatorSnapshot {
                    phase: op.phase,
                    phase_increment: phase_increment(
                        pitches[slot],
                        pm,
                        ch.pan_depth & 7,
                        op.rate[0],
                    ),
                    output: results[slot],
                    manual_key: ch.manual & (1 << slot) != 0,
                    key: op.key,
                    envelope_stage: match op.stage {
                        Stage::Attack => FmEnvelopeStage::Attack,
                        Stage::Decay => FmEnvelopeStage::Decay,
                        Stage::Sustain => FmEnvelopeStage::Sustain,
                        Stage::Release => FmEnvelopeStage::Release,
                    },
                    envelope_level: op.level,
                    effective_attenuation: effective,
                    registers: op.rate,
                }
            });
            FmChannelSnapshot {
                pitch: FmPitchSnapshot::from_word(ch.pitch),
                algorithm: ch.algorithm_feedback & 7,
                feedback,
                pan: [ch.pan_depth & 0x80 != 0, ch.pan_depth & 0x40 != 0],
                am_sensitivity: (ch.pan_depth >> 4) & 3,
                pm_sensitivity: ch.pan_depth & 7,
                output,
                operators,
            }
        });
        let lfo = LfoSnapshot {
            enabled: self.lfo & 8 != 0,
            rate: self.lfo & 7,
            phase: self.lfo_phase,
        };
        (channels, split_pitches, lfo)
    }
}

fn channel(bank: usize, suffix: u8) -> Option<usize> {
    match suffix {
        1 | 2 => Some(2 * bank + usize::from(suffix - 1)),
        _ => None,
    }
}
