// SPDX-License-Identifier: MPL-2.0

use super::{
    Aram, Dsp, ENDX, SOFT_RESET, Transfer, TransferKind, clip16, rate_fires, scale, wrap16,
};
use top_state::{pod_enum, pod_struct};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VoiceStage {
    S1(usize),
    S2(usize),
    S3(usize),
    S3a,
    S3b,
    S4(usize),
    S5(usize),
    S6,
    S7(usize),
    S8(usize),
    S9(usize),
}

use VoiceStage::{S1, S2, S3, S3a, S3b, S4, S5, S6, S7, S8, S9};

// §1.1. S6 stages the output of the voice that last ran S3c. The split
// V0:S3c follows the T30 counter/key update in the main sequencer.
pub(super) const SCHEDULE: [&[VoiceStage]; 32] = [
    &[S5(0), S2(1)],        // T0
    &[S6, S3(1)],           // T1
    &[S7(0), S4(1), S1(3)], // T2
    &[S8(0), S5(1), S2(2)], // T3
    &[S9(0), S6, S3(2)],    // T4
    &[S7(1), S4(2), S1(4)], // T5
    &[S8(1), S5(2), S2(3)], // T6
    &[S9(1), S6, S3(3)],    // T7
    &[S7(2), S4(3), S1(5)], // T8
    &[S8(2), S5(3), S2(4)], // T9
    &[S9(2), S6, S3(4)],    // T10
    &[S7(3), S4(4), S1(6)], // T11
    &[S8(3), S5(4), S2(5)], // T12
    &[S9(3), S6, S3(5)],    // T13
    &[S7(4), S4(5), S1(7)], // T14
    &[S8(4), S5(5), S2(6)], // T15
    &[S9(4), S6, S3(6)],    // T16
    &[S1(0), S7(5), S4(6)], // T17
    &[S8(5), S5(6), S2(7)], // T18
    &[S9(5), S6, S3(7)],    // T19
    &[S1(1), S7(6), S4(7)], // T20
    &[S2(0), S8(6), S5(7)], // T21
    &[S3a, S9(6), S6],      // T22
    &[S7(7)],               // T23
    &[S8(7)],               // T24
    &[S3b, S9(7)],          // T25
    &[],                    // T26
    &[],                    // T27
    &[],                    // T28
    &[],                    // T29
    &[],                    // T30
    &[S4(0), S1(2)],        // T31
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Voice {
    brr_address: u16,
    brr_offset: u16,
    ring: [i16; 12],
    write_pos: u8,
    interp_pos: u16,
    key_delay: u8,
    envelope: Envelope,
    pub(super) env_output: u8,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            brr_address: 0,
            brr_offset: 1,
            ring: [0; 12],
            write_pos: 0,
            interp_pos: 0,
            key_delay: 0,
            envelope: Envelope::RELEASED,
            env_output: 0,
        }
    }
}

pod_struct!(Voice {
    1 => brr_address: u16, 2 => brr_offset: u16, 3 => ring: [i16; 12],
    4 => write_pos: u8, 5 => interp_pos: u16, 6 => key_delay: u8,
    7 => envelope: Envelope, 8 => env_output: u8,
});

impl Voice {
    pub(super) fn valid(&self) -> bool {
        self.write_pos < 12
            && matches!(self.brr_offset, 1 | 3 | 5 | 7)
            && self.key_delay <= 5
            && self.interp_pos <= 0x7fff
            && (0..=0x7ff).contains(&self.envelope.level)
            && (-32..=0xfff).contains(&self.envelope.previous_unclamped)
    }

    fn key_on_startup(&mut self, next_brr_address: u16) {
        if self.key_delay == 5 {
            self.brr_address = next_brr_address;
            self.brr_offset = 1;
            self.write_pos = 0;
        }
        self.envelope.level = 0;
        self.envelope.previous_unclamped = 0;
        self.key_delay -= 1;
        self.interp_pos = if self.key_delay.trailing_zeros() >= 2 {
            0
        } else {
            0x4000
        };
    }

