// SPDX-License-Identifier: MPL-2.0
use super::*;

use core::num::NonZeroU8;
use top_host_api::{EffectKind, Message, MessageLevel, MessageTarget, MessageType};

const fn colours() -> [u32; 4096] {
    let mut table = [0; 4096];
    let mut i = 0_u16;
    while i < 4096 {
        table[i as usize] = i as u32;
        i += 1;
    }
    table
}
static RGB: [u32; 4096] = colours();
static TABLES: [DacTable; 1] = [DacTable {
    source: SourceId(0),
    colour_bits: 12,
    rgb: &RGB,
}];

fn fixture(id: u64) -> NativeSession<Md> {
    let mut rom = idle();
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
    // On each guest VBlank, write a counter combined with the pad's Up bit
    // to odd-lane SRAM and to the backdrop colour. The counter distinguishes
    // successive fields even when the input is held.
    let code: [u16; 45] = [
        0x13fc, 1, 0x00a1, 0x30f1, // MOVE.B #1,$a130f1
        0x33fc, 0x8144, 0x00c0, 4, // display on
        0x33fc, 0x8f02, 0x00c0, 4,      // VDP increment
        0x7200, // MOVEQ #0,D1
        0x3039, 0x00c0, 4, 0x0800, 3, 0x66f4, // wait for active
        0x3039, 0x00c0, 4, 0x0800, 3, 0x67f4, // wait for blank
        0x5401, 0x1039, 0x00a1, 3, 0x0240, 1, 0x8001, // count and pad
        0x13c0, 0x0020, 1, 0xe348, // store SRAM, shift for CRAM
        0x23fc, 0xc000, 0, 0x00c0, 4, 0x33c0, 0x00c0, 0, 0x60c0,
    ];
    for (word, bytes) in code.into_iter().zip(rom[0x200..].chunks_exact_mut(2)) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let mut session = NativeSession::new(load(&rom, false, id));
    session.set_dac_profile(DacProfile {
        id: "run-ahead/1",
        tables: &TABLES,
    });
    session.defer_video(None);
    session
}

#[derive(Default)]
struct Edges(Vec<Effect>);

impl EffectSink for Edges {
    fn stage(&mut self, effect: Effect) {
        self.0.push(effect);
    }
}

fn picture(field: &crate::SealedField) -> crate::SurfaceDigest {
    let mut surface = Surface::md();
    field.resolve(&mut surface);
    surface.digest()
}

fn edge(time: Time, ordinal: u16) -> Effect {
    Effect {
        time,
        source: SourceId(0),
        ordinal,
        kind: EffectKind::Message(Message {
            text: "fixture".into(),
            duration_ms: 1000,
            priority: 1,
            level: MessageLevel::Info,
            target: MessageTarget::Osd,
            kind: MessageType::Notification,
            progress: -1,
        }),
    }
}

fn pad(index: u64) -> u16 {
    if index % 2 == 0 { 0 } else { 1 << 4 }
}

fn replay(index: u64, lead: u8) -> NativeSession<Md> {
    // Replay the whole script so the oracle's picture history is independent
    // of the driver's slot restore. Repeat the last pad sample for the lead.
    let mut oracle = fixture(3);
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    for frame in 0..=index + u64::from(lead) {
        oracle.sample_pad(0, pad(frame.min(index))).unwrap();
        assert_eq!(
            oracle.run_frame(
                RunControl {
                    audio: false,
                    ..RUN
                },
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut Effects,
                }
            ),
            RunOutcome::FrameDone
        );
    }
    oracle
}

fn compare_save_offers(
    ahead: &mut NativeSession<Md>,
    straight: &mut NativeSession<Md>,
    oracle: &NativeSession<Md>,
) {
    let retained = straight.save_write().cloned();
    let confirmed = ahead.save_write().cloned();
    assert_eq!(
        confirmed.as_ref().map(crate::SaveWrite::pages),
        retained.as_ref().map(crate::SaveWrite::pages)
    );
    assert_ne!(straight.system.export_save(), oracle.system.export_save());
    for (session, write) in [(ahead, confirmed), (straight, retained)] {
        if let Some(write) = write {
            assert!(session.acknowledge_save(write.id(), crate::WriteAck::Complete));
        }
        assert!(session.save_write().is_none());
    }
}

