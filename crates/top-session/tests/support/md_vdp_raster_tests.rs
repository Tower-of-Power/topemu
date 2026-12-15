// SPDX-License-Identifier: MPL-2.0
use super::{fixture, *};
use crate::{DebugSession, M68K};
use top_host_api::{DebugError, MdRasterEventKind, Rule, RuleSelector, SpriteScanDecision};

const CONTROL: u32 = 0xc0_0004;
const DATA: u32 = 0xc0_0000;

fn raster_rom() -> (Vec<u8>, u32) {
    let mut rom = fixture::header();
    for word in [0x8104, 0x8540, 0x8f02, 0x4000, 0x0002] {
        fixture::write(&mut rom, CONTROL, word, true);
    }
    // SAT at $8000. Two sprites overlap vertically, one visible at X=0.
    for word in [128, 0x0301, 0, 128, 130, 0, 0, 144] {
        fixture::write(&mut rom, DATA, word, true);
    }
    fixture::write(&mut rom, CONTROL, 0x8144, true);
    // Delay across several scanlines, then bracket the breakpoint with
    // register writes. MOVE.W #$100,D0 / SUBQ.W #1,D0 / BNE.S loop.
    fixture::emit(&mut rom, &[0x303c, 0x0100, 0x5340, 0x66fc]);
    fixture::write(&mut rom, CONTROL, 0x9182, true);
    let pc = u32::try_from(rom.len()).unwrap();
    fixture::write(&mut rom, CONTROL, 0x9184, true);
    fixture::emit(&mut rom, &[0x60fe]);
    (rom, pc)
}

fn session(rom: &[u8]) -> DebugSession {
    DebugSession::new(fixture::machine(Board::EARLY_NTSC, rom, 1))
}

fn sink() -> Sink {
    Sink {
        first: 0,
        frames: Vec::new(),
    }
}

fn frame(session: &mut DebugSession, audio: &mut Sink, phase: ExecutionPhase) -> RunOutcome {
    session.run_frame(
        RunControl { phase, ..RUN },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio,
            effects: &mut Effects,
        },
    )
}

fn state_hash(session: &mut DebugSession) -> top_core::StateHash {
    let (mut scratch, mut cache) = session.system.hash_tools();
    session.system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn state_bytes(session: &mut DebugSession) -> Vec<u8> {
    struct Bytes(Vec<u8>);
    impl StateSink for Bytes {
        fn write(&mut self, data: &[u8]) -> Result<(), StateError> {
            self.0.extend_from_slice(data);
            Ok(())
        }
    }
    let mut bytes = Bytes(Vec::new());
    session
        .save_state(StateContext::SameBinary, &mut bytes)
        .unwrap();
    bytes.0
}

fn window_changes(field: &top_host_api::VdpRasterField) -> Vec<u8> {
    field
        .records
        .iter()
        .filter_map(|event| {
            if let MdRasterEventKind::RegisterChange {
                master: 0,
                register: 17,
                after,
                ..
            } = event.kind
            {
                Some(after)
            } else {
                None
            }
        })
        .collect::<Vec<_>>()
}

#[test]
fn raster_capture_survives_armed_replay_and_composes_with_c1_and_c2() {
    let (rom, pc) = raster_rom();
    let mut tracked = session(&rom);
    let mut direct = session(&rom);
    let mut play = session(&rom);
    let (mut pcm, mut direct_pcm, mut play_pcm) = (sink(), sink(), sink());

    assert_eq!(tracked.vdp_raster_tracking(), Some(false));
    assert_eq!(tracked.vdp_raster_view(), Err(DebugError::Unavailable));
    tracked.set_vdp_raster_tracking(true).unwrap();
    tracked.set_dma_fifo_tracking(true).unwrap();
    tracked.set_bus_irq_telemetry(true).unwrap();
    direct.set_vdp_raster_tracking(true).unwrap();

    let id = tracked
        .set_rule(Rule {
            source: M68K,
            selector: RuleSelector::Instruction { pc },
        })
        .unwrap();
    let RunOutcome::Stopped(stop) = frame(&mut tracked, &mut pcm, ExecutionPhase::Retained) else {
        panic!("expected instruction cut");
    };
    assert!(!stop.field_finalized);
    assert_eq!(stop.stops[0].rule_id, id);
    let cut = stop.cut;
    let handle = direct.pause_handle().unwrap();
    let result = direct.run_frame_parts(
        RUN,
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut direct_pcm,
            effects: &mut Effects,
        },
        |_, _| {
            handle.request();
            cut
        },
    );
    assert!(matches!(result, RunOutcome::Stopped(s) if s.cut == cut && s.stops.is_empty()));
    assert_eq!(state_hash(&mut direct), state_hash(&mut tracked));

    let view = tracked.vdp_raster_view().unwrap();
    assert_eq!(view, direct.vdp_raster_view().unwrap());
    assert_eq!(view.observed_until, Some(cut));
    let [partial] = view.fields.as_slice() else {
        panic!("expected one partial field")
    };
    assert_eq!(partial.field_index, None);
    assert!(!partial.complete);
    assert_eq!(partial.end, cut);
    assert!(partial.records.iter().all(|e| e.tick < cut.edge));
    assert_eq!(window_changes(partial), [0x82]);
    assert!(partial.records.iter().any(|e| matches!(
        e.kind,
        MdRasterEventKind::SpriteScan {
            index: 0,
            decision: SpriteScanDecision::Selected { order: 0 },
            ..
        }
    )));
    assert!(partial.records.iter().any(|e| matches!(
        e.kind,
        MdRasterEventKind::SpriteAttribute {
            index: 0,
            x: 128,
            ..
        }
    )));

    tracked.clear_rule(id).unwrap();
    for (md, pcm) in [
        (&mut tracked, &mut pcm),
        (&mut direct, &mut direct_pcm),
        (&mut play, &mut play_pcm),
    ] {
        assert_eq!(
            frame(md, pcm, ExecutionPhase::Retained),
            RunOutcome::FrameDone
        );
    }
    let finalized = tracked.vdp_raster_view().unwrap();
    assert_eq!(finalized, direct.vdp_raster_view().unwrap());
    assert_eq!(window_changes(&finalized.fields[0]), [0x82, 0x84]);
    assert_eq!(finalized.fields[0].lost, 0);
    assert!(finalized.fields[0].field_index.is_some());
    assert!(tracked.digests().is_some());
    assert_eq!(tracked.digests(), play.digests());
    assert_eq!(pcm.frames, play_pcm.frames);
    assert_eq!(state_hash(&mut tracked), state_hash(&mut play));
    let actual = state_bytes(&mut tracked);
    let expected = state_bytes(&mut play);
    assert_eq!(actual.len(), expected.len());
    assert_eq!(actual.iter().zip(&expected).position(|(a, b)| a != b), None);
}