    fn interpolate(&self) -> i16 {
        interpolate(&self.ring, usize::from(self.write_pos), self.interp_pos)
    }

    fn decode(&mut self, header: u8, data: [u8; 2]) {
        for byte in data {
            for nibble in [byte >> 4, byte & 15] {
                let previous = i32::from(self.ring[usize::from((self.write_pos + 11) % 12)] >> 1);
                let older = i32::from(self.ring[usize::from((self.write_pos + 10) % 12)] >> 1);
                self.ring[usize::from(self.write_pos)] =
                    decode_nibble(header, nibble, previous, older);
                self.write_pos = (self.write_pos + 1) % 12;
            }
        }
    }
}

/// Live voice registers and internal envelope/decoder state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoiceView {
    pub registers: [u8; 10],
    pub envelope: EnvelopeMode,
    pub level: u16,
    pub brr_address: u16,
    pub brr_offset: u16,
    pub key_delay: u8,
}

impl Dsp {
    /// Inspect all voices without reading the guest bus.
    #[must_use]
    pub fn voice_views(&self) -> [VoiceView; 8] {
        core::array::from_fn(|index| {
            let base = index * 16;
            let voice = self.voice[index];
            VoiceView {
                registers: core::array::from_fn(|offset| self.registers[base + offset]),
                envelope: voice.envelope.mode,
                level: u16::try_from(voice.envelope.level).unwrap_or_default(),
                brr_address: voice.brr_address,
                brr_offset: voice.brr_offset,
                key_delay: voice.key_delay,
            }
        })
    }

    pub(super) fn voices_at_rest(&self) -> bool {
        self.voice.iter().all(|voice| {
            voice.key_delay == 0
                && voice.envelope.mode == EnvelopeMode::Release
                && voice.envelope.level == 0
        })
    }

    pub(super) fn source(&mut self, voice: usize) {
        self.pipe.sample_address = (u16::from(self.pipe.directory) << 8)
            .wrapping_add(u16::from(self.pipe.source_number) << 2);
        self.pipe.source_number = self.registers[voice * 16 + 4];
    }

    pub(super) fn begin_directory(&self, voice: usize, aram: &(impl Aram + ?Sized)) -> Transfer {
        let address = self
            .pipe
            .sample_address
            .wrapping_add(if self.voice[voice].key_delay == 0 {
                2
            } else {
                0
            });
        Transfer {
            kind: TransferKind::Directory,
            address: address.wrapping_add(1),
            data: [aram.read_byte(address), 0],
            index: u8::try_from(voice).unwrap_or_default(),
            ..Transfer::default()
        }
    }

    pub(super) fn pitch_high(&mut self, voice: usize) {
        self.pipe.pitch |= i32::from(self.registers[voice * 16 + 3] & 0x3f) << 8;
    }

    pub(super) fn begin_brr(&mut self, voice: usize, aram: &(impl Aram + ?Sized)) -> Transfer {
        let state = &self.voice[voice];
        self.pipe.brr_header = aram.read_byte(state.brr_address);
        Transfer {
            kind: TransferKind::BrrData,
            address: state.brr_address.wrapping_add(state.brr_offset),
            index: u8::try_from(voice).unwrap_or_default(),
            ..Transfer::default()
        }
    }

