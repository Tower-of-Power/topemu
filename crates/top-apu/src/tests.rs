// SPDX-License-Identifier: MPL-2.0

extern crate std;

use std::vec::Vec;
use top_bus::av::{AudioSink, PcmBatch};
use top_time::{NesTimebase, NesTimingProfile};

use crate::{
    ApuStems, DmcDmaAction, DmcDmaKind, ExpansionAudioRouting, NesApu, NesApuRevision,
    NesMixerRevision, NesOutputFilter, PULSE_LUT, Resampler, mix, mix_versioned, mixer::tnd,
    noise::period, pulse::Pulse,
};

#[test]
fn pulse_sweep_negation_envelope_and_target_mute() {
    let mut pulse = Pulse::cold();
    pulse.write(0, 0xd7);
    pulse.write(2, 0x40);
    pulse.write(1, 0x89);
    assert_eq!((pulse.target(true), pulse.target(false)), (31, 32));
    pulse.half(true);
    pulse.half(true);
    assert_eq!(pulse.period, 31);
    assert_eq!(pulse.output(1, true, false), 7);
    pulse.write(0, 0xc0);
    pulse.write(3, 0);
    pulse.envelope.quarter();
    assert_eq!(pulse.output(1, true, false), 15);
    pulse.envelope.quarter();
    assert_eq!(pulse.output(1, true, false), 14);
    pulse.write(3, 4);
    pulse.write(1, 0);
    assert_eq!(pulse.output(1, true, false), 0);
}

#[test]
fn triangle_steps_at_period_zero_and_holds_its_dac() {
    let mut apu = NesApu::cold();
    apu.write_reg(0x4015, 4, false);
    apu.write_reg(0x4008, 0x81, false);
    apu.write_reg(0x400b, 0, false);
    apu.write_reg(0x4017, 0x80, false);
    assert_eq!(apu.clock(false), None);
    assert_eq!(apu.clock(true), None);
    assert_eq!(apu.stems().triangle, 0);
    assert_eq!(apu.clock(false), None);
    assert_eq!(apu.stems().triangle, 14);
    assert_eq!(apu.clock(true), None);
    assert_eq!(apu.stems().triangle, 13);
    apu.write_reg(0x4015, 0, false);
    assert_eq!(apu.clock(false), None);
    assert_eq!(apu.stems().triangle, 13);
}

#[test]
fn noise_seed_mode_feedback_and_region_periods() {
    assert_eq!(period(NesApuRevision::Rp2a03G, 15), 2034);
    assert_eq!(period(NesApuRevision::Rp2a07, 15), 1889);
    assert_eq!(period(NesApuRevision::Ua6527p, 2), 8);
    assert_eq!(period(NesApuRevision::Rp2a03Rev0, 15), 1023);
    for mode in [0, 0x80] {
        let mut apu = NesApu::cold();
        apu.write_reg(0x4015, 8, false);
        apu.write_reg(0x400c, 0x3f, false);
        apu.write_reg(0x400e, mode, false);
        apu.write_reg(0x400f, 0, false);
        assert_eq!(apu.clock(false), None);
        assert_eq!(apu.stems().noise, 0);
        assert_eq!(apu.clock(false), None);
        assert_eq!(apu.stems().noise, 15);
        for expiry in 2..=15 {
            assert_eq!(apu.clock(false), None);
            assert_eq!(apu.clock(false), None);
            assert_eq!(apu.stems().noise, if expiry == 15 { 0 } else { 15 });
        }
        // The extra feedback through bit 6 reaches the output at expiry 24.
        for _ in 16..=24 {
            assert_eq!(apu.clock(false), None);
            assert_eq!(apu.clock(false), None);
        }
        assert_eq!(apu.stems().noise, if mode == 0 { 15 } else { 0 });
    }
}

