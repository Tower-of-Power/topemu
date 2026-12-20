// SPDX-License-Identifier: MPL-2.0

use super::{Apu, CONTROLS, ENVELOPES};

/// A read-only view of the PSG latches and channel configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApuInspection {
    pub powered: bool,
    /// Step scheduled for the next accepted DIV-APU falling edge.
    pub next_step: u8,
    pub channels: [ChannelInspection; 4],
    pub sweep: SweepInspection,
    pub wave_ram: [u8; 16],
    pub wave_position: u8,
    pub wave_level: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChannelInspection {
    pub active: bool,
    pub dac_enabled: bool,
    pub digital: u8,
    pub length: u16,
    pub length_enabled: bool,
    /// Programmed tone period register (CH1–CH3) or NR43 (CH4).
    pub frequency_register: u16,
    /// Tone frequency (CH1–CH3) or LFSR clock rate (CH4), in millihertz.
    pub frequency_millihz: u32,
    pub envelope: Option<EnvelopeInspection>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EnvelopeInspection {
    pub initial_volume: u8,
    pub volume: u8,
    pub increasing: bool,
    pub pace: u8,
    pub remaining: u8,
    pub locked: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SweepInspection {
    pub enabled: bool,
    pub decreasing: bool,
    pub shift: u8,
    pub pace: u8,
    pub remaining: u8,
    pub shadow: u16,
}

impl Apu {
    /// Inspect live latches and all wave bytes without using the CPU bus.
    #[must_use]
    pub fn inspect(&self) -> ApuInspection {
        let digital = self.digital_outputs();
        let [ch1, ch2, ch4] = core::array::from_fn(|index| {
            let env = self.envelopes[index];
            let (_, register) = ENVELOPES[index];
            let reg = self.regs[register];
            EnvelopeInspection {
                initial_volume: reg >> 4,
                volume: env.volume,
                increasing: reg & 8 != 0,
                pace: reg & 7,
                remaining: env.remaining,
                locked: env.locked,
            }
        });
        let envelopes = [Some(ch1), Some(ch2), None, Some(ch4)];
        let nr43 = self.regs[18];
        let channels = core::array::from_fn(|index| {
            let (frequency_register, frequency_millihz) = if index == 3 {
                (u16::from(nr43), noise_clock_millihz(nr43))
            } else {
                let register = self.frequency(index);
                let base = if index == 2 { 65_536_000 } else { 131_072_000 };
                (register, base / (2048 - u32::from(register)))
            };
            ChannelInspection {
                active: self.voices[index].active,
                dac_enabled: self.dac(index),
                digital: digital[index],
                length: self.voices[index].length,
                length_enabled: self.regs[CONTROLS[index]] & 0x40 != 0,
                frequency_register,
                frequency_millihz,
                envelope: envelopes[index],
            }
        });
        let nr10 = self.regs[0];
        ApuInspection {
            powered: self.powered,
            next_step: self.step,
            channels,
            sweep: SweepInspection {
                enabled: self.sweep.enabled,
                decreasing: nr10 & 8 != 0,
                shift: nr10 & 7,
                pace: (nr10 >> 4) & 7,
                remaining: self.sweep.remaining,
                shadow: self.sweep.shadow,
            },
            wave_ram: self.wave_ram,
            wave_position: self.wave.position,
            wave_level: (self.regs[12] >> 5) & 3,
        }
    }
}

fn noise_clock_millihz(reg: u8) -> u32 {
    let shift = reg >> 4;
    if shift >= 14 {
        return 0;
    }
    let code = u32::from(reg & 7);
    let divisor = if code == 0 { 1 } else { 2 * code };
    524_288_000 / (divisor << shift)
}