    pub(super) fn render_voice(&mut self, voice: usize) {
        let mask = 1 << voice;
        let pipe = &mut self.pipe;
        let state = &mut self.voice[voice];
        if pipe.pitch_modulation & mask != 0 {
            pipe.pitch = modulate_pitch(pipe.pitch, pipe.voice_output);
        }
        if state.key_delay != 0 {
            if state.key_delay == 5 {
                pipe.brr_header = 0;
            }
            state.key_on_startup(pipe.next_brr_address);
            pipe.pitch = 0;
        }
        let sample = if pipe.noise_enable & mask == 0 {
            state.interpolate()
        } else {
            i16::from_le_bytes((self.noise << 1).to_le_bytes())
        };
        pipe.voice_output = wrap16((i32::from(sample) * state.envelope.level) >> 11) & !1;
        state.env_output = (state.envelope.level >> 4).to_le_bytes()[0];

        if self.flags & SOFT_RESET != 0 || pipe.brr_header & 3 == 1 {
            state.envelope.mode = EnvelopeMode::Release;
            state.envelope.level = 0;
        }
        if self.every_other_sample {
            if self.key_off & mask != 0 {
                state.envelope.mode = EnvelopeMode::Release;
            }
            if self.key_on & mask != 0 {
                state.key_delay = 5;
                state.envelope.mode = EnvelopeMode::Attack;
            }
        }
        if state.key_delay == 0 {
            let register_base = voice * 16;
            state.envelope.advance(
                self.counter,
                pipe.adsr1,
                self.registers[register_base + 6],
                self.registers[register_base + 7],
            );
        }
    }

    pub(super) fn decode_and_mix_left(&mut self, voice: usize, aram: &(impl Aram + ?Sized)) {
        let state = &mut self.voice[voice];
        let pipe = &mut self.pipe;
        pipe.looped = 0;
        if state.interp_pos >= 0x4000 {
            let address = state.brr_address.wrapping_add(state.brr_offset + 1);
            state.decode(pipe.brr_header, [pipe.brr_data, aram.read_byte(address)]);
            state.brr_offset += 2;
            if state.brr_offset == 9 {
                state.brr_offset = 1;
                if pipe.brr_header & 1 == 0 {
                    state.brr_address = state.brr_address.wrapping_add(9);
                } else {
                    state.brr_address = pipe.next_brr_address;
                    pipe.looped = 1 << voice;
                }
            }
        }
        let position = i32::from(state.interp_pos & 0x3fff) + pipe.pitch;
        state.interp_pos = u16::try_from(position.min(0x7fff)).unwrap_or_default();
        self.mix_voice(voice, 0);
    }

    pub(super) fn mix_right_and_stage_end(&mut self, voice: usize) {
        self.mix_voice(voice, 1);
        self.pipe.end_buffer = self.registers[ENDX] | self.pipe.looped;
        if self.voice[voice].key_delay == 5 {
            self.pipe.end_buffer &= !(1 << voice);
        }
    }

    fn mix_voice(&mut self, voice: usize, channel: usize) {
        let amp = scale(self.pipe.voice_output, self.registers[voice * 16 + channel]);
        self.voice_stems[voice][channel] = amp;
        self.main[channel] = clip16(i32::from(self.main[channel]) + amp);
        if self.pipe.echo_enable & (1 << voice) != 0 {
            self.echo.add_send(channel, amp);
        }
    }
}

/// Decode one BRR block using the same predictor as the native S-DSP.
/// History holds the two previous full PCM values, newest first.
#[must_use]
pub fn decode_brr_block(header: u8, data: [u8; 8], history: &mut [i16; 2]) -> [i16; 16] {
    let mut pcm = [0; 16];
    for (pair, byte) in pcm.chunks_exact_mut(2).zip(data) {
        for (sample, nibble) in pair.iter_mut().zip([byte >> 4, byte & 15]) {
            let [previous, older] = *history;
            *sample = decode_nibble(
                header,
                nibble,
                i32::from(previous >> 1),
                i32::from(older >> 1),
            );
            *history = [*sample, previous];
        }
    }
    pcm
}

fn decode_nibble(header: u8, nibble: u8, previous: i32, older: i32) -> i16 {
    let signed = i32::from(i8::from_ne_bytes([nibble << 4]) >> 4);
    let shift = header >> 4;
    let residual = if shift <= 12 {
        (signed << shift) >> 1
    } else {
        (signed >> 31) << 11
    };
    let prediction = match (header >> 2) & 3 {
        0 => 0,
        1 => previous + ((-previous) >> 4),
        2 => (previous << 1) + ((-(3 * previous)) >> 5) - older + (older >> 4),
        _ => (previous << 1) + ((-(13 * previous)) >> 6) - older + ((3 * older) >> 4),
    };
    clip16(residual + prediction).wrapping_shl(1)
}