#[test]
fn private_prediction_preserves_retained_diagnostics() {
    use top_core::{DiagnosticEvent, DiagnosticMachine as _};

    let record = |depth| {
        let mut session = fixture(1);
        session.set_diagnostics(true);
        let mut journal = crate::EffectJournal::default();
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        (0..3)
            .map(|index| {
                assert_eq!(
                    session.run_native_field(
                        depth,
                        &mut journal,
                        index,
                        RUN,
                        &mut FrameOutputs {
                            video: VideoOut::None,
                            audio: &mut audio,
                            effects: &mut Effects,
                        }
                    ),
                    RunOutcome::FrameDone
                );
                let mut events = Vec::new();
                assert_eq!(
                    session.drain_diagnostics(&mut |event| events.push(event)),
                    0
                );
                events
            })
            .collect::<Vec<_>>()
    };
    let straight = record(None);
    assert!(
        straight[0]
            .iter()
            .any(|event| matches!(event, DiagnosticEvent::VdpMode { display: true, .. }))
    );
    assert!(straight[1..].iter().all(Vec::is_empty));
    assert_eq!(record(NonZeroU8::new(1)), straight);
}

#[test]
fn changing_inputs_keep_state_audio_save_ram_and_effects_on_the_retained_timeline() {
    for lead in [1, 2] {
        let mut ahead = fixture(1);
        let mut straight = fixture(2);
        let mut journal = crate::EffectJournal::default();
        for index in 0..4 {
            let input = pad(index);
            let start = straight.cut();
            let first = straight.system.audio_position();
            let mut reference_audio = Sink {
                first,
                frames: Vec::new(),
            };
            straight.sample_pad(0, input).unwrap();
            assert_eq!(
                straight.run_frame(
                    RUN,
                    &mut FrameOutputs {
                        video: VideoOut::None,
                        audio: &mut reference_audio,
                        effects: &mut Effects,
                    }
                ),
                RunOutcome::FrameDone
            );

            let oracle = replay(index, lead);
            ahead.sample_pad(0, input).unwrap();
            let mut audio = Sink {
                first,
                frames: Vec::new(),
            };
            let mut edges = Edges::default();
            let mut passes = Vec::new();
            assert_eq!(
                ahead.predict(
                    NonZeroU8::new(lead).unwrap(),
                    &mut journal,
                    index,
                    RUN,
                    &mut FrameOutputs {
                        video: VideoOut::None,
                        audio: &mut audio,
                        effects: &mut edges,
                    },
                    |session, ctl, out| {
                        let ordinal = u16::try_from(passes.len()).unwrap();
                        passes.push(ctl);
                        out.effects.stage(edge(session.cut(), ordinal));
                        session.run_native_pass(ctl, out)
                    }
                ),
                RunOutcome::FrameDone
            );

            assert_eq!(passes[0], RUN);
            assert_eq!(passes.len(), usize::from(lead) + 1);
            for (step, ctl) in passes.iter().enumerate().skip(1) {
                assert_eq!(ctl.phase, ExecutionPhase::Speculative);
                assert!(!ctl.audio);
                assert_eq!(ctl.video, step == usize::from(lead));
            }
            assert_eq!(audio.frames, reference_audio.frames);
            assert!(!audio.frames.is_empty());
            assert_eq!(journal.confirmed_field(), Some(index));
            assert_eq!(edges.0.len(), 1);
            assert_eq!((edges.0[0].time, edges.0[0].ordinal), (start, 0));
            assert_eq!(ahead.cut(), straight.cut());
            assert_eq!(ahead.next_index, index + 1);
            assert_eq!(ahead.state_hash(), straight.state_hash());
            assert_eq!(ahead.digests(), straight.digests());
            assert_eq!(
                ahead.capture.field().map(|field| field.info),
                straight.capture.field().map(|field| field.info)
            );
            for master in [top_core::MasterSlot::M68000, top_core::MasterSlot::Z80] {
                assert_eq!(
                    ahead.system.debug_location(master),
                    straight.system.debug_location(master),
                    "receipts after field {index}, lead {lead}"
                );
            }

            let prediction = ahead.predicted_video().unwrap().0;
            assert_eq!(prediction.info.index, index + u64::from(lead));
            assert_eq!(
                picture(&prediction),
                picture(&oracle.sealed_video().unwrap())
            );
            assert_ne!(
                picture(&prediction),
                picture(&straight.sealed_video().unwrap())
            );
            assert_eq!(
                ahead.save_slot("retained").unwrap(),
                straight.save_slot("retained").unwrap()
            );

            compare_save_offers(&mut ahead, &mut straight, &oracle);
        }
    }
}

