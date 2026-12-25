// SPDX-License-Identifier: MPL-2.0
//! Sound generator registers and the pure steps of its channels (crate
//! header \[13]\[14]\[17]). [`unit`] runs them.

pub mod unit;

use top_state::Pod;

pub use unit::Unit;

/// Samples in one wave.
pub const WAVE_STEPS: u8 = 32;
/// Bytes of one channel's wave (two 4-bit samples per byte, the earlier one
/// in the low nibble).
pub const WAVE_BYTES: u16 = 16;

/// Tap bit of the noise shift register for each value of port `0x8E` bits
/// 2..0 \[13]. `single-source (WSdev)`.
pub const NOISE_TAPS: [u8; 8] = [14, 10, 13, 4, 8, 6, 9, 11];
/// Length of the sequence each tap gives \[13]\[17]. `test-measured`.
pub const NOISE_SEQUENCE_LENGTHS: [u16; 8] = [32_767, 1953, 254, 217, 73, 63, 42, 28];
/// Divisors of the 24 000 Hz sample clock for Hyper Voice control bits 6..4
/// \[14]. `single-source (WSdev)`.
pub const HYPER_VOICE_DIVISORS: [u8; 8] = [1, 2, 3, 4, 5, 6, 8, 12];

/// Port `0x90`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChannelControl(pub u8);

impl ChannelControl {
    /// Bits 3..0 enable channels 4..1; `channel` is 0..3.
    #[must_use]
    pub const fn enabled(self, channel: u8) -> bool {
        self.0 & (1 << (channel & 3)) != 0
    }
    /// Bit 5: channel 2 plays the 8-bit sample of port `0x89`. It needs no
    /// channel enable.
    #[must_use]
    pub const fn voice(self) -> bool {
        self.0 & 0x20 != 0
    }
    /// Bit 6 with channel 3 enabled: sweep.
    #[must_use]
    pub const fn sweep(self) -> bool {
        self.0 & 0x44 == 0x44
    }
    /// Bit 7 with channel 4 enabled: noise.
    #[must_use]
    pub const fn noise(self) -> bool {
        self.0 & 0x88 == 0x88
    }
}

/// Port `0x91`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputControl(pub u8);

impl OutputControl {
    /// Bit 0.
    #[must_use]
    pub const fn speaker(self) -> bool {
        self.0 & 0x01 != 0
    }
    /// Bits 2..1: right shift applied to the 11-bit mono sum before it is cut
    /// to 8 bits for the speaker (0 is the loudest, 3 the nominal level).
    #[must_use]
    pub const fn speaker_shift(self) -> u8 {
        (self.0 >> 1) & 0x03
    }
    /// Bit 3.
    #[must_use]
    pub const fn headphones(self) -> bool {
        self.0 & 0x08 != 0
    }
    /// Bit 7 (read): headphones are plugged in.
    #[must_use]
    pub const fn headphones_present(self) -> bool {
        self.0 & 0x80 != 0
    }
}

/// Port `0x8E`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoiseControl(pub u8);

impl NoiseControl {
    /// Bits 2..0: index into [`NOISE_TAPS`].
    #[must_use]
    pub const fn tap_mode(self) -> u8 {
        self.0 & 0x07
    }
    /// Bit 3 (write): reset the shift register.
    #[must_use]
    pub const fn reset(self) -> bool {
        self.0 & 0x08 != 0
    }
    /// Bit 4: the shift register advances.
    #[must_use]
    pub const fn enable(self) -> bool {
        self.0 & 0x10 != 0
    }
}

/// Level of the channel 2 voice on one side, port `0x94`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceLevel {
    Off,
    Half,
    Full,
}