fn interpolate(ring: &[i16; 12], write_pos: usize, position: u16) -> i16 {
    let base = (write_pos + usize::from(position >> 12)) % 12;
    let fraction = usize::from((position >> 4) & 0xff);
    let tap =
        |sample: usize, index: usize| (i32::from(ring[(base + sample) % 12]) * GAUSS[index]) >> 11;
    let first_three = tap(0, 255 - fraction) + tap(1, 511 - fraction) + tap(2, 256 + fraction);
    clip16(i32::from(wrap16(first_three)) + tap(3, fraction)) & !1
}

fn modulate_pitch(pitch: i32, previous_output: i16) -> i32 {
    pitch + (((i32::from(previous_output) >> 5) * pitch) >> 10)
}

/// Current ADSR sequencer stage, including the release shared by ADSR and GAIN.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EnvelopeMode {
    #[default]
    Release,
    Attack,
    Decay,
    Sustain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Envelope {
    mode: EnvelopeMode,
    level: i32,
    previous_unclamped: i32,
}

pod_enum!(EnvelopeMode: u8 { Release = 0, Attack = 1, Decay = 2, Sustain = 3 });
pod_struct!(Envelope {
    1 => mode: EnvelopeMode, 2 => level: i32, 3 => previous_unclamped: i32,
});

impl Envelope {
    /// FLG starts at $E0, whose soft-reset bit holds every voice released at
    /// level zero.
    const RELEASED: Self = Self {
        mode: EnvelopeMode::Release,
        level: 0,
        previous_unclamped: 0,
    };

    fn advance(&mut self, counter: u16, adsr1: u8, adsr2: u8, gain: u8) {
        if self.mode == EnvelopeMode::Release {
            self.level = (self.level - 8).max(0);
            return;
        }

        let adsr = adsr1 & 0x80 != 0;
        let (next, rate) = if adsr {
            self.adsr(adsr1, adsr2)
        } else {
            self.gain(gain)
        };
        let sustain_source = if adsr { adsr2 } else { gain };
        if self.mode == EnvelopeMode::Decay && next >> 8 == i32::from(sustain_source >> 5) {
            self.mode = EnvelopeMode::Sustain;
        }
        self.previous_unclamped = next;
        let clamped = next.clamp(0, 0x7ff);
        if next != clamped && self.mode == EnvelopeMode::Attack {
            self.mode = EnvelopeMode::Decay;
        }
        if rate_fires(counter, rate) {
            self.level = clamped;
        }
    }

    fn adsr(self, adsr1: u8, adsr2: u8) -> (i32, u8) {
        match self.mode {
            EnvelopeMode::Attack => {
                let attack = adsr1 & 15;
                if attack == 15 {
                    (self.level + 1024, 31)
                } else {
                    (self.level + 32, attack * 2 + 1)
                }
            }
            EnvelopeMode::Decay => (self.exponential_decay(), ((adsr1 >> 4) & 7) * 2 + 16),
            EnvelopeMode::Sustain => (self.exponential_decay(), adsr2 & 31),
            EnvelopeMode::Release => (self.level, 0),
        }
    }

    fn gain(self, gain: u8) -> (i32, u8) {
        let next = match gain >> 5 {
            0..=3 => return (i32::from(gain) << 4, 31),
            4 => self.level - 32,
            5 => self.exponential_decay(),
            6 => self.level + 32,
            _ => {
                self.level
                    + if (0..0x600).contains(&self.previous_unclamped) {
                        32
                    } else {
                        8
                    }
            }
        };
        (next, gain & 31)
    }

    fn exponential_decay(self) -> i32 {
        self.level - (((self.level - 1) >> 8) + 1)
    }
}

