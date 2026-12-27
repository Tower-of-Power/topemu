// SPDX-License-Identifier: MPL-2.0
//! Stand-alone MD audio and the OPN2 projection shared with Marty.

use super::DebugSession;
use top_core::{Opn2, Opn2EnvelopeStage};
use top_host_api::{
    DebugError, MdAudioDebug, MdFmChannel, MdFmDac, MdFmEnvelopeStage, MdFmOperator, MdFmPitch,
    MdFmTimer, MdOpn2Debug, MdPsgDebug, MdPsgNoise, MdPsgTone,
};

fn pitch(word: u16) -> MdFmPitch {
    MdFmPitch {
        f_number: word & 0x7ff,
        block: word.to_be_bytes()[0] >> 3,
    }
}

/// Committed chip state, independent of the board's ports and mixer.
pub(crate) fn opn2_view(opn2: &Opn2) -> MdOpn2Debug {
    let fm = opn2.state();
    let channels = core::array::from_fn(|index| {
        let channel = &fm.channels[index];
        MdFmChannel {
            pitch: pitch(channel.pitch),
            algorithm: channel.algorithm,
            feedback: channel.feedback,
            pan: [channel.pan & 1 != 0, channel.pan & 2 != 0],
            am_sensitivity: channel.ams,
            pm_sensitivity: channel.pms,
            output: channel.published,
            // Rotating storage uses the register order O1, O3, O2, O4.
            operators: [0, 2, 1, 3].map(|row| {
                let op = &fm.operators[index + 6 * row];
                MdFmOperator {
                    phase: op.phase,
                    phase_increment: op.increment,
                    output: op.result,
                    manual_key: op.manual,
                    key: op.key,
                    envelope_stage: match op.stage {
                        Opn2EnvelopeStage::Attack => MdFmEnvelopeStage::Attack,
                        Opn2EnvelopeStage::Decay => MdFmEnvelopeStage::Decay,
                        Opn2EnvelopeStage::Sustain => MdFmEnvelopeStage::Sustain,
                        Opn2EnvelopeStage::Release => MdFmEnvelopeStage::Release,
                    },
                    envelope_level: op.level,
                    effective_attenuation: op.attenuation,
                    registers: [
                        op.dt_mul, op.tl, op.ks_ar, op.am_dr, op.sr, op.sl_rr, op.ssg,
                    ],
                }
            }),
        }
    });
    let [timer_a, timer_b] = [fm.timer_a, fm.timer_b].map(|timer| MdFmTimer {
        preload: timer.preload,
        counter: timer.count,
        running: timer.running,
        overflow: timer.flag,
    });

    MdOpn2Debug {
        channels,
        ch3_split_pitches: [1, 2, 0].map(|index| pitch(fm.channels[index].special_pitch)),
        next_slot: fm.slot,
        busy: fm.host.busy,
        dac: MdFmDac {
            enabled: fm.dac_enabled,
            test_override: fm.test2c & 0x20 != 0,
            sample: i16::from_le_bytes((fm.dac << 7).to_le_bytes()) >> 7,
        },
        timer_a,
        timer_b,
        timer_control: fm.timer_control,
        csm_pulse: fm.csm_pulse,
        irq: opn2.irq(),
    }
}

pub(super) fn view(session: &DebugSession) -> Result<MdAudioDebug, DebugError> {
    session.admit_debug()?;
    if session.is_pbc() {
        return Err(DebugError::Unsupported);
    }
    let (opn2, psg) = session
        .system
        .debug_audio_chips()
        .ok_or(DebugError::Unavailable)?;
    let psg = psg.view();
    Ok(MdAudioDebug {
        cut: session.cut(),
        opn2: opn2_view(opn2),
        psg: MdPsgDebug {
            tones: core::array::from_fn(|index| MdPsgTone {
                period: psg.periods[index],
                counter: psg.counters[index + 1],
                attenuation: psg.atten[index],
                polarity: psg.polarity[index],
                gated: psg.gate & (8 >> index) != 0,
            }),
            noise: MdPsgNoise {
                control: psg.noise_ctrl,
                counter: psg.counters[0],
                attenuation: psg.atten[3],
                lfsr: psg.lfsr,
                clock: psg.noise_clock,
                output: psg.noise_output,
                gated: psg.gate & 1 != 0,
            },
            latched_register: psg.latched,
        },
    })
}