#[test]
fn raster_capture_retains_only_confirmed_fields_and_invalidates_on_restore() {
    let (rom, _) = raster_rom();
    let mut md = session(&rom);
    let mut audio = sink();
    md.set_vdp_raster_tracking(true).unwrap();
    let epoch = md.vdp_raster_view().unwrap().epoch;
    assert!(md.configure_rewind(16 * 1024 * 1024, 1));

    assert_eq!(
        frame(&mut md, &mut audio, ExecutionPhase::Retained),
        RunOutcome::FrameDone
    );
    md.capture_rewind().unwrap();
    let retained = md.vdp_raster_view().unwrap();
    let saved = state_bytes(&mut md);

    let mut scratch = Sink {
        first: md.system.audio_position(),
        frames: Vec::new(),
    };
    assert_eq!(
        frame(&mut md, &mut scratch, ExecutionPhase::Speculative),
        RunOutcome::FrameDone
    );
    let ahead = md.vdp_raster_view().unwrap();
    assert_eq!(ahead.fields, retained.fields);
    assert_eq!(ahead.observed_until, retained.observed_until);
    assert_ne!(ahead.cut, ahead.observed_until.unwrap());

    audio = Sink {
        first: md.system.audio_position(),
        frames: Vec::new(),
    };
    for _ in 0..3 {
        assert_eq!(
            frame(&mut md, &mut audio, ExecutionPhase::Retained),
            RunOutcome::FrameDone
        );
        md.capture_rewind().unwrap();
    }
    let view = md.vdp_raster_view().unwrap();
    assert_eq!(
        (view.fields.len(), view.evicted_fields, view.gaps),
        (2, 2, 1)
    );
    assert_eq!(view.epoch, epoch);
    assert_eq!(view.observed_until, Some(view.cut));
    assert!(view.fields.iter().all(|f| f.complete));

    md.rewind(1).unwrap();
    let rewound = md.vdp_raster_view().unwrap();
    assert_eq!(rewound.epoch, epoch + 1);
    assert!(rewound.fields.is_empty());

    md.load_state(StateContext::SameBinary, StateSource::Bytes(&saved))
        .unwrap();
    let restored = md.vdp_raster_view().unwrap();
    assert_eq!(restored.epoch, rewound.epoch + 1);
    assert_eq!(restored.cut, retained.cut);
    assert!(restored.fields.is_empty());

    md.clear_vdp_raster_history().unwrap();
    assert_eq!(md.vdp_raster_view().unwrap().epoch, restored.epoch + 1);
    md.set_vdp_raster_tracking(false).unwrap();
    assert_eq!(md.vdp_raster_view(), Err(DebugError::Unavailable));
    md.set_vdp_raster_tracking(true).unwrap();
    assert!(md.vdp_raster_view().unwrap().fields.is_empty());
    md.set_integrity_mode(true).unwrap();
    assert_eq!(md.vdp_raster_tracking(), None);
    assert_eq!(md.set_vdp_raster_tracking(true), Err(DebugError::Refused));
    assert_eq!(md.vdp_raster_view(), Err(DebugError::Refused));
    assert_eq!(md.clear_vdp_raster_history(), Err(DebugError::Refused));

    let mut pbc = pbc_battery();
    assert_eq!(pbc.vdp_raster_tracking(), None);
    assert_eq!(
        pbc.set_vdp_raster_tracking(true),
        Err(DebugError::Unsupported)
    );
    assert_eq!(pbc.vdp_raster_view(), Err(DebugError::Unsupported));
    assert_eq!(pbc.clear_vdp_raster_history(), Err(DebugError::Unsupported));
}