// Silicon-measured coefficients recorded in the crate's Stage 1 spec, §3.3.
const GAUSS: [i32; 512] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2,
    2, 2, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 8, 8, 8, 9, 9, 9, 10, 10,
    10, 11, 11, 11, 12, 12, 13, 13, 14, 14, 15, 15, 15, 16, 16, 17, 17, 18, 19, 19, 20, 20, 21, 21,
    22, 23, 23, 24, 24, 25, 26, 27, 27, 28, 29, 29, 30, 31, 32, 32, 33, 34, 35, 36, 36, 37, 38, 39,
    40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 58, 59, 60, 61, 62, 64, 65,
    66, 67, 69, 70, 71, 73, 74, 76, 77, 78, 80, 81, 83, 84, 86, 87, 89, 90, 92, 94, 95, 97, 99,
    100, 102, 104, 106, 107, 109, 111, 113, 115, 117, 118, 120, 122, 124, 126, 128, 130, 132, 134,
    137, 139, 141, 143, 145, 147, 150, 152, 154, 156, 159, 161, 163, 166, 168, 171, 173, 175, 178,
    180, 183, 186, 188, 191, 193, 196, 199, 201, 204, 207, 210, 212, 215, 218, 221, 224, 227, 230,
    233, 236, 239, 242, 245, 248, 251, 254, 257, 260, 263, 267, 270, 273, 276, 280, 283, 286, 290,
    293, 297, 300, 304, 307, 311, 314, 318, 321, 325, 328, 332, 336, 339, 343, 347, 351, 354, 358,
    362, 366, 370, 374, 378, 381, 385, 389, 393, 397, 401, 405, 410, 414, 418, 422, 426, 430, 434,
    439, 443, 447, 451, 456, 460, 464, 469, 473, 477, 482, 486, 491, 495, 499, 504, 508, 513, 517,
    522, 527, 531, 536, 540, 545, 550, 554, 559, 563, 568, 573, 577, 582, 587, 592, 596, 601, 606,
    611, 615, 620, 625, 630, 635, 640, 644, 649, 654, 659, 664, 669, 674, 678, 683, 688, 693, 698,
    703, 708, 713, 718, 723, 728, 732, 737, 742, 747, 752, 757, 762, 767, 772, 777, 782, 787, 792,
    797, 802, 806, 811, 816, 821, 826, 831, 836, 841, 846, 851, 855, 860, 865, 870, 875, 880, 884,
    889, 894, 899, 904, 908, 913, 918, 923, 927, 932, 937, 941, 946, 951, 955, 960, 965, 969, 974,
    978, 983, 988, 992, 997, 1001, 1005, 1010, 1014, 1019, 1023, 1027, 1032, 1036, 1040, 1045,
    1049, 1053, 1057, 1061, 1066, 1070, 1074, 1078, 1082, 1086, 1090, 1094, 1098, 1102, 1106, 1109,
    1113, 1117, 1121, 1125, 1128, 1132, 1136, 1139, 1143, 1146, 1150, 1153, 1157, 1160, 1164, 1167,
    1170, 1174, 1177, 1180, 1183, 1186, 1190, 1193, 1196, 1199, 1202, 1205, 1207, 1210, 1213, 1216,
    1219, 1221, 1224, 1227, 1229, 1232, 1234, 1237, 1239, 1241, 1244, 1246, 1248, 1251, 1253, 1255,
    1257, 1259, 1261, 1263, 1265, 1267, 1269, 1270, 1272, 1274, 1275, 1277, 1279, 1280, 1282, 1283,
    1284, 1286, 1287, 1288, 1290, 1291, 1292, 1293, 1294, 1295, 1296, 1297, 1297, 1298, 1299, 1300,
    1300, 1301, 1302, 1302, 1303, 1303, 1303, 1304, 1304, 1304, 1304, 1304, 1305, 1305,
];

#[cfg(test)]
mod tests {
    use super::{
        Dsp, Envelope, EnvelopeMode, GAUSS, Voice, decode_nibble, interpolate, modulate_pitch,
    };

