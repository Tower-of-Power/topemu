// SPDX-License-Identifier: MPL-2.0
//! Strictly peek-only NES APU, DMC DMA, and expansion-audio snapshot
//! (`ADR-0029` §§5.2, 8; `S-NES-APU` §§1–8; `S-NES-EXP` §§1–7; `S-NES-FDS` §4).
//!
//! # Overview
//!
//! Captures live `RP2A03`/`RP2A07`/`UA6527P` channel registers, envelopes,
//! timers, sweep units, triangle linear counter, noise LFSR, DMC reader/buffer
//! and arbiter fetch state, frame-counter timing, and all six merged
//! expansion-audio units (Namco `163`, Sunsoft `5B`, Konami `VRC6`, Famicom
//! Disk System `RP2C33`, Konami `VRC7`, and Nintendo `MMC5`) without mutating
//! any machine register, IRQ latch, or `StateHash`.
//!
//! # Guarantees
//!
//! 1. All reads borrow `&NesMachine` exclusively. No `$4015` Frame IRQ clear,
//!    no DMC DMA fetch, no Namco `163` sound-RAM cursor increment, no `MMC5`
//!    PCM/IRQ acknowledge, and no `StateHash` change occurs. \[1]
//! 2. [`NesExpansionAudioSample`] reports the per-channel pre-routing stem
//!    snapshot for passive debugger audio-monitor remixing (`NesSharedObserver`)
//!    without modifying canonical core mixing or `Play` execution. \[2]
//!
//! # Known unknowns
//!
//! None beyond the underlying audio unknowns (`U-1130`–`U-1136`, `U-1150`–`U-1154`,
//! `U-1158`, `U-1159`, `U-1165`–`U-1167`).
//!
//! # References
//!
//! 1. `crates/top-apu/src/debug.rs:1-395`,
//!    `crates/top-core/src/nes/dma.rs:212-300`,
//!    `crates/top-core/src/nes/machine.rs:515-585`.
//! 2. `crates/top-cart/src/nes/{n163,vrc6,fds,mmc5}.rs`,
//!    `crates/top-nes/src/{sunsoft5b,vrc7_audio}.rs`.

use top_apu::{ApuDebugSnapshot, ExpansionAudioRouting, NesMixerRevision, mix_versioned};
use top_cart::nes::mmc5::mix_mmc5_audio;

use super::{
    FdsBoard, Mmc5Board, N163AudioLevel, N163Board, NesBoard, NesMachine, Sunsoft5bAudio,
    VRC6_STEP_Q15, Vrc6Board,
    vrc7_audio::{VRC7_GAIN, Vrc7Audio},
};

const VRC7_MAX_PARTIAL: i16 = 6 * 256;

/// Peek-only view of the shared DMC DMA arbiter state and most recent sample fetch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesDmcDmaSnapshot {
    /// Arbiter DMC phase (`0 = Idle`, `1 = LoadDelay`, `2 = Pending`, `3 = Dummy`, `4 = Ready`).
    pub phase: u8,
    /// Remaining `$4015.4 = 1` load delay cycles (`0..=4`).
    pub load_delay: u8,
    /// Remaining `$4015.4 = 0` disable delay cycles (`0..=3`).
    pub disable_delay: u8,
    /// Current DMC DMA address latched in the arbiter (`$8000..=$FFFF`).
    pub current_addr: u16,
    /// Whether an unconsumed sample byte is currently staged in the arbiter.
    pub sample_ready: bool,
    /// Physical address of the most recent completed DMC GET fetch.
    pub last_fetch_addr: u16,
    /// Byte read by the most recent completed DMC GET fetch.
    pub last_fetch_byte: u8,
    /// CPU `M2` cycle index of the most recent completed DMC GET fetch.
    pub last_fetch_m2_cycle: u64,
}

/// Peek-only view of one Namco `163` wavetable channel (`0..=7`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesN163ChannelView {
    /// Channel index (`0..=7`; hardware rotates descending from `7` down to `8 - count`).
    pub channel: u8,
    /// `true` when this channel participates in the active time-multiplexed rotation
    /// and chip sound is not disabled via `$E000.6`.
    pub active: bool,
    /// 18-bit phase increment (`$40+8c`, `$42+8c`, `$44+8c[1:0]`).
    pub frequency: u32,
    /// 24-bit phase accumulator (`$41+8c`, `$43+8c`, `$45+8c`).
    pub phase: u32,
    /// Waveform length in 4-bit nibbles (`4..=256`, `256 - ($44+8c & $FC)`).
    pub wave_length: u16,
    /// Waveform start nibble offset in internal 128-byte sound RAM (`$46+8c`).
    pub wave_offset: u8,
    /// 4-bit channel volume (`$47+8c[3:0]`, `0..=15`).
    pub volume: u8,
    /// Current 4-bit waveform nibble (`0..=15`) at `wave_offset.wrapping_add(phase_hi)`.
    pub sample_nibble: u8,
    /// Centered raw DAC sample `(sample_nibble - 8) * volume` (`-120..=105`).
    pub raw_dac: i16,
    /// Gain-scaled signed Q15 sample (`raw_dac.saturating_mul(gain)`) when active, else `0`.
    pub scaled_output: i16,
}

/// Peek-only snapshot of the Namco `163` wavetable audio synthesizer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesN163AudioSnapshot {
    /// Resolved submapper audio level class.
    pub audio_level: N163AudioLevel,
    /// Positive integer gain multiplier applied to raw centered DAC codes.
    pub gain: i16,
    /// `true` when `$E000.6` freezes slot advancement and gates output to zero.
    pub sound_disable: bool,
    /// Active multiplexed channel count (`1..=8`, decoded from `$7F[6:4] + 1`).
    pub active_channel_count: u8,
    /// Channel index (`0..=7`) queued for the next 15-`M2` wavetable slot.
    pub next_slot_channel: u8,
    /// Channel index (`0..=7`) that produced [`Self::held_dac`].
    pub last_slot_channel: u8,
    /// Current 15-`M2` slot prescaler (`0..=14`).
    pub slot_timer: u8,
    /// 7-bit internal sound-RAM cursor (`$F800[6:0]`).
    pub sound_addr: u8,
    /// Whether `$4800` CPU accesses auto-increment `sound_addr` (`$F800.7`).
    pub sound_auto_inc: bool,
    /// Held centered DAC code from the most recent channel slot (`-120..=105`).
    pub held_dac: i16,
    /// Current pre-routing signed Q15 expansion sample.
    pub mixed_sample: i16,
    /// Decoded view of all 8 channel slots (`0..=7`).
    pub channels: [NesN163ChannelView; 8],
    /// Complete 128-byte internal sound RAM image.
    pub sound_ram: [u8; 128],
}

