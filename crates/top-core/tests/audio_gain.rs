// SPDX-License-Identifier: MPL-2.0
//! Adopted digital reference levels (single-source `BlastEm` slope, YM C9
//! transfer). These are canonical PCM tests, not calibrated jack voltages.
use top_audio::{MdAudioMix, MdMixer, MdProjection};
use top_core::av::{AudioSink, PcmBatch};
use top_core::{Board, Inspect, Play, RunOutcome, Silent, TableKind, Time};
use top_state::Stateful;
#[allow(dead_code)]
mod support;
use support::{emit, header, machine, write};

#[derive(Default)]
struct Pcm(Vec<[i16; 2]>);
impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0.extend_from_slice(batch.frames);
    }
}

fn ym(rom: &mut Vec<u8>, port: u32, reg: u16, data: u16) {
    write(rom, 0x00a0_4000 + port, reg, false);
    emit(rom, &[0x4e71; 40]);
    write(rom, 0x00a0_4001 + port, data, false);
    emit(rom, &[0x4e71; 140]);
}
fn begin() -> Vec<u8> {
    let mut rom = header();
    write(&mut rom, 0x00a1_1100, 0x100, true);
    write(&mut rom, 0x00a1_1200, 0x100, true);
    emit(&mut rom, &[0x0839, 0, 0x00a1, 0x1100, 0x66f6]);
    rom
}

#[test]
fn cold_register_dac_plateaus_and_enable_orders_are_exact() {
    for (byte, level) in [
        (0, -5034),
        (0x7f, 316),
        (0x80, 505),
        (0x81, 547),
        (0xff, 5856),
    ] {
        for write_first in [false, true] {
            let mut rom = begin();
            ym(&mut rom, 2, 0xb6, 0xc0);
            let data = (0x2a, byte);
            let enable = (0x2b, 0x80);
            for (reg, data) in if write_first {
                [data, enable]
            } else {
                [enable, data]
            } {
                ym(&mut rom, 0, reg, data);
            }
            emit(&mut rom, &[0x60fe]);
            for pal in [false, true] {
                let board = Board {
                    pal,
                    ..Board::EARLY_NTSC
                };
                let mut play = machine(board, &rom, 1);
                let mut exact = machine(board, &rom, 2);
                let end = Time::md(400_003);
                let mut a = Pcm::default();
                let mut b = Pcm::default();
                assert_eq!(
                    play.run_with_sinks(&mut Play, end, &mut play.slot(), &mut (), &mut a),
                    RunOutcome::Reached(end)
                );
                let mut inspect = Inspect::trace(Silent, TableKind::Exact);
                for cut in [101, 9001, 111_113, 200_001, end.edge] {
                    let at = Time::md(cut);
                    assert_eq!(
                        exact.run_with_sinks(&mut inspect, at, &mut exact.slot(), &mut (), &mut b),
                        RunOutcome::Reached(at)
                    );
                }
                assert_eq!(a.0, b.0);
                assert!(!a.0[60..].is_empty());
                assert!(
                    a.0[60..].iter().all(|&sample| sample == [level; 2]),
                    "DAC {byte:02x}, write_first={write_first}, PAL={pal}: {:?}",
                    &a.0[60..]
                );
            }
        }
    }
}

// Exercise the real pin mux at a cell boundary with published FM codes,
// then the mixer boundary. Avoid synthesizer phase/envelope quantization
// when comparing FM and DAC at exactly equal signed codes.
fn pin_frame(code: i16, dac: bool, pan: u8, all: bool) -> [i32; 2] {
    let mut pins = [0; 2];
    for (cell, channel) in [1, 5, 3, 0, 4, 2].into_iter().enumerate() {
        let mut fm = top_opn2::Opn2::new(top_opn2::Config::YM2612);
        let mut state = *fm.state();
        state.slot = u8::try_from(cell * 4).unwrap();
        state.channels[channel].published = if all || channel == 5 { code } else { 0 };
        state.channels[channel].pan = if all || channel == 5 { pan } else { 3 };
        state.dac_enabled = dac;
        state.dac = u16::from_le_bytes(code.to_le_bytes()) & 0x1ff;
        state.test2c = u8::from(code & 1 != 0) << 3;
        fm.load_scalars(&state);
        fm.advance(4 * u64::from(top_opn2::SLOT_TICKS), |sample| {
            for (sum, pin) in pins.iter_mut().zip(sample) {
                *sum += i32::from(pin);
            }
        });
    }
    pins
}
fn project(pins: [i32; 2], psg: i32, mix: MdAudioMix, expansion: [i32; 2]) -> [i16; 2] {
    let mut mixer = MdMixer::power_on();
    // One output interval holding this complete pin frame. Keep slot count
    // independent of source mutes (one slot is sufficient for a DC fixture).
    mixer.fm_slot([0; 2]);
    mixer
        .sample_projected_mix(psg, expansion, mix, pins, MdProjection::Reference)
        .1
}