    #[test]
    fn brr_filters_invalid_range_clamp_and_wrap() {
        for (filter, expected) in (0..4).zip([-2560, -248, 6540, 5684]) {
            assert_eq!(
                decode_nibble(0x90 | (filter << 2), 11, 1234, -2345),
                expected
            );
        }
        for shift in 13..=15 {
            assert_eq!(decode_nibble(shift << 4, 8, 0, 0), -4096);
            assert_eq!(decode_nibble(shift << 4, 7, 0, 0), 0);
        }
        assert_eq!(decode_nibble(0xc0, 8, 0, 0), i16::MIN);
        assert_eq!(decode_nibble(0xc8, 7, 16_383, -16_384), -2);
        assert_eq!(decode_nibble(0xc8, 8, -16_384, 16_383), 0);

        let mut voice = Voice {
            brr_address: 0xfffa,
            brr_offset: 7,
            interp_pos: 0x4000,
            ..Voice::default()
        };
        voice.decode(0x00, [0x78, 0xaf]);
        assert_eq!(&voice.ring[..4], &[6, -8, -6, -2]);

        let mut dsp = Dsp::new();
        dsp.voice[0] = voice;
        dsp.pipe.brr_header = 0x03;
        dsp.pipe.next_brr_address = 0x1234;
        dsp.decode_and_mix_left(0, &[] as &[u8]);
        assert_eq!(dsp.voice[0].brr_address, 0x1234);
        assert_eq!(dsp.pipe.looped, 1);
        dsp.mix_right_and_stage_end(0);
        assert_eq!(dsp.pipe.end_buffer, 1);
        dsp.voice[0].key_delay = 5;
        dsp.mix_right_and_stage_end(0);
        assert_eq!(dsp.pipe.end_buffer, 0);
    }

    #[test]
    fn gaussian_phase_endpoints_and_wrap_then_clamp() {
        assert_eq!(
            [GAUSS[0], GAUSS[255], GAUSS[256], GAUSS[511]],
            [0, 370, 374, 1305]
        );
        let mut ring = [0; 12];
        for (index, sample) in [(11, 2000), (0, -4000), (1, 6000), (2, -8000)] {
            ring[index] = sample;
        }
        assert_eq!(interpolate(&ring, 11, 0), -1094);
        assert_eq!(interpolate(&ring, 11, 0x0ff0), 1646);
        assert_eq!(interpolate(&[-32768; 12], 0, 0), 32_752);
        assert_eq!(interpolate(&[-32768; 12], 0, 0x0800), i16::MIN);
    }

    #[test]
    fn adsr_attack_decay_sustain_and_release() {
        let mut env = Envelope {
            mode: EnvelopeMode::Attack,
            ..Envelope::RELEASED
        };
        env.advance(1, 0x80, 0, 0);
        assert_eq!(env.level, 0);
        assert_eq!(env.previous_unclamped, 32);
        env.advance(0, 0x80, 0, 0);
        assert_eq!(env.level, 32);
        env.advance(0, 0x8f, 0, 0);
        assert_eq!(env.level, 1056);
        env.advance(0, 0x8f, 0, 0);
        assert_eq!(env.level, 0x7ff);
        assert_eq!(env.mode, EnvelopeMode::Decay);
        env.advance(0, 0x8f, 0xff, 0);
        assert_eq!(env.level, 0x7f7);
        assert_eq!(env.mode, EnvelopeMode::Sustain);
        env.advance(1, 0x8f, 0xff, 0);
        assert_eq!(env.level, 0x7ef);
        env.mode = EnvelopeMode::Release;
        env.advance(1, 0x8f, 0, 0xff);
        assert_eq!(env.level, 0x7e7);
        env.level = 3;
        env.advance(1, 0, 0, 0xff);
        assert_eq!(env.level, 0);
    }