#[test]
fn dmc_load_phase_reload_abort_and_buffer_retention() {
    for (write_put, delay) in [(false, 4), (true, 3)] {
        let mut apu = NesApu::cold();
        apu.write_reg(0x4010, 0x8f, write_put);
        apu.write_reg(0x4012, 2, write_put);
        apu.write_reg(0x4013, 1, write_put);
        apu.write_reg(0x4015, 0x10, write_put);
        for offset in 0..delay {
            let action = apu.clock(write_put ^ (offset & 1 != 0));
            assert_eq!(
                action,
                (offset + 1 == delay).then_some(DmcDmaAction::Start(DmcDmaKind::Load))
            );
        }
        assert_eq!(apu.read_address(), 0xc080);
        apu.deliver_dma_byte(0xff);
        assert_eq!(apu.read_address(), 0xc081);

        let mut is_put = false;
        let mut reload = None;
        for _ in 0..1000 {
            reload = apu.clock(is_put);
            if reload.is_some() {
                assert!(!is_put);
                break;
            }
            is_put = !is_put;
        }
        assert_eq!(reload, Some(DmcDmaAction::Start(DmcDmaKind::Reload)));
        apu.write_reg(0x4015, 0, true);
        assert_eq!(apu.clock(true), None);
        assert_eq!(apu.clock(false), None);
        assert_eq!(apu.clock(true), Some(DmcDmaAction::Abort));
        assert_eq!(apu.peek_status(0) & 0x90, 0);
        apu.deliver_dma_byte(0);
        for cycle in 0..54 {
            assert_eq!(apu.clock(cycle & 1 != 0), None);
        }
        assert_eq!(apu.stems().dmc, 2);
    }
}

#[test]
fn frame_regions_modes_reset_delay_and_irq_race() {
    for (revision, irq_step) in [
        (NesApuRevision::Rp2a03G, 29_828),
        (NesApuRevision::Rp2a07, 33_252),
    ] {
        for (is_put, delay) in [(false, 3), (true, 4)] {
            let mut apu = NesApu::new(revision);
            apu.write_reg(0x4015, 1, is_put);
            apu.write_reg(0x4003, 0x18, is_put);
            apu.write_reg(0x4017, 0x80, is_put);
            for cycle in 0..delay - 1 {
                assert_eq!(apu.clock(is_put ^ (cycle & 1 != 0)), None);
            }
            assert_eq!(apu.length_counter[0], 2);
            assert_eq!(apu.clock(false), None);
            assert!(apu.mode_5step());
            assert_eq!(apu.length_counter[0], 1);
            for cycle in 0..42_000 {
                assert_eq!(apu.clock(cycle & 1 != 0), None);
                assert!(!apu.irq_asserted());
            }
        }
        let mut apu = NesApu::new(revision);
        for cycle in 0..irq_step + 3 {
            assert_eq!(apu.clock(cycle & 1 != 0), None);
        }
        for is_put in [false, true, false] {
            assert!(apu.irq_asserted());
            assert_eq!(apu.read_status(0x20, is_put) & 0x60, 0x60);
            assert!(!apu.irq_asserted());
            assert_eq!(apu.clock(is_put), None);
        }
        assert!(!apu.frame_irq_flag());
    }
}