/// Peek-only view of one Sunsoft `5B` PSG channel (`A`, `B`, or `C`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesSunsoft5bChannelView {
    /// Channel index (`0 = A`, `1 = B`, `2 = C`).
    pub channel: u8,
    /// 12-bit tone period register (`R0/R1`, `R2/R3`, `R4/R5`).
    pub tone_period: u16,
    /// Elapsed `÷8` tone prescaled ticks (`0..=4094`).
    pub tone_elapsed: u16,
    /// Current tone square-wave output bit.
    pub tone_high: bool,
    /// `bit 0 = tone enabled`, `bit 1 = noise enabled`, `bit 2 = envelope mode`.
    pub mode_flags: u8,
    /// 4-bit fixed amplitude (`R8+ch[3:0]`, `0..=15`).
    pub fixed_volume: u8,
    /// Current gate-scaled digital DAC level (`0..=32_767`).
    pub output: u16,
}

impl NesSunsoft5bChannelView {
    /// Whether tone output is enabled in mixer register `R7` (`!R7[ch]`).
    #[must_use]
    pub const fn tone_enabled(self) -> bool {
        (self.mode_flags & 0x01) != 0
    }

    /// Whether noise output is enabled in mixer register `R7` (`!R7[ch + 3]`).
    #[must_use]
    pub const fn noise_enabled(self) -> bool {
        (self.mode_flags & 0x02) != 0
    }

    /// Whether amplitude is driven by the hardware envelope (`R8+ch[4]`).
    #[must_use]
    pub const fn envelope_mode(self) -> bool {
        (self.mode_flags & 0x04) != 0
    }
}

/// Peek-only snapshot of the Sunsoft `5B` integrated PSG.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesSunsoft5bAudioSnapshot {
    /// Latched 8-bit PSG register selector (`$C000–$DFFF`).
    pub selector: u8,
    /// Masked 16-register file (`R0..=R15`).
    pub registers: [u8; 16],
    /// Raw mixer control register `R7`.
    pub mixer_control: u8,
    /// 5-bit noise period register (`R6[4:0]`).
    pub noise_period: u8,
    /// Elapsed `÷16` noise prescaled ticks (`0..=30`).
    pub noise_elapsed: u8,
    /// 17-bit noise LFSR word (`1..=$1_FFFF`).
    pub lfsr: u32,
    /// 16-bit envelope period register (`R11`/`R12`).
    pub env_period: u16,
    /// 4-bit envelope shape register (`R13[3:0]`).
    pub env_shape: u8,
    /// Elapsed envelope prescaled ticks.
    pub env_elapsed: u32,
    /// Current 32-step envelope level (`0..=31`).
    pub env_level: u8,
    /// `true` when envelope ramp is ascending.
    pub env_rising: bool,
    /// `true` when envelope is held until the next `R13` write.
    pub env_holding: bool,
    /// Channels `A`, `B`, and `C`.
    pub channels: [NesSunsoft5bChannelView; 3],
    /// Exact unweighted sum `a + b + c` (`0..=98_301`).
    pub unweighted_mix: u32,
    /// Scaled signed Q15 expansion sample (`0..=32_767`).
    pub mixed_sample: i16,
}

/// Peek-only view of one Konami `VRC6` pulse channel (`0` = Pulse 1, `1` = Pulse 2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesVrc6PulseView {
    /// Channel index (`0` = Pulse 1, `1` = Pulse 2).
    pub channel: u8,
    /// Whether the channel is enabled (`$9002.7` / `$A002.7`).
    pub enabled: bool,
    /// Whether duty gating is bypassed (`$9000.7` / `$A000.7`).
    pub ignore_duty: bool,
    /// 3-bit duty threshold (`$9000[6:4]` / `$A000[6:4]`, `0..=7`).
    pub duty: u8,
    /// 4-bit linear volume (`$9000[3:0]` / `$A000[3:0]`, `0..=15`).
    pub volume: u8,
    /// 12-bit divider period (`0..=4095`).
    pub period: u16,
    /// Active `M2` countdown timer (`1..=4096`).
    pub timer: u16,
    /// Current 16-step duty phase (`0..=15`).
    pub phase: u8,
    /// Current 4-bit digital DAC code (`0..=15`).
    pub output: u8,
}

/// Peek-only view of the Konami `VRC6` sawtooth channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesVrc6SawView {
    /// Whether the sawtooth channel is enabled (`$B002.7`).
    pub enabled: bool,
    /// 6-bit accumulator rate (`$B000[5:0]`, `0..=63`).
    pub rate: u8,
    /// 12-bit divider period (`0..=4095`).
    pub period: u16,
    /// Active `M2` countdown timer (`1..=4096`).
    pub timer: u16,
    /// Current 14-step sawtooth phase (`0..=13`).
    pub step: u8,
    /// 8-bit wrapping phase accumulator.
    pub accumulator: u8,
    /// Current 5-bit digital DAC code (`0..=31`).
    pub output: u8,
}

/// Peek-only snapshot of the Konami `VRC6` expansion audio synthesizer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesVrc6AudioSnapshot {
    /// Whether `$9003.0` currently halts divider and phase advancement.
    pub halted: bool,
    /// Effective divider period right shift (`0`, `4`, or `8` from `$9003[2:1]`).
    pub period_shift: u8,
    /// Raw `$9003` scaling register (`bits 2:0`).
    pub audio_scaling: u8,
    /// Pulse 1 and Pulse 2 channels.
    pub pulses: [NesVrc6PulseView; 2],
    /// Sawtooth channel.
    pub saw: NesVrc6SawView,
    /// Combined linear digital DAC code (`0..=61`).
    pub dac_code: u8,
    /// Scaled signed Q15 expansion sample (`dac_code * VRC6_STEP_Q15`).
    pub mixed_sample: i16,
}

/// Peek-only view of one `RP2C33` FDS volume or modulation envelope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesFdsEnvelopeView {
    /// Raw envelope control register (`$4080` or `$4084`).
    pub control: u8,
    /// Current 6-bit gain register (`0..=63`).
    pub gain: u8,
    /// Remaining `M2` countdown cycles until next envelope step.
    pub timer: u32,
}

impl NesFdsEnvelopeView {
    /// Whether automatic envelope stepping is bypassed (`bit 7`).
    #[must_use]
    pub const fn envelope_disabled(self) -> bool {
        (self.control & 0x80) != 0
    }