    #[test]
    fn gain_curves_preclamp_bend_and_attack_underflow() {
        let mut env = Envelope {
            mode: EnvelopeMode::Attack,
            ..Envelope::RELEASED
        };
        for (gain, level) in [(0x20, 512), (0x9f, 480), (0xbf, 478), (0xdf, 510)] {
            env.advance(0, 0, 0, gain);
            assert_eq!(env.level, level);
        }

        // A rate-zero trial crosses the bend threshold while the level holds.
        env.level = 0x5f0;
        env.advance(0, 0, 0, 0xe0);
        assert_eq!(env.level, 0x5f0);
        assert_eq!(env.previous_unclamped, 0x610);
        env.advance(0, 0, 0, 0xff);
        assert_eq!(env.level, 0x5f8);

        env.level = 16;
        env.advance(0, 0, 0, 0x9f);
        assert_eq!(env.previous_unclamped, -16);
        assert_eq!(env.level, 0);
        assert_eq!(env.mode, EnvelopeMode::Decay);
        env.advance(0, 0, 0, 0x0f);
        assert_eq!(env.level, 0x0f0);
        assert_eq!(env.mode, EnvelopeMode::Sustain);
    }

    #[test]
    fn five_startup_samples_key_on_precedence_noise_and_live_reset() {
        let mut dsp = Dsp::new();
        dsp.flags = 0;
        dsp.key_on = 1;
        dsp.key_off = 1;
        dsp.render_voice(0);
        assert_eq!(dsp.voice[0].key_delay, 5);
        assert_eq!(dsp.voice[0].envelope.mode, EnvelopeMode::Attack);

        dsp.every_other_sample = false;
        dsp.pipe.next_brr_address = 0x30;
        dsp.pipe.brr_header = 1; // Ignored on the first startup sample.
        dsp.write_register(0x07, 0x7f);
        let mut ram = [0; 0x40];
        ram[0x31..0x37].fill(0x77);
        for (delay, position) in [(4, 0), (3, 4), (2, 8), (1, 0), (0, 0)] {
            dsp.pipe.brr_data = 0x77;
            dsp.render_voice(0);
            assert_eq!(dsp.pipe.voice_output, 0);
            assert_eq!(dsp.pipe.pitch, 0);
            assert_eq!(dsp.voice[0].key_delay, delay);
            assert_eq!(dsp.voice[0].brr_address, 0x30);
            dsp.decode_and_mix_left(0, &ram[..]);
            assert_eq!(dsp.voice[0].write_pos, position);
        }
        assert_eq!(dsp.voice[0].ring, [6; 12]);
        assert_eq!(dsp.voice[0].envelope.level, 0x7f0);
        dsp.pipe.noise_enable = 1;
        dsp.write_register(0x6c, 0x80);
        dsp.render_voice(0);
        assert_eq!(dsp.pipe.voice_output, -32_512);
        assert_eq!(dsp.voice[0].envelope.level, 0);
        assert_eq!(dsp.voice[0].envelope.mode, EnvelopeMode::Release);

        assert_eq!(modulate_pitch(0x3fff, i16::MIN), 0);
        assert_eq!(modulate_pitch(0x3fff, 32_766), 32_750);
        dsp.pipe.pitch_modulation = 2;
        dsp.pipe.pitch = 0x2000;
        dsp.pipe.voice_output = 0x4000;
        dsp.render_voice(1);
        assert_eq!(dsp.pipe.pitch, 0x3000);
    }

    #[test]
    fn end_without_loop_forces_release_and_sets_endx() {
        let mut dsp = Dsp::new();
        dsp.flags = 0;
        dsp.pipe.brr_header = 1;
        dsp.pipe.next_brr_address = 0x200;
        dsp.pipe.noise_enable = 1;
        dsp.voice[0] = Voice {
            brr_offset: 7,
            interp_pos: 0x4000,
            envelope: Envelope {
                mode: EnvelopeMode::Sustain,
                level: 0x400,
                previous_unclamped: 0,
            },
            ..Voice::default()
        };
        dsp.render_voice(0);
        assert_eq!(dsp.pipe.voice_output, -16_384);
        assert_eq!(dsp.voice[0].envelope.mode, EnvelopeMode::Release);
        assert_eq!(dsp.voice[0].envelope.level, 0);
        dsp.decode_and_mix_left(0, &[] as &[u8]);
        dsp.mix_right_and_stage_end(0);
        assert_eq!(dsp.voice[0].brr_address, 0x200);
        assert_eq!(dsp.pipe.end_buffer, 1);
    }
}
