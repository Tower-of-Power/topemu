// SPDX-License-Identifier: MPL-2.0
//! Whole grants against the unbatched scheduler, including output order.

use alloc::{vec, vec::Vec};
use top_bus::av::{self, FrameSink};
use top_ppu::{PpuRevision, nesv_digest};

use super::{INSTANCE, Journal, boot, rom, save};
use crate::nes::{
    Nes, NesBoardTrait, NesConfig, NesConsoleProfile, NesFrameWorkspace, NesHostEvent,
    NesPortDevice, mmc3_tests, prelude::*, tests::tamper, vrc7_tests,
};
use crate::{Inspect, Play, Rewind, RunOutcome, System, TableKind, Time};

struct Capture<'a> {
    video: av::FieldWriter<'a>,
    pcm: Vec<[i16; 2]>,
    dots_before_pcm: Vec<usize>,
    calls: usize,
}

impl FrameSink for Capture<'_> {
    fn span(&mut self, span: av::Span, codes: &[av::PixelCode]) {
        self.calls += 1;
        self.video.span(span, codes);
    }

    fn pcm(&mut self, batch: av::PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.first, u64::try_from(self.pcm.len()).unwrap());
        self.dots_before_pcm.push(self.video.prefix().codes());
        self.pcm.extend_from_slice(batch.frames);
    }
}