    /// Whether envelope ramp direction is increasing (`bit 6`).
    #[must_use]
    pub const fn increasing(self) -> bool {
        (self.control & 0x40) != 0
    }

    /// 6-bit envelope speed field (`bits 5:0`).
    #[must_use]
    pub const fn speed(self) -> u8 {
        self.control & 0x3f
    }
}

/// Peek-only snapshot of the Famicom Disk System (`RP2C33`) wavetable synthesizer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesFdsAudioSnapshot {
    /// Whether `$4023.1` enables CPU access to `$4040–$4092` sound registers.
    pub io_enabled: bool,
    /// Raw `$4083` high control bits (`bit 7 = halt wave`, `bit 6 = disable envelopes`).
    pub wave_control: u8,
    /// Whether `$4087.7` halts the modulation oscillator and unlocks `$4088`.
    pub mod_halted: bool,
    /// Raw `$4089` control (`bit 7 = wavetable write enable`, `bits 1:0 = master volume`).
    pub volume_control: u8,
    /// Shared 8-bit envelope master speed (`$408A`).
    pub master_speed: u8,
    /// 12-bit carrier wavetable frequency (`$4082`/`$4083`).
    pub wave_freq: u16,
    /// 16-bit carrier phase accumulator.
    pub wave_accum: u16,
    /// Current 6-bit wavetable playback cursor (`0..=63`).
    pub wave_pos: u8,
    /// Effective modulated carrier pitch step fed into the phase accumulator.
    pub effective_pitch: i32,
    /// 12-bit modulation oscillator frequency (`$4086`/`$4087`).
    pub mod_freq: u16,
    /// 16-bit modulation phase accumulator.
    pub mod_accum: u16,
    /// Current 6-bit modulation table cursor (`0..=63`).
    pub mod_pos: u8,
    /// Signed 7-bit modulation counter bias (`-64..=+63`).
    pub mod_counter: i8,
    /// Carrier volume envelope (`$4080`).
    pub volume_env: NesFdsEnvelopeView,
    /// Modulation depth envelope (`$4084`).
    pub mod_env: NesFdsEnvelopeView,
    /// Current 6-bit pre-filter wavetable DAC level (`0..=63`).
    pub dac: u8,
    /// Q16 state of the `~2 kHz` 1-pole analog low-pass filter.
    pub filter_q16: i32,
    /// Filtered signed Q15 expansion sample.
    pub mixed_sample: i16,
    /// 64-entry 6-bit carrier wavetable RAM (`$4040–$407F`).
    pub wave_table: [u8; 64],
    /// 64-slot 3-bit modulation step table (`$4088`).
    pub mod_table: [u8; 64],
}

impl NesFdsAudioSnapshot {
    /// Whether `$4083.7` halts wavetable phase advancement.
    #[must_use]
    pub const fn wave_halted(&self) -> bool {
        (self.wave_control & 0x80) != 0
    }

    /// Whether `$4083.6` disables volume and modulation envelopes.
    #[must_use]
    pub const fn envelopes_disabled(&self) -> bool {
        (self.wave_control & 0x40) != 0
    }

    /// Whether `$4089.7` unlocks `$4040–$407F` writes and holds the DAC.
    #[must_use]
    pub const fn wave_write_enabled(&self) -> bool {
        (self.volume_control & 0x80) != 0
    }

    /// 2-bit master volume code (`0 = 1`, `1 = 2/3`, `2 = 1/2`, `3 = 2/5`).
    #[must_use]
    pub const fn master_volume(&self) -> u8 {
        self.volume_control & 0x03
    }
}

/// Peek-only view of one Konami `VRC7` (`DS1001` OPLL) melody channel (`0..=5`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesVrc7ChannelView {
    /// Melody channel index (`0..=5`).
    pub channel: u8,
    /// 9-bit frequency number (`$10+ch` and `$20+ch[0]`, `0..=511`).
    pub fnum: u16,
    /// 3-bit octave block (`$20+ch[3:1]`, `0..=7`).
    pub block: u8,
    /// Key-on trigger bit (`$20+ch[4]`).
    pub key_on: bool,
    /// Sustain release-rate override bit (`$20+ch[5]`).
    pub sustain: bool,
    /// Selected patch (`0` = writable user patch, `1..=15` = DS1001 ROM patch).
    pub instrument: u8,
    /// 4-bit attenuation (`0` = loudest, `15` = quietest; `$30+ch[3:0]`).
    pub volume: u8,
    /// Centered per-channel carrier output code (`-256..=+255`).
    pub raw_output: i16,
    /// Gain-scaled per-channel Q15 contribution (`raw_output.saturating_mul(16)`).
    pub scaled_output: i16,
}

/// Peek-only snapshot of the sibling Konami `VRC7` (`DS1001` OPLL) synthesizer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesVrc7AudioSnapshot {
    /// Whether `$E000.6` holds the synthesizer silenced and reset.
    pub sound_disable: bool,
    /// Latched OPLL register address (`$9010`).
    pub addr_latch: u8,
    /// Remaining write-cooldown VRC7 master clocks (`0..=84`).
    pub write_busy_clocks: u8,
    /// Next 4-master-clock OPLL operator step (`0..=17`).
    pub opll_step: u8,
    /// Low 4 bits of OPLL test register `$0F`.
    pub test_reg: u8,
    /// 9-bit tremolo (AM) LFO shift word.
    pub am_word: u16,
    /// Tremolo (AM) direction (`true` = descending).
    pub am_down: bool,
    /// Current 4-bit tremolo (AM) attenuation level (`0..=13`).
    pub am_level: u8,
    /// 10-bit vibrato LFO sample counter.
    pub vibrato_sample: u16,
    /// 3-bit vibrato LFO phase position (`0..=7`).
    pub vibrato_position: u8,
    /// Writable user instrument 0 registers (`$00–$07`).
    pub user_patch: [u8; 8],
    /// Six melody channels (`0..=5`).
    pub channels: [NesVrc7ChannelView; 6],
    /// Held signed Q15 expansion sample.
    pub mixed_sample: i16,
}