#[test]
fn integer_dacs_are_monotonic_and_within_half_lsb_per_pin() {
    for (pulse, &value) in PULSE_LUT.iter().enumerate() {
        let pulse = u64::try_from(pulse).unwrap();
        let denominator = 203_200 + 2500 * pulse;
        let numerator = 32_767 * 2397 * pulse;
        assert!(2 * (u64::from(value) * denominator).abs_diff(numerator) <= denominator);
    }
    assert!(PULSE_LUT.windows(2).all(|pair| pair[0] < pair[1]));

    for triangle in 0..=15 {
        for noise in 0..=15 {
            for dmc in 0..=127 {
                let mut stems = ApuStems {
                    pulse1: 0,
                    pulse2: 0,
                    triangle,
                    noise,
                    dmc,
                };
                let value = u128::from(tnd(stems));
                let weighted = u128::from(triangle) * 12_241 * 22_638
                    + u128::from(noise) * 8227 * 22_638
                    + u128::from(dmc) * 8227 * 12_241;
                let denominator = 100 * (8227 * 12_241 * 22_638 + 100 * weighted);
                let numerator = 32_767 * 15_979 * weighted;
                assert!(2 * (value * denominator).abs_diff(numerator) <= denominator);
                for (next_t, next_n, next_d) in [
                    (triangle.saturating_add(1), noise, dmc),
                    (triangle, noise.saturating_add(1), dmc),
                    (triangle, noise, dmc.saturating_add(1)),
                ] {
                    stems.triangle = next_t;
                    stems.noise = next_n;
                    stems.dmc = next_d;
                    assert!(u128::from(tnd(stems)) >= value);
                }
            }
        }
    }
    let peak = ApuStems {
        pulse1: 15,
        pulse2: 15,
        triangle: 15,
        noise: 15,
        dmc: 127,
    };
    assert_eq!(mix(peak, 0), 32_767);
    assert_eq!(mix(peak, -2), 32_765);
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Pcm(Vec<(u64, [i16; 2])>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        for (offset, &sample) in batch.frames.iter().enumerate() {
            self.0
                .push((batch.first + u64::try_from(offset).unwrap(), sample));
        }
    }
}

#[test]
fn fractional_grid_box_area_and_filter_restore() {
    for timing in [
        NesTimingProfile::Ntsc,
        NesTimingProfile::Pal,
        NesTimingProfile::Dendy,
    ] {
        let (num, den) = NesTimebase::new(timing).audio_48k_period();
        let first = num / den;
        let mut mixer = Resampler::cold();
        let mut initial = Pcm::default();
        mixer.hold(2000);
        mixer.advance(first / 2, timing, &mut initial);
        assert!(initial.0.is_empty());
        mixer.hold(4000);
        mixer.advance(first, timing, &mut initial);
        let mean =
            i64::try_from((2000 * (first / 2) + 4000 * (first - first / 2)) / first).unwrap();
        let y = i16::try_from((64_768 * mean) >> 16).unwrap();
        assert_eq!(initial.0, [(0, [y; 2])]);

        mixer.advance(first + 23, timing, &mut initial);
        mixer.validate(timing).unwrap();
        let mut restored = mixer;
        let mut whole = Pcm::default();
        let mut split = Pcm::default();
        let end = 101 * num / den;
        mixer.advance(end, timing, &mut whole);
        restored.advance(50 * num / den, timing, &mut split);
        restored.advance(end, timing, &mut split);
        assert_eq!(whole, split);
        assert_eq!(mixer, restored);
        assert_eq!(whole.0.len(), 100);
    }

    let mut analogue = NesOutputFilter::cold();
    assert_ne!(analogue.filter(16_384), 16_384);
    let mut restored = analogue;
    for input in [-32_768, 73, 128, 0] {
        assert_eq!(analogue.filter(input), restored.filter(input));
    }
}

#[test]
fn digital_restore_resumes_channel_phase_and_pending_dma() {
    let mut apu = NesApu::new(NesApuRevision::Ua6527p);
    apu.write_reg(0x4015, 0x1f, false);
    apu.write_reg(0x4000, 0x9f, false);
    apu.write_reg(0x4002, 8, false);
    apu.write_reg(0x4003, 0, false);
    apu.write_reg(0x4004, 0xd4, false);
    apu.write_reg(0x4006, 9, false);
    apu.write_reg(0x4007, 0, false);
    assert_eq!(apu.clock(false), None);
    let state = apu.snapshot();
    let mut restored = NesApu::new(NesApuRevision::Ua6527p);
    restored.restore(&state).unwrap();
    assert!(NesApu::cold().restore(&state).is_err());
    for cycle in 1..900 {
        let is_put = cycle & 1 != 0;
        assert_eq!(apu.clock(is_put), restored.clock(is_put));
        assert_eq!(apu.stems(), restored.stems());
    }
    assert_eq!(apu.snapshot().digest(), restored.snapshot().digest());
}