impl Rewind for Capture<'_> {
    type Mark = (av::FieldPrefix, usize, usize, usize);

    fn mark(&mut self) -> Self::Mark {
        (
            self.video.prefix(),
            self.pcm.len(),
            self.dots_before_pcm.len(),
            self.calls,
        )
    }

    fn rewind(&mut self, &(video, pcm, order, calls): &Self::Mark) {
        self.video.resume(video);
        self.pcm.truncate(pcm);
        self.dots_before_pcm.truncate(order);
        self.calls = calls;
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Evidence {
    cut: Time,
    state: top_state::StateHash,
    nesv: u64,
    aud1: u64,
    origins: Vec<u64>,
}

#[derive(Clone, Copy)]
enum Path {
    Exact,
    Play,
    Restored,
}

fn capture(sys: &mut System<Nes>, path: Path) -> (Evidence, Vec<usize>) {
    let tb = sys.nes_config().profile.timebase();
    let mut lines = vec![av::SourceLine::default(); 320];
    let mut spans = vec![av::SourceSpan::default(); 640];
    let mut codes = vec![av::PixelCode(0); 341 * 320];
    let mut sink = Capture {
        video: av::FieldWriter::new(&mut lines, &mut spans, &mut codes),
        pcm: Vec::new(),
        dots_before_pcm: Vec::new(),
        calls: 0,
    };
    if matches!(path, Path::Restored) {
        let (num, den) = tb.audio_48k_period();
        let cycle = tb.cpu_ticks();
        // After sample, before effect, before completion, on a PCM deadline,
        // during DMA and partway through a rendered line.
        for edge in [
            12 * cycle + tb.phi2_edge() + 1,
            17 * cycle - 1,
            20 * cycle,
            num / den,
            137 * cycle + 1,
            12_345,
        ] {
            let cut = Time::nes(edge);
            assert_eq!(
                sys.nes_run_until_video(&mut Play, cut, &mut sink),
                RunOutcome::Reached(cut)
            );
            let file = save(sys);
            let mut tools = sys.nes_file_tools().unwrap();
            sys.nes_load_file(&file, &mut tools).unwrap();
        }
    }
    let mut ws = NesFrameWorkspace {
        recovery: &mut sys.slot(),
        equality: &mut sys.slot(),
    };
    let horizon = Time::nes(tb.full_frame_ticks());
    if matches!(path, Path::Exact) {
        let mut exec = Inspect::trace(Journal::default(), TableKind::Exact);
        exec.stopping = true;
        let run =
            sys.nes_run_frame_stoppable_av(&mut exec, horizon, &mut ws, (None, None), &mut sink);
        assert!(run.frame_cut, "Exact frame run failed: {run:?}");
        assert_eq!(sink.calls, sink.video.prefix().codes());
    } else {
        let run = sys.nes_run_frame_video(&mut Play, horizon, &mut ws, &mut sink);
        assert!(run.frame_cut, "Play frame run failed: {run:?}");
        assert!(
            sink.calls < sink.video.prefix().codes(),
            "no grants batched"
        );
    }
    let cut = sys.cut();
    let meta = sys.nes_video_metadata();
    let info = av::FieldInfo {
        index: 0,
        complete: true,
        aperture: av::Aperture::FullRaster,
        standard: PpuRevision::from_timing(meta.timing).video_standard(),
        start: 0,
        end: cut.edge,
        parity: av::Parity::Even,
        aligned: true,
        start_cut: None,
    };
    let field = sink.video.finish_source(info, av::SourceId::NesPpu, 0);
    let (mut scratch, mut cache) = sys.hash_tools();
    let evidence = Evidence {
        cut,
        state: sys.state_hash(&mut scratch, &mut cache).unwrap(),
        nesv: nesv_digest(&field, meta).unwrap(),
        aud1: av::audio_digest(0, &sink.pcm).unwrap(),
        origins: field.lines.iter().map(|line| line.origin).collect(),
    };
    (evidence, sink.dots_before_pcm)
}

fn compare(mut sys: System<Nes>) {
    let mut start = sys.slot();
    sys.save(&mut start).unwrap();
    let (model, order) = capture(&mut sys, Path::Exact);
    let file = save(&sys);
    sys.load(&mut start).unwrap();
    let (play, play_order) = capture(&mut sys, Path::Play);
    assert_eq!(play, model);
    assert_eq!(play_order, order);
    assert_eq!(save(&sys), file);
    sys.load(&mut start).unwrap();
    // Explicit cuts can flush a PCM sample earlier relative to video.
    assert_eq!(capture(&mut sys, Path::Restored).0, model);
    assert_eq!(save(&sys), file);
}

#[test]
fn grants_match_exact_at_phi2_effect_and_pcm_cuts_on_all_grids() {
    let program = rom(&[
        0xe8, 0x8a, // INX, TXA
        0x8d, 0x11, 0x40, // STA $4011
        0x8d, 0x05, 0x20, // STA $2005
        0x4c, 0x00, 0xc0, // JMP $C000
    ]);
    for (mut config, alignment) in [
        (NesConfig::ntsc(), 4),
        (NesConfig::pal(), 9),
        (NesConfig::dendy(), 0),
    ] {
        config.initial_ppu_alignment = alignment;
        let mut sys = System::nes_power_on(config, &program, INSTANCE).unwrap();
        tamper(&mut sys, |m| {
            m.ppu.state.flags = 0;
            m.ppu.state.mask = 0x1e;
        });
        compare(sys);
    }
}

#[test]
fn grants_match_exact_across_dma_reset_and_hot_plug() {
    let mut sys = boot(NesConfig::ntsc());
    for (edge, device) in [
        (240, NesPortDevice::Zapper),
        (719, NesPortDevice::StandardPad),
    ] {
        sys.nes_push_event(
            Time::nes(edge),
            NesHostEvent::AttachPort { port: 1, device },
        )
        .unwrap();
    }
    sys.nes_push_event(Time::nes(4_800), NesHostEvent::Reset)
        .unwrap();
    compare(sys);
}

#[test]
fn grants_match_exact_with_mmc3_a12_and_vrc7_audio() {
    let mut mmc3 = mmc3_tests::boot();
    tamper(&mut mmc3, |m| {
        m.ppu.state.flags = 0;
        m.ppu.state.ctrl = 0x08;
        m.ppu.state.mask = 0x1e;
        m.cart.write_cpu(0xc000, 2, 0);
        m.cart.write_cpu(0xc001, 0, 0);
        m.cart.write_cpu(0xe001, 0, 0);
    });
    compare(mmc3);
    let image = vrc7_tests::audio_irq_rom(2);
    for config in [
        NesConfig::new(NesConsoleProfile::FamicomRf),
        NesConfig::pal(),
    ] {
        compare(System::nes_power_on_ines(config, &image, INSTANCE).unwrap());
    }
}