/// Peek-only view of one Nintendo `MMC5` pulse channel (`0` = Pulse 1, `1` = Pulse 2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesMmc5PulseView {
    /// Channel index (`0` = Pulse 1, `1` = Pulse 2).
    pub channel: u8,
    /// Whether `$5015` enables this pulse channel.
    pub enabled: bool,
    /// Raw `$5000`/`$5004` control byte (`duty`, `length halt`, `const vol`, `vol/period`).
    pub control: u8,
    /// 11-bit timer period (`0..=2047`).
    pub period: u16,
    /// Active 11-bit divider countdown (`0..=2047`).
    pub timer: u16,
    /// Current 8-step duty phase (`0..=7`).
    pub duty_pos: u8,
    /// Remaining length counter ticks.
    pub length_counter: u8,
    /// Envelope restart flag pending next 240 Hz tick.
    pub env_start: bool,
    /// 4-bit envelope divider (`0..=15`).
    pub env_divider: u8,
    /// 4-bit envelope decay counter (`0..=15`).
    pub env_decay: u8,
    /// Effective 4-bit channel volume (`0..=15`).
    pub volume: u8,
    /// Current 4-bit digital DAC code (`0..=15`).
    pub output: u8,
}

impl NesMmc5PulseView {
    /// 2-bit duty waveform index (`$5000[7:6]` / `$5004[7:6]`).
    #[must_use]
    pub const fn duty(self) -> u8 {
        self.control >> 6
    }

    /// Length counter halt / envelope loop flag (`bit 5`).
    #[must_use]
    pub const fn length_halt(self) -> bool {
        (self.control & 0x20) != 0
    }

    /// Constant volume flag (`bit 4`).
    #[must_use]
    pub const fn constant_volume(self) -> bool {
        (self.control & 0x10) != 0
    }
}

/// Peek-only view of the Nintendo `MMC5` 8-bit PCM channel (`$5010`/`$5011`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesMmc5PcmView {
    /// `true` for `$8000–$BFFF` read mode, `false` for `$5011` write mode.
    pub read_mode: bool,
    /// Whether `$5010.7` enables PCM zero-byte IRQ.
    pub irq_enabled: bool,
    /// Whether PCM zero-byte IRQ trip latch is currently set.
    pub irq_pending: bool,
    /// Current held 8-bit unsigned PCM DAC level (`0..=255`).
    pub dac: u8,
}

/// Peek-only snapshot of the Nintendo `MMC5` expansion audio synthesizer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesMmc5AudioSnapshot {
    /// `$5015` pulse enable bits (`bits 1:0`).
    pub pulse_enable: u8,
    /// Alternating `÷2` `M2` pulse-timer phase.
    pub apu_phase: bool,
    /// Independent ~240 Hz (`7458` `M2`) envelope/length divider counter.
    pub frame_counter: u16,
    /// Pulse 1 and Pulse 2 channels.
    pub pulses: [NesMmc5PulseView; 2],
    /// 8-bit write/read-mode PCM channel.
    pub pcm: NesMmc5PcmView,
    /// Inverted signed Q15 expansion sample matching `Mmc5Board::audio_sample`.
    pub mixed_sample: i16,
}

/// Active cartridge expansion-audio unit snapshot, if mounted and audible.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesExpansionAudioSnapshot {
    None,
    N163(NesN163AudioSnapshot),
    Sunsoft5b(NesSunsoft5bAudioSnapshot),
    Vrc6(NesVrc6AudioSnapshot),
    Fds(NesFdsAudioSnapshot),
    Vrc7(NesVrc7AudioSnapshot),
    Mmc5(NesMmc5AudioSnapshot),
}

/// Per-channel pre-routing expansion-audio sample emitted passively to debugger
/// audio monitors (`Inspect` only; zero overhead in `Play`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesExpansionAudioSample {
    None,
    /// Namco `163` time-multiplexed slot sample.
    N163 {
        channel: u8,
        raw_dac: i16,
        gain: i16,
        disabled: bool,
    },
    /// Sunsoft `5B` three-channel digital DAC levels (`[A, B, C]`, `0..=32_767`).
    Sunsoft5b {
        channels: [u16; 3],
    },
    /// Konami `VRC6` linear digital DAC codes (`pulse1`, `pulse2` in `0..=15`, `saw` in `0..=31`).
    Vrc6 {
        pulse1: u8,
        pulse2: u8,
        saw: u8,
    },
    /// Famicom Disk System (`RP2C33`) single-channel filtered Q15 wavetable sample.
    Fds {
        sample: i16,
    },
    /// Konami `VRC7` (`DS1001`) six centered melody channel outputs (`-256..=+255`).
    Vrc7 {
        channels: [i16; 6],
        disabled: bool,
    },
    /// Nintendo `MMC5` pulse 1/2 DAC codes (`0..=15`) and 8-bit PCM DAC (`0..=255`).
    Mmc5 {
        pulse1: u8,
        pulse2: u8,
        pcm: u8,
    },
    /// Unattributed signed Q15 expansion sample (e.g., scripted test injection).
    Raw(i16),
}

impl NesExpansionAudioSample {
    /// Unmuted signed Q15 expansion stem matching the core mixer input.
    #[must_use]
    pub fn unmuted_sample(self) -> i16 {
        match self {
            Self::None => 0,
            Self::N163 {
                raw_dac,
                gain,
                disabled,
                ..
            } => {
                if disabled {
                    0
                } else {
                    raw_dac.saturating_mul(gain)
                }
            }
            Self::Sunsoft5b { channels } => {
                let mix = u32::from(channels[0]) + u32::from(channels[1]) + u32::from(channels[2]);
                i16::try_from((mix + 1) / 3).unwrap_or(i16::MAX)
            }
            Self::Vrc6 {
                pulse1,
                pulse2,
                saw,
            } => i16::from(pulse1 + pulse2 + saw).saturating_mul(VRC6_STEP_Q15),
            Self::Fds { sample } | Self::Raw(sample) => sample,
            Self::Vrc7 { channels, disabled } => {
                if disabled {
                    0
                } else {
                    channels
                        .into_iter()
                        .fold(0i16, i16::saturating_add)
                        .clamp(-VRC7_MAX_PARTIAL, VRC7_MAX_PARTIAL)
                        .saturating_mul(VRC7_GAIN)
                }
            }
            Self::Mmc5 {
                pulse1,
                pulse2,
                pcm,
            } => mix_mmc5_audio(pulse1, pulse2, pcm),
        }
    }
}