#[test]
fn equal_fm_and_dac_codes_share_pan_crossover_and_reference_level() {
    for code in -256..=255 {
        for pan in [0, 1, 2, 3] {
            let fm = pin_frame(code, false, pan, false);
            let dac = pin_frame(code, true, pan, false);
            assert_eq!(fm, dac, "code={code}, pan={pan}");
            assert_eq!(
                project(fm, 0, MdAudioMix::VA3, [0; 2]),
                project(dac, 0, MdAudioMix::VA3, [0; 2])
            );
        }
    }
    for (code, expected) in [(255, 5877), (-256, -5034)] {
        assert_eq!(
            project(pin_frame(code, false, 3, false), 0, MdAudioMix::VA3, [0; 2]),
            [expected; 2]
        );
    }
    for (code, expected) in [(255, 32737), (-256, -32737)] {
        assert_eq!(
            project(pin_frame(code, false, 3, true), 0, MdAudioMix::VA3, [0; 2]),
            [expected; 2]
        );
    }
}

#[test]
fn four_additive_carriers_reach_both_channel_clamps_via_registers() {
    let mut rom = begin();
    for operator in [0, 4, 8, 12] {
        for (reg, data) in [
            (0x30, 1),
            (0x40, 0),
            (0x50, 31),
            (0x60, 0),
            (0x70, 0),
            (0x80, 0),
        ] {
            ym(&mut rom, 0, reg + operator, data);
        }
    }
    for (reg, data) in [
        (0xb0, 7),
        (0xb4, 0xc0),
        (0xa4, 0x22),
        (0xa0, 0x69),
        (0x28, 0xf0),
    ] {
        ym(&mut rom, 0, reg, data);
    }
    emit(&mut rom, &[0x60fe]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut pcm = Pcm::default();
    let at = Time::md(5_000_003);
    assert_eq!(
        md.run_with_sinks(&mut Play, at, &mut md.slot(), &mut (), &mut pcm),
        RunOutcome::Reached(at)
    );
    let settled = &pcm.0[200..];
    assert_eq!(settled.iter().flatten().min(), Some(&-5034));
    assert_eq!(settled.iter().flatten().max(), Some(&5877));
}

#[test]
fn psg_base_conversion_precedes_preset_or_custom_percentage() {
    for (percent, expected) in [(100, 3595), (50, 1797), (79, 2840), (123, 4421)] {
        let mix = MdAudioMix {
            fm_enabled: 0,
            fm_percent: 0,
            psg_percent: percent,
            ..MdAudioMix::VA3
        };
        assert_eq!(project([0; 2], 1000, mix, [0; 2]), [expected; 2]);
    }
}

#[test]
fn expansion_headroom_and_opposite_polarity_cancellation_precede_saturation() {
    // Existing units: signed16 CD-DA/MSU, PCM chip clamp, reconstructed PWM
    // unity normalized ±32768, MegaSD's explicit 80% input. No expansion is rescaled.
    let sources = [
        ("CD-DA", [32767, -32768]),
        ("PCM (8 voices, chip clamp)", [32767, -32768]),
        ("32X PWM", [32768, -32768]),
        ("MegaSD/MD+", top_audio::megasd_expansion([32767, -32768])),
        ("MSU", [32767, -32768]),
        ("CD-DA + PCM", [65534, -65536]),
    ];
    let pins = [
        pin_frame(255, false, 3, true)[0],
        pin_frame(-256, false, 3, true)[1],
    ];
    for (name, expansion) in sources {
        assert_eq!(
            project(pins, 0, MdAudioMix::VA3, expansion),
            [i16::MAX, i16::MIN],
            "{name}"
        );
        let expected = [
            i64::from(32737) - i64::from(expansion[0]),
            -32737 - i64::from(expansion[1]),
        ]
        .map(|v| i16::try_from(v.clamp(-32768, 32767)).unwrap());
        assert_eq!(
            project(pins, 0, MdAudioMix::VA3, expansion.map(|v| -v)),
            expected,
            "{name} cancellation"
        );
    }
    // Deliberately overload the MD contribution, then cancel using expansion.
    // A source-local clamp would lose this signal before cancellation.
    let mix = MdAudioMix {
        fm_percent: 200,
        ..MdAudioMix::VA3
    };
    assert_eq!(project(pins, 0, mix, [-32737, 32737]), [32737, -32737]);
    assert_eq!(
        project(pins, 0, mix, [i32::MAX, i32::MIN]),
        [i16::MAX, i16::MIN]
    );
}