/// Decodes port `0x94` into `(left, right)`: bit 3 left half, bit 2 left
/// full, bit 1 right half, bit 0 right full; full wins over half \[13].
#[must_use]
pub const fn voice_levels(value: u8) -> (VoiceLevel, VoiceLevel) {
    const fn side(full: bool, half: bool) -> VoiceLevel {
        if full {
            VoiceLevel::Full
        } else if half {
            VoiceLevel::Half
        } else {
            VoiceLevel::Off
        }
    }
    (
        side(value & 0x04 != 0, value & 0x08 != 0),
        side(value & 0x01 != 0, value & 0x02 != 0),
    )
}

/// Processor clocks per wave step for an 11-bit frequency value: the step
/// rate is `3 072 000 / (2048 - n)` Hz \[13].
#[must_use]
pub const fn wave_period(frequency: u16) -> u16 {
    2048 - (frequency & 0x07FF)
}

/// Address of a channel's wave: port `0x8F` counts units of 64 bytes and each
/// channel (0..3) takes 16 of them \[13].
#[must_use]
pub const fn wave_address(wave_base: u8, channel: u8) -> u16 {
    ((wave_base as u16) << 6) + (channel as u16 & 3) * WAVE_BYTES
}

/// One 4-bit sample of a wave. `step` is 0..31; the even step is the low
/// nibble \[13].
#[must_use]
pub const fn wave_sample(wave: [u8; 16], step: u8) -> u8 {
    let byte = wave[(step as usize >> 1) & 0x0F];
    if step & 1 == 0 {
        byte & 0x0F
    } else {
        byte >> 4
    }
}

/// One step of the channel 3 sweep: the signed step of port `0x8C` is added
/// to the frequency, which wraps at 11 bits \[13].
#[must_use]
pub const fn sweep_step(frequency: u16, step: i8) -> u16 {
    frequency.wrapping_add_signed(step as i16) & 0x07FF
}

/// One step of the 15-bit noise shift register (crate header quirk 9): the
/// new bit 0 is `NOT (bit 7 XOR tap bit)`.
#[must_use]
pub const fn noise_step(register: u16, tap_mode: u8) -> u16 {
    let tap = NOISE_TAPS[(tap_mode & 7) as usize];
    let bit = !((register >> 7) ^ (register >> tap)) & 1;
    ((register << 1) | bit) & 0x7FFF
}

/// 4-bit output of the noise channel for a register value: 15 when bit 0 is
/// set, otherwise 0 \[13].
#[must_use]
pub const fn noise_output(register: u16) -> u8 {
    if register & 1 == 0 { 0 } else { 15 }
}

/// Speaker sample: the 11-bit mono sum shifted right and cut to 8 bits,
/// without clamping \[13].
#[must_use]
pub const fn speaker_sample(mono_sum: u16, control: OutputControl) -> u8 {
    (mono_sum >> control.speaker_shift()) as u8
}

/// Hyper Voice control word, port `0x6A` \[14]. Bits 11..8 are unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HyperVoiceControl(pub u16);

/// Where incoming Hyper Voice samples go, control bits 14..13.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HyperVoiceLayout {
    /// Samples alternate left, right.
    Stereo,
    Left,
    Right,
    Both,
}

/// How an 8-bit sample is widened, control bits 3..2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HyperVoiceExtension {
    Unsigned,
    UnsignedNegated,
    Signed,
    /// No extension and no volume shift.
    Raw,
}

impl HyperVoiceControl {
    /// Bits 14..13.
    #[must_use]
    pub const fn layout(self) -> HyperVoiceLayout {
        match (self.0 >> 13) & 3 {
            0 => HyperVoiceLayout::Stereo,
            1 => HyperVoiceLayout::Left,
            2 => HyperVoiceLayout::Right,
            _ => HyperVoiceLayout::Both,
        }
    }
    /// Bit 12 (write): the next sample goes to the left channel.
    #[must_use]
    pub const fn restart(self) -> bool {
        self.0 & 0x1000 != 0
    }
    /// Bit 7.
    #[must_use]
    pub const fn enable(self) -> bool {
        self.0 & 0x0080 != 0
    }
    /// Bits 6..4: divisor of the 24 000 Hz sample clock.
    #[must_use]
    pub const fn divisor(self) -> u8 {
        HYPER_VOICE_DIVISORS[((self.0 >> 4) & 7) as usize]
    }
    /// Bits 3..2.
    #[must_use]
    pub const fn extension(self) -> HyperVoiceExtension {
        match (self.0 >> 2) & 3 {
            0 => HyperVoiceExtension::Unsigned,
            1 => HyperVoiceExtension::UnsignedNegated,
            2 => HyperVoiceExtension::Signed,
            _ => HyperVoiceExtension::Raw,
        }
    }
    /// Bits 1..0: right shift, 0..3.
    #[must_use]
    pub const fn shift(self) -> u8 {
        (self.0 & 3) as u8
    }