/// Complete peek-only snapshot of live NES APU, DMC DMA, and expansion audio.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NesApuSnapshot {
    /// Digital 2A03/2A07/UA6527P channel and frame-counter state.
    pub apu: ApuDebugSnapshot,
    /// Shared DMC DMA arbiter status and last sample fetch metadata.
    pub dmc_dma: NesDmcDmaSnapshot,
    /// Active console expansion-audio return routing profile.
    pub expansion_routing: ExpansionAudioRouting,
    /// Active canonical mixer revision.
    pub mixer_revision: NesMixerRevision,
    /// Pre-routing signed Q15 cartridge expansion-audio stem.
    pub expansion_sample_raw: i16,
    /// Post-routing signed Q15 expansion stem admitted into the console mixer.
    pub expansion_sample_routed: i16,
    /// Current combined Ricoh DAC + routed expansion mixed level fed to the 48 kHz integrator.
    pub mixed_level: i32,
    /// Per-channel expansion-audio unit snapshot, when present.
    pub expansion: NesExpansionAudioSnapshot,
    /// Current CPU `M2` cycle counter.
    pub m2_cycle: u64,
    /// Current APU GET (`false`) / PUT (`true`) cycle phase.
    pub is_put_phase: bool,
}

impl NesApuSnapshot {
    /// Per-channel pre-routing expansion sample matching [`Self::expansion_sample_raw`].
    #[must_use]
    pub const fn expansion_audio_sample(&self) -> NesExpansionAudioSample {
        match self.expansion {
            NesExpansionAudioSnapshot::N163(n163) => NesExpansionAudioSample::N163 {
                channel: n163.last_slot_channel,
                raw_dac: n163.held_dac,
                gain: n163.gain,
                disabled: n163.sound_disable,
            },
            NesExpansionAudioSnapshot::Sunsoft5b(s5b) => NesExpansionAudioSample::Sunsoft5b {
                channels: [
                    s5b.channels[0].output,
                    s5b.channels[1].output,
                    s5b.channels[2].output,
                ],
            },
            NesExpansionAudioSnapshot::Vrc6(vrc6) => NesExpansionAudioSample::Vrc6 {
                pulse1: vrc6.pulses[0].output,
                pulse2: vrc6.pulses[1].output,
                saw: vrc6.saw.output,
            },
            NesExpansionAudioSnapshot::Fds(fds) => NesExpansionAudioSample::Fds {
                sample: fds.mixed_sample,
            },
            NesExpansionAudioSnapshot::Vrc7(vrc7) => NesExpansionAudioSample::Vrc7 {
                channels: [
                    vrc7.channels[0].raw_output,
                    vrc7.channels[1].raw_output,
                    vrc7.channels[2].raw_output,
                    vrc7.channels[3].raw_output,
                    vrc7.channels[4].raw_output,
                    vrc7.channels[5].raw_output,
                ],
                disabled: vrc7.sound_disable,
            },
            NesExpansionAudioSnapshot::Mmc5(mmc5) => NesExpansionAudioSample::Mmc5 {
                pulse1: mmc5.pulses[0].output,
                pulse2: mmc5.pulses[1].output,
                pcm: mmc5.pcm.dac,
            },
            NesExpansionAudioSnapshot::None => {
                if self.expansion_sample_raw == 0 {
                    NesExpansionAudioSample::None
                } else {
                    NesExpansionAudioSample::Raw(self.expansion_sample_raw)
                }
            }
        }
    }
}

#[must_use]
pub(super) fn capture(machine: &NesMachine) -> NesApuSnapshot {
    let apu = machine.apu.debug_snapshot();
    let dma = machine.dma.state;
    let dmc_dma = NesDmcDmaSnapshot {
        phase: dma.dmc_phase,
        load_delay: dma.dmc_load_delay,
        disable_delay: dma.dmc_disable_delay,
        current_addr: dma.dmc_addr,
        sample_ready: dma.dmc_sample_ready,
        last_fetch_addr: dma.dmc_last_addr,
        last_fetch_byte: dma.dmc_last_byte,
        last_fetch_m2_cycle: dma.dmc_last_m2_cycle,
    };
    let expansion_routing = machine.config.expansion_routing;
    let mixer_revision = machine.config.mixer_revision;
    let expansion_sample_raw = machine.expansion_sample();
    let expansion_sample_routed = expansion_routing.route_expansion(expansion_sample_raw);
    let mixed_level = mix_versioned(
        mixer_revision,
        expansion_routing,
        apu.stems,
        expansion_sample_raw,
    );
    let expansion = if let Some(unit) = machine.audio.sunsoft5b() {
        NesExpansionAudioSnapshot::Sunsoft5b(capture_sunsoft5b(unit))
    } else if let Some(vrc7) = &machine.vrc7_audio {
        NesExpansionAudioSnapshot::Vrc7(capture_vrc7(vrc7))
    } else {
        match &machine.cart {
            NesBoard::N163(board) if board.config().expansion_audio => {
                NesExpansionAudioSnapshot::N163(capture_n163(board))
            }
            NesBoard::Vrc6(board) if board.has_expansion_audio() => {
                NesExpansionAudioSnapshot::Vrc6(capture_vrc6(board))
            }
            NesBoard::Fds(board) => NesExpansionAudioSnapshot::Fds(capture_fds(board)),
            NesBoard::Mmc5(board) if board.has_expansion_audio() => {
                NesExpansionAudioSnapshot::Mmc5(capture_mmc5(board))
            }
            _ => NesExpansionAudioSnapshot::None,
        }
    };

    NesApuSnapshot {
        apu,
        dmc_dma,
        expansion_routing,
        mixer_revision,
        expansion_sample_raw,
        expansion_sample_routed,
        mixed_level,
        expansion,
        m2_cycle: machine.board.m2_cycle,
        is_put_phase: machine.board.is_put(),
    }
}

fn capture_n163(board: &N163Board) -> NesN163AudioSnapshot {
    let state = board.save_state();
    let audio_level = board.audio_level();
    let gain = audio_level.gain();
    let ram = &state.sound_ram;
    let extra = (ram[0x7f] >> 4) & 0x07;
    let active_channel_count = extra + 1;
    let min_channel = 7 - extra;

    let channels = core::array::from_fn(|ch| {
        let base = 0x40 + ch * 8;
        let frequency = u32::from(ram[base])
            | (u32::from(ram[base + 2]) << 8)
            | (u32::from(ram[base + 4] & 0x03) << 16);
        let phase = u32::from(ram[base + 1])
            | (u32::from(ram[base + 3]) << 8)
            | (u32::from(ram[base + 5]) << 16);
        let wave_length = 256u16 - u16::from(ram[base + 4] & 0xfc);
        let wave_offset = ram[base + 6];
        let volume = ram[base + 7] & 0x0f;
        let nibble_index = wave_offset.wrapping_add(ram[base + 5]);
        let packed = ram[usize::from(nibble_index >> 1)];
        let sample_nibble = if (nibble_index & 1) == 0 {
            packed & 0x0f
        } else {
            packed >> 4
        };
        let raw_dac = (i16::from(sample_nibble) - 8) * i16::from(volume);
        let channel = u8::try_from(ch).unwrap_or(0);
        let active = channel >= min_channel && !state.sound_disable;
        let scaled_output = if active {
            raw_dac.saturating_mul(gain)
        } else {
            0
        };
        NesN163ChannelView {
            channel,
            active,
            frequency,
            phase,
            wave_length,
            wave_offset,
            volume,
            sample_nibble,
            raw_dac,
            scaled_output,
        }
    });

    let mixed_sample = if state.sound_disable {
        0
    } else {
        state.held_dac.saturating_mul(gain)
    };

    NesN163AudioSnapshot {
        audio_level,
        gain,
        sound_disable: state.sound_disable,
        active_channel_count,
        next_slot_channel: state.audio_channel & 7,
        last_slot_channel: board.last_audio_channel(),
        slot_timer: state.audio_timer,
        sound_addr: state.sound_addr,
        sound_auto_inc: state.sound_auto_inc,
        held_dac: state.held_dac,
        mixed_sample,
        channels,
        sound_ram: state.sound_ram,
    }
}