#[test]
fn armed_debugger_and_integrity_mode_suspend_prediction() {
    use top_host_api::Probe as _;

    let mut session = fixture(1);
    let mut journal = crate::EffectJournal::default();
    let mut audio = Sink {
        first: 0,
        frames: Vec::new(),
    };
    let mut run = |session: &mut NativeSession<Md>, index| {
        session.run_native_field(
            NonZeroU8::new(1),
            &mut journal,
            index,
            RUN,
            &mut FrameOutputs {
                video: VideoOut::None,
                audio: &mut audio,
                effects: &mut Effects,
            },
        )
    };
    let key = crate::settings::RUN_AHEAD_KEY;
    assert_eq!(session.settings().value(key), Some("0"));
    assert_eq!(session.run_ahead_depth(), None);
    assert_eq!(run(&mut session, 0), RunOutcome::FrameDone);
    assert!(session.predicted_video().is_some());

    let rule = session
        .set_rule(top_host_api::Rule {
            source: crate::VDP,
            selector: top_host_api::RuleSelector::Field { index: 1 },
        })
        .unwrap();
    assert!(matches!(run(&mut session, 1),
        RunOutcome::Stopped(reason) if reason.field_finalized));
    assert!(session.predicted_video().is_none());
    session.clear_rule(rule).unwrap();

    session.integrity_gate.forced = true;
    assert_eq!(run(&mut session, 2), RunOutcome::FrameDone);
    assert!(session.predicted_video().is_none());
    assert_eq!(
        session.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: key.into(),
                value: "0".into()
            },
        }),
        Err(EventError::Refused)
    );
}

#[test]
fn player_pause_during_prediction_returns_the_retained_picture_promptly() {
    use top_host_api::Probe as _;

    for request_phase in [ExecutionPhase::Retained, ExecutionPhase::Speculative] {
        let mut session = fixture(1);
        let handle = session.pause_handle().unwrap();
        let mut journal = crate::EffectJournal::default();
        let mut audio = Sink {
            first: 0,
            frames: Vec::new(),
        };
        let mut passes = 0;
        assert_eq!(
            session.predict(
                NonZeroU8::new(4).unwrap(),
                &mut journal,
                0,
                RUN,
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut Effects,
                },
                |session, ctl, out| {
                    passes += 1;
                    let result = session.run_native_pass(ctl, out);
                    if ctl.phase == request_phase {
                        handle.request_field_boundary();
                    }
                    result
                },
            ),
            RunOutcome::FrameDone
        );
        assert_eq!(
            passes,
            if request_phase == ExecutionPhase::Retained {
                1
            } else {
                2
            }
        );
        assert!(session.predicted_video().is_none());
        assert!(session.slot_ready());
        assert!(session.sealed_video().unwrap().info.complete);
        // Command admission clears the request; resume runs the next field.
        session.pause().unwrap();
        assert_eq!(
            session.run_frame(
                RUN,
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut Effects,
                },
            ),
            RunOutcome::FrameDone
        );
        assert_eq!(session.next_index, 2);
    }
}
