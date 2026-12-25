// SPDX-License-Identifier: MPL-2.0
//! The AY-3-8914 sound chip for the debugger's sound page: channels, noise,
//! envelope, controller ports and raw registers in machine bus address order.

use top_core::intv::{
    Board, LEFT, RIGHT, VideoStandard,
    psg::{self, Level},
};
use top_host_api::{IntvPsgView, IntvSoundChannelView, IntvSoundLevel, IntvSoundView};

/// Bus base address of the console board's AY-3-8914.
const MAIN_PSG_BASE: u16 = 0x01f0;
/// NTSC master crystal on the project grid (ADR-0050 §2), in hertz.
const NTSC_CRYSTAL_HZ: u64 = 3_579_545;
/// PAL master crystal, in hertz.
const PAL_CRYSTAL_HZ: u64 = 4_000_000;

/// Tone frequency in millihertz for an AY-3-8914 tone period.
///
/// The PSG input clock is half the board crystal, and a tone toggles every
/// 8 PSG clocks (a full square-wave period is 16 PSG clocks, or 32 crystal
/// periods).
const fn pitch_millihz(crystal_hz: u64, period: u16) -> u64 {
    if period == 0 {
        return 0;
    }
    let denom = 32 * period as u64;
    (crystal_hz * 1000 + denom / 2) / denom
}

const fn map_level(raw: u8) -> IntvSoundLevel {
    match psg::level(raw) {
        Level::Fixed(level) => IntvSoundLevel::Fixed(level),
        Level::Envelope { shift } => IntvSoundLevel::Envelope { shift },
    }
}

pub(super) fn view(board: &Board) -> IntvSoundView {
    let sound = board.sound();
    let regs = sound.registers();
    let r7 = regs[7];
    let right_output = r7 & 0x40 != 0;
    let left_output = r7 & 0x80 != 0;
    let port_a = if right_output {
        regs[14]
    } else {
        board.controllers[RIGHT].port()
    };
    let port_b = if left_output {
        regs[15]
    } else {
        board.controllers[LEFT].port()
    };

    let mut bus_regs = [0u8; 16];
    for (offset, slot) in bus_regs.iter_mut().enumerate() {
        let reg = psg::REGISTER_ORDER[offset];
        *slot = match reg {
            14 => port_a,
            15 => port_b,
            _ => regs[usize::from(reg)],
        };
    }

    let (crystal_hz, clock_hz) = match board.profile().video {
        VideoStandard::Ntsc => (NTSC_CRYSTAL_HZ, 1_789_773),
        VideoStandard::Pal => (PAL_CRYSTAL_HZ, 2_000_000),
    };

    let output = sound.output();
    let outputs = output.channels();
    let tone_bits = sound.tone_bits();

    let channel = |ch: u8| {
        let idx = usize::from(ch);
        let base = idx * 2;
        let raw_period = u16::from(regs[base]) | (u16::from(regs[base + 1] & 0x0f) << 8);
        let period = sound.effective_tone_period(ch).unwrap_or(1);
        let level_register = regs[8 + idx];
        IntvSoundChannelView {
            raw_period,
            period,
            pitch_millihz: pitch_millihz(crystal_hz, period),
            tone_enabled: r7 & (1u8 << ch) == 0,
            noise_enabled: r7 & (1u8 << (ch + 3)) == 0,
            tone_high: tone_bits & (1u8 << ch) != 0,
            level_register,
            level: map_level(level_register),
            output: outputs[idx],
        }
    };

    IntvSoundView {
        main: IntvPsgView {
            base_address: MAIN_PSG_BASE,
            clock_hz,
            registers: bus_regs,
            channels: [channel(0), channel(1), channel(2)],
            noise_raw_period: regs[6] & 0x1f,
            noise_period: sound.effective_noise_period(),
            noise_lfsr: sound.lfsr(),
            envelope_period: sound.envelope_period(),
            envelope_shape: regs[13] & 0x0f,
            envelope_level: sound.env_level(),
            envelope_rising: sound.env_rising(),
            envelope_holding: sound.env_holding(),
            port_a_output: right_output,
            port_b_output: left_output,
            port_a,
            port_b,
            mix: output.mix,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_matches_ay38914_divider() {
        // NTSC: 3,579,545 / (32 * 254) = 440.39677... Hz.
        assert_eq!(pitch_millihz(NTSC_CRYSTAL_HZ, 254), 440_397);
        // Period 4096 (raw 0 on AY-3-8914): 3,579,545 / 131,072 = 27.30976... Hz.
        assert_eq!(pitch_millihz(NTSC_CRYSTAL_HZ, 4096), 27_310);
        // PAL: 4,000,000 / (32 * 250) = 500.000 Hz.
        assert_eq!(pitch_millihz(PAL_CRYSTAL_HZ, 250), 500_000);
        assert_eq!(pitch_millihz(NTSC_CRYSTAL_HZ, 0), 0);
    }

    #[test]
    fn level_decoder_covers_fixed_and_shifted_envelope_modes() {
        assert_eq!(map_level(0x00), IntvSoundLevel::Fixed(0));
        assert_eq!(map_level(0x0f), IntvSoundLevel::Fixed(15));
        assert_eq!(map_level(0x30), IntvSoundLevel::Envelope { shift: 0 });
        assert_eq!(map_level(0x20), IntvSoundLevel::Envelope { shift: 1 });
        assert_eq!(map_level(0x10), IntvSoundLevel::Envelope { shift: 2 });
    }
}