fn capture_sunsoft5b(unit: &Sunsoft5bAudio) -> NesSunsoft5bAudioSnapshot {
    let snap = unit.save_state();
    let out = unit.output();
    let mixer = snap.regs[7];
    let channels = core::array::from_fn(|ch| {
        let tone_period =
            u16::from(snap.regs[ch * 2]) | (u16::from(snap.regs[ch * 2 + 1] & 0x0f) << 8);
        let tone_high = ((snap.tone_bits >> ch) & 1) != 0;
        let tone_en = ((mixer >> ch) & 1) == 0;
        let noise_en = ((mixer >> (ch + 3)) & 1) == 0;
        let amp_reg = snap.regs[8 + ch];
        let env_mode = (amp_reg & 0x10) != 0;
        let mode_flags = u8::from(tone_en) | (u8::from(noise_en) << 1) | (u8::from(env_mode) << 2);
        NesSunsoft5bChannelView {
            channel: u8::try_from(ch).unwrap_or(0),
            tone_period,
            tone_elapsed: snap.tone_elapsed[ch],
            tone_high,
            mode_flags,
            fixed_volume: amp_reg & 0x0f,
            output: out.channels()[ch],
        }
    });
    let env_period = u16::from(snap.regs[11]) | (u16::from(snap.regs[12]) << 8);
    NesSunsoft5bAudioSnapshot {
        selector: snap.selector,
        registers: snap.regs,
        mixer_control: mixer,
        noise_period: snap.regs[6] & 0x1f,
        noise_elapsed: snap.noise_elapsed,
        lfsr: snap.lfsr,
        env_period,
        env_shape: snap.regs[13] & 0x0f,
        env_elapsed: snap.env_elapsed,
        env_level: snap.env_level,
        env_rising: snap.env_rising,
        env_holding: snap.env_holding,
        channels,
        unweighted_mix: out.mix,
        mixed_sample: unit.audio_sample(),
    }
}

fn capture_vrc6(board: &Vrc6Board) -> NesVrc6AudioSnapshot {
    let state = board.save_state();
    let period_shift = if (state.audio_scaling & 0x04) != 0 {
        8
    } else if (state.audio_scaling & 0x02) != 0 {
        4
    } else {
        0
    };
    let pulses = core::array::from_fn(|ch| {
        let p = state.pulses[ch];
        NesVrc6PulseView {
            channel: u8::try_from(ch).unwrap_or(0),
            enabled: p.enabled,
            ignore_duty: (p.control & 0x80) != 0,
            duty: (p.control >> 4) & 0x07,
            volume: p.control & 0x0f,
            period: p.period,
            timer: p.timer,
            phase: p.phase,
            output: p.output(),
        }
    });
    let saw = NesVrc6SawView {
        enabled: state.saw.enabled,
        rate: state.saw.rate,
        period: state.saw.period,
        timer: state.saw.timer,
        step: state.saw.step,
        accumulator: state.saw.accumulator,
        output: state.saw.output(),
    };
    let dac_code = state.audio_code();
    NesVrc6AudioSnapshot {
        halted: (state.audio_scaling & 0x01) != 0,
        period_shift,
        audio_scaling: state.audio_scaling,
        pulses,
        saw,
        dac_code,
        mixed_sample: board.audio_sample_for_state(&state),
    }
}

fn capture_fds(board: &FdsBoard) -> NesFdsAudioSnapshot {
    let drive = board.debug_drive();
    let audio = board.debug_audio();
    NesFdsAudioSnapshot {
        io_enabled: (drive.io_enable & 0x02) != 0,
        wave_control: audio.wave_control,
        mod_halted: audio.mod_halted,
        volume_control: audio.volume_control,
        master_speed: audio.master_speed,
        wave_freq: audio.wave_freq,
        wave_accum: audio.wave_accum,
        wave_pos: audio.wave_pos,
        effective_pitch: audio.effective_pitch,
        mod_freq: audio.mod_freq,
        mod_accum: audio.mod_accum,
        mod_pos: audio.mod_pos,
        mod_counter: audio.mod_counter,
        volume_env: NesFdsEnvelopeView {
            control: audio.volume.control,
            gain: audio.volume.gain,
            timer: audio.volume.timer,
        },
        mod_env: NesFdsEnvelopeView {
            control: audio.depth.control,
            gain: audio.depth.gain,
            timer: audio.depth.timer,
        },
        dac: audio.dac,
        filter_q16: audio.filter,
        mixed_sample: audio.sample,
        wave_table: audio.wave,
        mod_table: audio.modulation,
    }
}

fn capture_vrc7(unit: &Vrc7Audio) -> NesVrc7AudioSnapshot {
    let state = unit.save_state();
    let raw_outputs = unit.channel_outputs();
    let (am_word, am_down, am_level) = state.opll.tremolo_phase();
    let (vibrato_sample, vibrato_position) = state.opll.vibrato_phase();
    let channels = core::array::from_fn(|ch| {
        let idx = u8::try_from(ch).unwrap_or(0);
        let (fnum_lo, control, inst_vol) = state.opll.channel_regs(idx).unwrap_or((0, 0, 0));
        let fnum = u16::from(fnum_lo) | (u16::from(control & 0x01) << 8);
        let raw_output = raw_outputs[ch];
        NesVrc7ChannelView {
            channel: idx,
            fnum,
            block: (control >> 1) & 0x07,
            key_on: (control & 0x10) != 0,
            sustain: (control & 0x20) != 0,
            instrument: inst_vol >> 4,
            volume: inst_vol & 0x0f,
            raw_output,
            scaled_output: raw_output.saturating_mul(VRC7_GAIN),
        }
    });
    NesVrc7AudioSnapshot {
        sound_disable: state.sound_disable,
        addr_latch: state.addr_latch,
        write_busy_clocks: state.write_busy_clocks,
        opll_step: state.opll.step(),
        test_reg: state.opll.test_reg(),
        am_word,
        am_down,
        am_level,
        vibrato_sample,
        vibrato_position,
        user_patch: state.opll.user_patch(),
        channels,
        mixed_sample: state.held_stem,
    }
}