#[test]
fn mixer_revision_and_expansion_routing_wire_round_trip() {
    assert_eq!(NesMixerRevision::CURRENT, NesMixerRevision::V1);
    assert_eq!(NesMixerRevision::V1.wire_id(), 1);
    assert_eq!(NesMixerRevision::from_u8(1), Some(NesMixerRevision::V1));
    assert_eq!(NesMixerRevision::from_u8(0), None);
    for raw in 2..=u8::MAX {
        assert_eq!(NesMixerRevision::from_u8(raw), None);
    }

    let routings = [
        (0u8, ExpansionAudioRouting::StockNesNone, false),
        (1u8, ExpansionAudioRouting::StockFamicomLoop, true),
        (2u8, ExpansionAudioRouting::Nes001ExpAudioMod, true),
        (3u8, ExpansionAudioRouting::AdapterPassthrough, true),
    ];
    for (wire, routing, allowed) in routings {
        assert_eq!(routing.wire_id(), wire);
        assert_eq!(ExpansionAudioRouting::from_u8(wire), Some(routing));
        assert_eq!(routing.allows_expansion_audio(), allowed);
    }
    for raw in 4..=u8::MAX {
        assert_eq!(ExpansionAudioRouting::from_u8(raw), None);
    }
}

#[test]
fn expansion_routing_gates_samples_and_mix_versioned_preserves_bounds() {
    let silent = ApuStems {
        pulse1: 0,
        pulse2: 0,
        triangle: 0,
        noise: 0,
        dmc: 0,
    };
    let mid = ApuStems {
        pulse1: 12,
        pulse2: 7,
        triangle: 9,
        noise: 4,
        dmc: 64,
    };
    let peak = ApuStems {
        pulse1: 15,
        pulse2: 15,
        triangle: 15,
        noise: 15,
        dmc: 127,
    };
    let active_routings = [
        ExpansionAudioRouting::StockFamicomLoop,
        ExpansionAudioRouting::Nes001ExpAudioMod,
        ExpansionAudioRouting::AdapterPassthrough,
    ];

    for sample in [i16::MIN, -4096, -1, 0, 1, 4096, i16::MAX] {
        assert_eq!(
            ExpansionAudioRouting::StockNesNone.route_expansion(sample),
            0
        );
        for stems in [silent, mid, peak] {
            assert_eq!(
                mix_versioned(
                    NesMixerRevision::V1,
                    ExpansionAudioRouting::StockNesNone,
                    stems,
                    sample,
                ),
                mix(stems, 0),
            );
        }
        for routing in active_routings {
            assert_eq!(routing.route_expansion(sample), sample);
            for stems in [silent, mid, peak] {
                assert_eq!(
                    mix_versioned(NesMixerRevision::V1, routing, stems, sample),
                    mix(stems, sample),
                );
            }
        }
    }

    let min_level = mix_versioned(
        NesMixerRevision::V1,
        ExpansionAudioRouting::StockFamicomLoop,
        silent,
        i16::MIN,
    );
    let max_level = mix_versioned(
        NesMixerRevision::V1,
        ExpansionAudioRouting::StockFamicomLoop,
        peak,
        i16::MAX,
    );
    assert_eq!(min_level, -32_768);
    assert_eq!(max_level, 65_534);

    for timing in [
        NesTimingProfile::Ntsc,
        NesTimingProfile::Pal,
        NesTimingProfile::Dendy,
    ] {
        let mut resampler = Resampler::cold();
        let mut pcm = Pcm::default();
        resampler.hold(min_level);
        resampler.advance(1_500, timing, &mut pcm);
        resampler.hold(max_level);
        resampler.advance(3_000, timing, &mut pcm);
        resampler.validate(timing).unwrap();
        assert!(!pcm.0.is_empty());
    }
}