    /// Widens an 8-bit sample to the 16-bit output \[14]: the sample sits 8
    /// bits up in a 19-bit value whose top three bits are zero (unsigned),
    /// one (unsigned negated) or the sign (signed); the value is shifted
    /// right arithmetically by the volume shift and the low 16 bits are
    /// kept. The raw mode keeps the sample 8 bits up with no shift.
    /// `single-source (WSdev)`. How the result is scaled into the headphone
    /// mix is U-4369.
    #[must_use]
    pub const fn extend(self, sample: u8) -> i16 {
        let raw = (sample as i32) << 8;
        let wide = match self.extension() {
            HyperVoiceExtension::Unsigned => raw,
            HyperVoiceExtension::UnsignedNegated => raw - 0x1_0000,
            HyperVoiceExtension::Signed => (sample as i8 as i32) << 8,
            HyperVoiceExtension::Raw => return raw as u16 as i16,
        };
        (wide >> self.shift()) as u16 as i16
    }
}

/// Stored sound registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Registers {
    /// Ports `0x80-0x87`: 11-bit frequency values of channels 1..4.
    #[id(1)]
    pub frequency: [u16; 4],
    /// Ports `0x88-0x8B`: left volume in the high nibble, right in the low.
    /// Port `0x89` is also the 8-bit sample of the channel 2 voice mode; the
    /// page lists it under both headings and one byte is stored here
    /// (`inferred`).
    #[id(2)]
    pub volume: [u8; 4],
    /// Port `0x8C`.
    #[id(3)]
    pub sweep_step: i8,
    /// Port `0x8D`, 5 bits: sweep ticks minus one.
    #[id(4)]
    pub sweep_time: u8,
    /// Port `0x8E`.
    #[id(5)]
    pub noise_control: u8,
    /// Port `0x8F`.
    #[id(6)]
    pub wave_base: u8,
    /// Port `0x90`.
    #[id(7)]
    pub channel_control: u8,
    /// Port `0x91`.
    #[id(8)]
    pub output_control: u8,
    /// Port `0x92` (read): the noise shift register.
    #[id(9)]
    pub noise: u16,
    /// Port `0x94`.
    #[id(10)]
    pub voice_volume: u8,
    /// Port `0x95`: test register.
    #[id(11)]
    pub test: u8,
    /// Port `0x9E` (colour): speaker main volume, 2 bits. Levels unverified
    /// (U-4365).
    #[id(12)]
    pub speaker_volume: u8,
    /// Port `0x6A` (colour).
    #[id(13)]
    pub hyper_voice_control: u16,
    /// Port `0x64` (colour): left output sample.
    #[id(14)]
    pub hyper_voice_left: i16,
    /// Port `0x66` (colour): right output sample.
    #[id(15)]
    pub hyper_voice_right: i16,
}

impl Default for Registers {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Registers {
    /// Every port at zero.
    pub const POWER_ON: Self = Self {
        frequency: [0; 4],
        volume: [0; 4],
        sweep_step: 0,
        sweep_time: 0,
        noise_control: 0,
        wave_base: 0,
        channel_control: 0,
        output_control: 0,
        noise: 0,
        voice_volume: 0,
        test: 0,
        speaker_volume: 0,
        hyper_voice_control: 0,
        hyper_voice_left: 0,
        hyper_voice_right: 0,
    };
}