fn capture_mmc5(board: &Mmc5Board) -> NesMmc5AudioSnapshot {
    let state = board.save_state();
    let audio = &state.audio;
    let pulses = core::array::from_fn(|ch| {
        let p = audio.pulses[ch];
        let idx = u8::try_from(ch).unwrap_or(0);
        NesMmc5PulseView {
            channel: idx,
            enabled: (audio.pulse_enable & (1u8 << idx)) != 0,
            control: p.control,
            period: p.period,
            timer: p.timer,
            duty_pos: p.duty_pos,
            length_counter: p.length,
            env_start: p.env_start,
            env_divider: p.env_divider,
            env_decay: p.env_decay,
            volume: p.volume(),
            output: p.output(),
        }
    });
    let pcm = NesMmc5PcmView {
        read_mode: audio.pcm_read_mode(),
        irq_enabled: audio.pcm_irq_enabled(),
        irq_pending: audio.pcm_irq_pending(),
        dac: audio.pcm_dac,
    };
    NesMmc5AudioSnapshot {
        pulse_enable: audio.pulse_enable,
        apu_phase: audio.apu_phase,
        frame_counter: audio.frame_counter,
        pulses,
        pcm,
        mixed_sample: board.audio_sample_for_state(&state),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        FDS_BIOS_LEN, Fme7Board, Fme7Config, Mirroring, Mmc5Config, Mmc5Revision, N163Config, Nes,
        NesBoardTrait, NesBootMedia, NesConfig, NesConsoleProfile, Vrc6Config, Vrc6Variant,
        Vrc7Board, Vrc7Config, Vrc7Variant,
    };
    use super::super::{prelude::*, tests::tamper};
    use super::*;
    use crate::System;
    use alloc::{vec, vec::Vec};
    use core::num::NonZeroU64;
    use sha2::{Digest, Sha256};

    fn boot_fc(board: NesBoard) -> System<Nes> {
        System::<Nes>::nes_power_on_board_media(
            NesConfig::new(NesConsoleProfile::FamicomRf),
            board,
            NesBootMedia {
                patch_digests: &[],
                battery_ram: None,
                tape: None,
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    fn dummy_prg(len: usize) -> Vec<u8> {
        let mut prg = vec![0xeau8; len];
        prg[len - 4..len - 2].copy_from_slice(&[0x00, 0x80]);
        prg
    }

    fn assert_apu_peek_preserves_hash(sys: &mut System<Nes>) -> NesApuSnapshot {
        let (mut scratch, mut cache) = sys.hash_tools();
        let before = sys.state_hash(&mut scratch, &mut cache).unwrap();
        let snap = sys.nes_debug_view().apu_snapshot();
        assert_eq!(sys.state_hash(&mut scratch, &mut cache).unwrap(), before);
        snap
    }

    #[test]
    fn apu_snapshot_decodes_n163_and_sunsoft5b_expansion_channels_without_mutating_state() {
        let prg = dummy_prg(8 * 0x2000);
        let n163 = N163Board::new(
            prg.clone().into_boxed_slice(),
            vec![0u8; 8 * 0x0400].into_boxed_slice(),
            N163Config {
                audio_level: N163AudioLevel::Low,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                chr_ram_len: 0,
                prg_battery: false,
                sound_ram_battery: false,
                expansion_audio: true,
                payload_sha256: [0x11; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_fc(NesBoard::N163(n163));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0xf800, 0x80, 0);
            cart.write_cpu(0x4800, 0xff, 1);
            cart.write_cpu(0xf800, 0xf8, 2);
            for (idx, byte) in [0x00u8, 0x00, 0x04, 0x00, 0xfc, 0x00, 0x00, 0x1f]
                .into_iter()
                .enumerate()
            {
                cart.write_cpu(0x4800, byte, 3 + u64::try_from(idx).unwrap_or(0));
            }
            for m2 in 20..35u64 {
                cart.tick_m2(m2);
            }
        });
        let snap = assert_apu_peek_preserves_hash(&mut sys);
        assert_eq!(
            snap.expansion_routing,
            ExpansionAudioRouting::StockFamicomLoop
        );
        let NesExpansionAudioSnapshot::N163(n163_view) = snap.expansion else {
            panic!("expected N163 expansion snapshot");
        };
        assert_eq!(n163_view.active_channel_count, 2);
        assert!(n163_view.channels[7].active);
        assert_eq!(n163_view.held_dac, (15 - 8) * 15);
        assert_eq!(
            n163_view.mixed_sample,
            n163_view.held_dac.saturating_mul(n163_view.gain)
        );

        let fme7 = Fme7Board::new(
            prg.into_boxed_slice(),
            vec![0u8; 8 * 0x0400].into_boxed_slice(),
            Fme7Config {
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                chr_ram_len: 0,
                battery: false,
                bus_conflicts: false,
                expansion_audio: true,
                payload_sha256: [0x22; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_fc(NesBoard::Fme7(fme7));
        tamper(&mut sys, |m| {
            let (_, mut bus) = m.cpu_bus();
            for (reg, val) in [(0u8, 0x10u8), (7, 0x3e), (8, 0x0f)] {
                bus.write(0xc000, reg);
                bus.write(0xe000, val);
            }
        });
        let snap = assert_apu_peek_preserves_hash(&mut sys);
        let NesExpansionAudioSnapshot::Sunsoft5b(s5b) = snap.expansion else {
            panic!("expected Sunsoft 5B expansion snapshot");
        };
        assert_eq!(s5b.channels[0].tone_period, 0x10);
        assert!(s5b.channels[0].tone_enabled());
        assert_eq!(s5b.channels[0].fixed_volume, 15);
    }

    #[test]
    fn apu_snapshot_decodes_vrc6_and_mmc5_expansion_channels_without_mutating_state() {
        let vrc6 = Vrc6Board::new(
            dummy_prg(4 * 0x4000).into_boxed_slice(),
            vec![0u8; 8 * 0x0400].into_boxed_slice(),
            Vrc6Config {
                variant: Vrc6Variant::Vrc6a,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                chr_ram_len: 0,
                battery: false,
                expansion_audio: true,
                payload_sha256: [0x33; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_fc(NesBoard::Vrc6(vrc6));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x9000, 0x8f, 0); // P1 ignore duty, vol 15
            cart.write_cpu(0x9002, 0x80, 1); // P1 enable
            cart.write_cpu(0xa000, 0x7a, 2); // P2 duty 7, vol 10
            cart.write_cpu(0xa002, 0x80, 3); // P2 enable
            cart.write_cpu(0xb000, 0x10, 4); // Saw rate 16
            cart.write_cpu(0xb002, 0x80, 5); // Saw enable
            for m2 in 6..12u64 {
                cart.tick_m2(m2);
            }
        });
        let snap = assert_apu_peek_preserves_hash(&mut sys);
        let NesExpansionAudioSnapshot::Vrc6(v) = snap.expansion else {
            panic!("expected VRC6 expansion snapshot");
        };
        assert!(v.pulses[0].enabled && v.pulses[0].ignore_duty);
        assert_eq!(v.pulses[0].output, 15);
        assert_eq!(v.pulses[1].output, 10);
        assert!(v.saw.enabled && v.saw.output > 0);
        assert_eq!(
            snap.expansion_audio_sample().unmuted_sample(),
            v.mixed_sample
        );

        let mmc5 = Mmc5Board::new(
            dummy_prg(8 * 0x2000).into_boxed_slice(),
            vec![0u8; 8 * 0x0400].into_boxed_slice(),
            Mmc5Config {
                revision: Mmc5Revision::Mmc5,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                prg_nvram_len: 0,
                chr_ram_len: 0,
                split_sl_wiring: true,
                expansion_audio: true,
                payload_sha256: [0x44; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_fc(NesBoard::Mmc5(mmc5));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x5015, 0x03, 0);
            cart.write_cpu(0x5000, 0xbf, 1); // P1 duty 2, halt, const vol 15
            cart.write_cpu(0x5002, 0x10, 2);
            cart.write_cpu(0x5003, 0x08, 3); // load length -> duty_pos 0 -> bit 0
            cart.write_cpu(0x5011, 0x40, 4); // PCM DAC = 64
            for m2 in 5..40u64 {
                cart.tick_m2(m2);
            }
        });
        let snap = assert_apu_peek_preserves_hash(&mut sys);
        let NesExpansionAudioSnapshot::Mmc5(m) = snap.expansion else {
            panic!("expected MMC5 expansion snapshot");
        };
        assert!(m.pulses[0].enabled);
        assert_eq!(m.pcm.dac, 0x40);
        assert!(m.mixed_sample < 0);
        assert_eq!(
            snap.expansion_audio_sample().unmuted_sample(),
            m.mixed_sample
        );
    }

    #[test]
    fn apu_snapshot_decodes_fds_and_vrc7_expansion_channels_without_mutating_state() {
        let mut bios = [0xeau8; FDS_BIOS_LEN];
        bios[FDS_BIOS_LEN - 4..FDS_BIOS_LEN - 2].copy_from_slice(&[0x00, 0xe0]);
        let bios_hash: [u8; 32] = Sha256::digest(bios).into();
        let mut disk = vec![0u8; 65_500];
        disk[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
        disk[56] = 2;
        let fds = FdsBoard::mount_verified(Some(&bios), bios_hash, &disk, None, false).unwrap();
        let mut sys = boot_fc(NesBoard::Fds(fds));
        tamper(&mut sys, |m| {
            let cart = &mut m.cart;
            cart.write_cpu(0x4023, 0x02, 0);
            cart.write_cpu(0x4089, 0x80, 1);
            cart.write_cpu(0x4040, 0x3f, 2);
            cart.write_cpu(0x4080, 0xa0, 3); // gain 32
            cart.write_cpu(0x4082, 0x40, 4);
            cart.write_cpu(0x4083, 0x01, 5); // unhalt wave
            cart.write_cpu(0x4089, 0x00, 6); // unlock playback
            for m2 in 7..25u64 {
                cart.tick_m2(m2);
            }
        });
        let snap = assert_apu_peek_preserves_hash(&mut sys);
        let NesExpansionAudioSnapshot::Fds(f) = snap.expansion else {
            panic!("expected FDS expansion snapshot");
        };
        assert!(f.io_enabled);
        assert!(!f.wave_halted());
        assert_eq!(f.wave_table[0], 0x3f);
        assert!(f.dac > 0 && f.mixed_sample > 0);
        assert_eq!(
            snap.expansion_audio_sample().unmuted_sample(),
            f.mixed_sample
        );

        let vrc7 = Vrc7Board::new(
            dummy_prg(8 * 0x2000).into_boxed_slice(),
            vec![0u8; 8 * 0x0400].into_boxed_slice(),
            Vrc7Config {
                variant: Vrc7Variant::Vrc7a,
                mirroring: Mirroring::Vertical,
                prg_ram_len: 0,
                chr_ram_len: 0,
                battery: false,
                expansion_audio: true,
                payload_sha256: [0x55; 32],
            },
            None,
        )
        .unwrap();
        let mut sys = boot_fc(NesBoard::Vrc7(vrc7));
        tamper(&mut sys, |m| {
            let timing = m.config.profile.timing();
            let vrc7_audio = m.vrc7_audio.as_mut().unwrap();
            for (reg, val) in [(0x30u8, 0x10u8), (0x10, 0xac), (0x20, 0x18)] {
                vrc7_audio.write_strobe(super::super::AudioStrobe::WriteReg {
                    addr: 0x9010,
                    value: reg,
                });
                for _ in 0..3 {
                    vrc7_audio.step(timing);
                }
                vrc7_audio.write_strobe(super::super::AudioStrobe::WriteReg {
                    addr: 0x9030,
                    value: val,
                });
                for _ in 0..21 {
                    vrc7_audio.step(timing);
                }
            }
            for _ in 0..180 {
                vrc7_audio.step(timing);
            }
        });
        let snap = assert_apu_peek_preserves_hash(&mut sys);
        let NesExpansionAudioSnapshot::Vrc7(v7) = snap.expansion else {
            panic!("expected VRC7 expansion snapshot");
        };
        assert!(!v7.sound_disable);
        assert_eq!(v7.channels[0].fnum, 0x0ac);
        assert_eq!(v7.channels[0].block, 4);
        assert!(v7.channels[0].key_on);
        assert_eq!(v7.channels[0].instrument, 1);
        assert_eq!(v7.channels[0].volume, 0);
    }
}
