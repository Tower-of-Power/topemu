// SPDX-License-Identifier: MPL-2.0
//! Project-output measurement, not a claim about analogue hardware levels.
use top_core::av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span};
use top_core::{Board, Play, RunOutcome, Time};
#[allow(dead_code)]
mod support;
use support::{emit, header, machine, write};

struct Discard;
impl FrameSink for Discard {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}
}
#[derive(Default)]
struct Pcm(Vec<[i16; 2]>);
impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0.extend_from_slice(batch.frames);
    }
}

fn ym(rom: &mut Vec<u8>, bank: u32, register: u16, value: u16) {
    write(rom, 0x00a0_4000 + bank * 2, register, false);
    emit(rom, &[0x4e71; 16]);
    write(rom, 0x00a0_4001 + bank * 2, value, false);
    emit(rom, &[0x4e71; 128]);
}

#[test]
#[allow(clippy::cast_precision_loss)]
fn loud_va3_output() {
    let mut rom = header();
    write(&mut rom, 0x00a1_1100, 0x100, true);
    write(&mut rom, 0x00a1_1200, 0x100, true);
    emit(&mut rom, &[0x3039, 0x00a1, 0x1100, 0x0800, 8, 0x66f4]);
    // Six channels, four additive carriers (algorithm 7), minimum TL =
    // maximum level, fastest attack, no decay/release, both stereo outputs.
    for bank in 0..2 {
        for channel in 0..3 {
            for operator in [0, 4, 8, 12] {
                for (register, value) in [
                    (0x30, 1),
                    (0x40, 0),
                    (0x50, 31),
                    (0x60, 0),
                    (0x70, 0),
                    (0x80, 0),
                ] {
                    ym(&mut rom, bank, register + operator + channel, value);
                }
            }
            ym(&mut rom, bank, 0xb0 + channel, 7);
            ym(&mut rom, bank, 0xb4 + channel, 0xc0);
            ym(&mut rom, bank, 0xa4 + channel, 0x22);
            ym(&mut rom, bank, 0xa0 + channel, 0x69);
        }
    }
    for channel in [0, 1, 2, 4, 5, 6] {
        ym(&mut rom, 0, 0x28, 0xf0 | channel);
    }
    // All three tones and periodic noise, maximum volume, unequal periods.
    for value in [
        0x80, 0x10, 0x90, 0xa3, 0x12, 0xb0, 0xc7, 0x15, 0xd0, 0xe2, 0xf0,
    ] {
        write(&mut rom, 0x00c0_0011, value, false);
    }
    emit(&mut rom, &[0x60fe]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut pcm = Pcm::default();
    // 0.25 s setup/settling, then one second measured at the core's 48 kHz.
    for edge in [40_269_881, 201_349_406] {
        pcm.0.clear();
        let at = Time::md(edge);
        assert_eq!(
            md.run_with_sinks(&mut Play, at, &mut md.slot(), &mut Discard, &mut pcm),
            RunOutcome::Reached(at)
        );
    }
    let samples = pcm.0.iter().flatten();
    let peak = samples.clone().map(|&s| i32::from(s).abs()).max().unwrap();
    let rms = (samples.clone().map(|&s| f64::from(s).powi(2)).sum::<f64>()
        / samples.count() as f64)
        .sqrt();
    let clipped = pcm
        .0
        .iter()
        .flatten()
        .filter(|&&s| s == i16::MIN || s == i16::MAX)
        .count();
    println!(
        "VA3 loud synthetic: frames={} peak={} ({:.4} dBFS), RMS={:.4} ({:.4} dBFS), peak headroom={:.4} dB, clipped={}",
        pcm.0.len(),
        peak,
        20.0 * (f64::from(peak) / 32768.0).log10(),
        rms,
        20.0 * (rms / 32768.0).log10(),
        -20.0 * (f64::from(peak) / 32768.0).log10(),
        clipped
    );
    assert_eq!(pcm.0.len(), 48000);
    assert_eq!(
        peak, 32768,
        "VA3 core peak changed; remeasure host-stage expectations"
    );
    assert!((rms - 27582.6386).abs() < 0.001, "VA3 RMS changed: {rms}");
    // The reference contract deliberately permits final-rail clipping on this
    // six-voice-plus-PSG overload stimulus (audio-mix-profiles acceptance 4).
    assert_eq!(clipped, 33690);
}
