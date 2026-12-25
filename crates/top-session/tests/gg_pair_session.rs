// SPDX-License-Identifier: MPL-2.0
#[path = "support/gg_pair_movie.rs"]
mod movie;

use std::{
    collections::BTreeMap,
    convert::Infallible,
    num::{NonZeroU8, NonZeroU64},
};
use top_core::{
    System,
    cartridge::sms::{Board, SegaWiring, SramSize},
    sms::{FIELD_TICKS, GgPair, GgPairExt, SmsBoard, SmsExt},
};
use top_host_api::{
    AudioSink, CoreSession, Diagnostic, Effect, EffectSink, EventError, ExecutionPhase,
    FrameOutputs, HostEvent, HostEventKind, PcmBatch, Ratio, ResetKind, RunControl, RunOutcome,
    StateContext, StateError, StateSink, StateSource, Time, VideoOut,
};
use top_session::{
    GG_AUDIO_FOCUS_KEY, GgLinkOptions, GgPairBoard, GgPairSession, GgSeat, GgSeatDigests,
    SmsBatterySave, SmsSession, WriteAck,
};

const BOARD: SmsBoard = SmsBoard::GameGear3155378Ntsc;
const WIRING: Board = Board::sega(SegaWiring::Pages3, Some(SramSize::KiB8));
const A: GgSeat = GgSeat::A;
const B: GgSeat = GgSeat::B;
const RETAINED: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

fn cartridge(label: u8, program: bool) -> Box<[u8]> {
    let mut payload = vec![0; 0x8000];
    payload[0x7fff] = label;
    if !program {
        payload[0] = 0x76;
        return payload.into_boxed_slice();
    }
    let mut rom = Vec::new();
    let out = |rom: &mut Vec<u8>, port, value| rom.extend([0x3e, value, 0xd3, port]);
    for value in [0x04, 0x80, 0x00, 0x81] {
        out(&mut rom, 0xbf, value);
    }
    // Distinct headphone channels, frequencies and amplitudes.
    out(&mut rom, 0x06, if label == 3 { 0x10 } else { 0x01 });
    out(&mut rom, 0x7f, 0x80 | label);
    out(&mut rom, 0x7f, 0x03);
    out(&mut rom, 0x05, 0x30);
    out(&mut rom, 0x03, label);
    rom.extend([0x3e, 8, 0x32, 0xfc, 0xff]); // Map SRAM.
    rom.extend([0x06, 0]); // Last pad sample in B.
    let repeat = u8::try_from(rom.len()).unwrap();
    rom.extend([0xdb, 0x00, 0x32, 0x01, 0x80]); // Start to SRAM.
    rom.extend([0xdb, 0x04, 0x32, 0x02, 0x80]); // RX to SRAM.
    rom.extend([0xdb, 0xdc, 0xb8, 0x28, 29]); // Skip updates if the pad is unchanged.
    rom.extend([0x47, 0x32, 0x00, 0x80]); // Pad to SRAM.
    rom.extend([0xe6, 0x0f, 0xf6, 0x90, 0xd3, 0x7f]); // Pad controls volume.
    out(&mut rom, 0xbf, 0x20);
    out(&mut rom, 0xbf, 0xc0);
    rom.extend([0x78, 0xe6, 0x0f, 0xf6, label << 4, 0xd3, 0xbe]);
    out(&mut rom, 0xbe, label);
    rom.extend([0xc3, repeat, 0]);
    assert_eq!(rom[usize::from(repeat) + 15 + 29], 0xc3);
    payload[..rom.len()].copy_from_slice(&rom);
    payload.into_boxed_slice()
}

fn boards(labels: [u8; 2], program: bool) -> [GgPairBoard<'static>; 2] {
    labels.map(|label| GgPairBoard {
        payload: cartridge(label, program),
        wiring: Some(WIRING),
        save: None,
        bios: None,
        enhanced_psg: false,
    })
}

fn boot(labels: [u8; 2], program: bool, instance: u64) -> GgPairSession {
    let system = System::<GgPair>::gg_pair_boot(
        boards(labels, program),
        GgLinkOptions::DEFAULT,
        instance.try_into().unwrap(),
    )
    .unwrap();
    GgPairSession::from_gg_pair_system(system)
}

fn single(label: u8, program: bool, save: Option<SmsBatterySave<'_>>) -> Box<SmsSession> {
    Box::new(SmsSession::from_sms_system(
        System::sms_boot_cartridge(
            BOARD,
            cartridge(label, program),
            Some(WIRING),
            save,
            NonZeroU64::MIN,
        )
        .unwrap(),
    ))
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Audio {
    batches: Vec<(u64, Ratio, Vec<[i16; 2]>)>,
}

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.batches
            .push((batch.first, batch.rate, batch.frames.to_vec()));
    }
}

struct Effects;

impl EffectSink for Effects {
    fn stage(&mut self, effect: Effect) {
        panic!("unexpected {effect:?}");
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Frame {
    dimensions: [u32; 3],
    aspect: Ratio,
    pixels: Vec<u8>,
    complete: bool,
}

impl Frame {
    fn from_output(video: &VideoOut<'_>) -> Option<Self> {
        let VideoOut::Software(frame) = video else {
            return None;
        };
        let row_bytes = frame.width as usize * 4;
        Some(Self {
            dimensions: [frame.width, frame.height, frame.pitch],
            aspect: frame.aspect,
            complete: frame.field.unwrap().complete,
            pixels: frame
                .pixels
                .chunks_exact(frame.pitch as usize)
                .take(frame.height as usize)
                .flat_map(|row| row[..row_bytes].iter().copied())
                .collect(),
        })
    }

    fn half(&self, seat: GgSeat) -> Vec<u8> {
        let offset = seat as usize * 160 * 4;
        self.pixels
            .chunks_exact(320 * 4)
            .flat_map(|row| row[offset..][..640].iter().copied())
            .collect()
    }
}

fn frame(session: &mut dyn CoreSession, ctl: RunControl) -> (Option<Frame>, Audio) {
    let mut audio = Audio::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut Effects,
    };
    assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
    (Frame::from_output(&out.video), audio)
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn save(session: &mut GgPairSession, ctx: StateContext) -> Bytes {
    let mut bytes = Bytes::default();
    session.save_state(ctx, &mut bytes).unwrap();
    bytes
}

fn pad(
    session: &mut dyn CoreSession,
    seat: GgSeat,
    buttons: u16,
    at: Option<Time>,
) -> Result<(), EventError> {
    session.push_event(HostEvent {
        at,
        kind: HostEventKind::Pad {
            port: seat as u32,
            buttons,
        },
    })
}

fn flush(session: &mut GgPairSession, seat: GgSeat) -> Vec<u8> {
    let mut image = session.persisted_save(seat).to_vec();
    let write = session.save_write(seat).unwrap().clone();
    for page in write.pages() {
        image[page.offset..][..page.bytes.len()].copy_from_slice(&page.bytes);
    }
    assert!(session.acknowledge_save(seat, write.id(), WriteAck::Complete));
    assert_eq!(session.persisted_save(seat), image);
    image
}

#[test]
fn rejects_future_or_unknown_audio_focus() {
    let mut pair = boot([3, 5], false, 1);
    for (at, value) in [(Some(Time::md(1)), "b"), (None, "unknown")] {
        assert_eq!(
            pair.push_event(HostEvent {
                at,
                kind: HostEventKind::Option {
                    key: GG_AUDIO_FOCUS_KEY.into(),
                    value: value.into(),
                },
            }),
            Err(top_host_api::EventError::Unsupported)
        );
        assert_eq!(pair.audio_focus(), A);
    }
}

#[test]
fn composite_and_focus_match_independent_seats_even_when_delivery_is_off() {
    let mut pair = boot([3, 5], true, 1);
    let mut singles = [single(3, true, None), single(5, true, None)];
    let av = pair.av_info();
    assert_eq!(
        [av.width, av.height, av.max_width, av.max_height],
        [320, 144, 320, 144]
    );
    assert_eq!(av.aspect.numerator, 20);
    assert_eq!(av.aspect.denominator.get(), 9);
    assert_eq!(av.fps, singles[0].av_info().fps);
    assert_eq!(av.sample_rate, singles[0].av_info().sample_rate);
    assert!(pair.caps().timestamped_input && pair.caps().preserves_state_on_load_failure);
    assert!(!pair.caps().probe && !pair.caps().layers);
    assert!(
        pair.probe().is_none() && pair.layers().is_none() && pair.memory().descriptors().is_empty()
    );
    assert_eq!(pair.ports().device(0), Some(1));
    assert_eq!(pair.ports().device(1), Some(1));
    assert_eq!(pair.ports().device(2), None);
    assert_eq!(pair.audio_focus(), A);

    let mut next_pcm = 0;
    for focus in [A, B, B] {
        let opening = pair.cut().edge == 0;
        let hidden = pair.cut().edge == 2 * FIELD_TICKS;
        let at = opening.then_some(Time::md(FIELD_TICKS / 2 + 137));
        let buttons = [0x18, 0x148];
        for (seat, (single, buttons)) in
            GgSeat::ALL.into_iter().zip(singles.iter_mut().zip(buttons))
        {
            pad(&mut pair, seat, buttons, at).unwrap();
            pad(single.as_mut(), A, buttons, at).unwrap();
        }
        let hash = pair.state_hash().unwrap();
        pair.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: GG_AUDIO_FOCUS_KEY.into(),
                value: if focus == A { "a" } else { "b" }.into(),
            },
        })
        .unwrap();
        assert_eq!(pair.state_hash().unwrap(), hash);
        let (composite, sink) = frame(
            &mut pair,
            RunControl {
                video: !hidden,
                audio: !hidden,
                audio_never_needed: hidden,
                ..RETAINED
            },
        );
        let digests = pair.digests().unwrap();
        let [single_a, single_b] = singles
            .each_mut()
            .map(|single| frame(single.as_mut(), RETAINED));
        assert_ne!(single_a.1, single_b.1);
        let expected = if opening {
            [0x903c_ba1b_2250_8539, 0xdc05_477b_1b0c_f26b]
        } else {
            [0x98ad_9347_ff24_1351, 0x3a9c_f8df_61ec_5001]
        };
        assert_eq!(digests.map(|digest| digest.vid2), expected.map(Some));
        let [(first_a, rate_a, pcm_a)] = single_a.1.batches.as_slice() else {
            panic!("expected one PCM batch from A");
        };
        let [(first_b, rate_b, pcm_b)] = single_b.1.batches.as_slice() else {
            panic!("expected one PCM batch from B");
        };
        assert_eq!(
            (*first_a, rate_a, pcm_a.len()),
            (*first_b, rate_b, pcm_b.len())
        );
        assert_eq!(*first_a, next_pcm);
        next_pcm += pcm_a.len() as u64;
        for (seat, (picture, expected_audio)) in GgSeat::ALL.into_iter().zip([single_a, single_b]) {
            assert_eq!(expected_audio.batches.len(), 1);
            let (first, _, samples) = &expected_audio.batches[0];
            assert_eq!(
                digests[seat as usize].aud1,
                top_core::av::audio_digest(*first, samples).unwrap()
            );
            if let Some(composite) = &composite {
                assert!(composite.complete);
                assert_eq!(composite.dimensions, [320, 144, 1280]);
                assert_eq!(composite.aspect, av.aspect);
                assert_eq!(composite.half(seat), picture.unwrap().pixels);
            }
            if !hidden && focus == seat {
                assert_eq!(sink, expected_audio);
            }
        }
        if hidden {
            assert!(composite.is_none() && sink.batches.is_empty());
        }
    }
    assert_eq!(&flush(&mut pair, A)[..2], &[0xfe, 0x40]);
    assert_eq!(&flush(&mut pair, B)[..2], &[0xdb, 0x40]);
}

#[test]
fn per_seat_capacity_and_pair_reset_order() {
    let mut pair = boot([3, 5], true, 1);
    let at = Some(Time::md(FIELD_TICKS - 1));
    for _ in 0..64 {
        pad(&mut pair, B, 0, at).unwrap();
    }
    assert_eq!(pair.sms_input_slots_remaining(A), 64);
    assert_eq!(pair.sms_input_slots_remaining(B), 0);
    assert_eq!(pad(&mut pair, B, 0, at), Err(EventError::Full));
    pad(&mut pair, A, 0, at).unwrap();
    assert_eq!(pair.sms_input_slots_remaining(A), 63);
    frame(&mut pair, RETAINED);
    pair.reset(ResetKind::Soft).unwrap();
    assert_eq!(pair.reset(ResetKind::Soft), Err(EventError::Full));
    pad(&mut pair, A, 0x18, None).unwrap();
    frame(&mut pair, RETAINED);
    assert_eq!(pair.sms_input_slots_remaining(A), 64);
    assert_eq!(pair.sms_input_slots_remaining(B), 64);
    assert_eq!(&flush(&mut pair, A)[..2], &[0xfe, 0x40]);
    assert_eq!(&flush(&mut pair, B)[..2], &[0xff, 0xc0]);
}

#[test]
fn normal_save_continuity_and_derived_b_slot() {
    let labels = [3, 5];
    let standalone = labels.map(|label| single(label, false, None));
    let names = standalone
        .each_ref()
        .map(|session| session.battery_save_filename().unwrap());
    let mut store = BTreeMap::new();
    store.insert(names[0].clone(), vec![0x33; 8192]);
    store.insert(names[1].clone(), vec![0x55; 8192]);
    let open = |labels, instance, store: &BTreeMap<_, _>| {
        GgPairSession::boot(
            boards(labels, false),
            GgLinkOptions::DEFAULT,
            instance,
            |name| Ok::<_, Infallible>(store.get(name).cloned()),
        )
        .unwrap()
    };
    let mut pair = open(labels, NonZeroU64::MIN, &store);
    let b_name = pair.battery_save_filename(B).unwrap();
    assert_eq!(pair.battery_save_filename(A).as_ref(), Some(&names[0]));
    assert_eq!(b_name, names[1].replace(".srm", "-link-b.srm"));
    assert_eq!(pair.persisted_save(A)[0], 0x33);
    assert_eq!(pair.persisted_save(B)[0], 0x55);
    assert!(pair.save_write(B).is_none());
    frame(
        &mut pair,
        RunControl {
            phase: ExecutionPhase::Speculative,
            ..RETAINED
        },
    );
    assert!(!pair.confirm_battery());
    assert!(pair.save_write(A).is_none() && pair.save_write(B).is_none());
    frame(&mut pair, RETAINED);
    assert!(pair.save_write(A).is_none());
    let offered = pair.save_write(B).unwrap().clone();
    assert_eq!(
        offered
            .pages()
            .iter()
            .map(|page| page.bytes.len())
            .sum::<usize>(),
        8192
    );
    assert!(pair.acknowledge_save(B, offered.id(), WriteAck::Incomplete));
    store.insert(b_name, flush(&mut pair, B));
    assert!(pair.save_write(B).is_none());
    assert_eq!(store.get(&names[1]).unwrap()[0], 0x55);
    store.get_mut(&names[1]).unwrap().fill(0x5a);
    let mut reopened = open(labels, NonZeroU64::MIN, &store);
    assert_eq!(reopened.persisted_save(B)[0], 0x55);
    frame(&mut reopened, RETAINED);
    assert!(reopened.save_write(B).is_none());

    let same = open([3, 3], NonZeroU64::MIN, &store);
    assert_eq!(same.persisted_save(A), same.persisted_save(B));
    let fresh = open(labels, NonZeroU64::MIN, &BTreeMap::new());
    assert_eq!(fresh.persisted_save(B), standalone[1].persisted_save());

    let standalone = labels.map(|label| single(label, true, None));
    let names = standalone
        .each_ref()
        .map(|session| session.battery_save_filename().unwrap());
    let keys = standalone
        .each_ref()
        .map(|session| session.battery_ram().unwrap().key);
    store.insert(names[0].clone(), vec![0x33; 8192]);
    store.insert(names[1].clone(), vec![0x5a; 8192]);
    let mut writing = GgPairSession::boot(
        boards(labels, true),
        GgLinkOptions::DEFAULT,
        NonZeroU64::MIN,
        |name| Ok::<_, Infallible>(store.get(name).cloned()),
    )
    .unwrap();
    frame(&mut writing, RETAINED);
    let a_name = writing.battery_save_filename(A).unwrap();
    let b_name = writing.battery_save_filename(B).unwrap();
    let a_bytes = flush(&mut writing, A);
    let b_bytes = flush(&mut writing, B);
    assert_eq!(a_bytes[2], 5);
    assert_eq!(b_bytes[2], 3);
    store.insert(a_name, a_bytes);
    store.insert(b_name, b_bytes);
    let reopened_a = single(
        3,
        true,
        Some(SmsBatterySave {
            key: keys[0],
            bytes: &store[&names[0]],
        }),
    );
    let reopened_b = single(
        5,
        true,
        Some(SmsBatterySave {
            key: keys[1],
            bytes: &store[&names[1]],
        }),
    );
    assert_eq!(reopened_a.persisted_save()[2], 5);
    assert_eq!(reopened_b.persisted_save()[2], 0x5a);
}

#[derive(Debug, PartialEq, Eq)]
struct Confirmed {
    video: Option<Frame>,
    audio: Audio,
    digests: [GgSeatDigests; 2],
    hash: u64,
    writes: [Option<top_session::SaveWrite>; 2],
}

fn replay(
    session: &mut GgPairSession,
    events: &[movie::Input],
    phase: ExecutionPhase,
) -> Confirmed {
    for &event in events {
        session.push_event(event.into()).unwrap();
    }
    let (video, audio) = frame(session, RunControl { phase, ..RETAINED });
    if phase == ExecutionPhase::Replay {
        assert!(session.save_write(A).is_none() && session.save_write(B).is_none());
        assert!(session.confirm_battery());
    }
    Confirmed {
        video,
        audio,
        digests: session.digests().unwrap(),
        hash: session.state_hash().unwrap(),
        writes: GgSeat::ALL.map(|seat| session.save_write(seat).cloned()),
    }
}

#[test]
fn straight_file_netplay_rewind_and_corrected_replay_agree() {
    use movie::{Control, Header, Input, Provenance};
    let mut straight = boot([3, 5], true, 1);
    let mut corrected = boot([3, 5], true, 2);
    let mut restored = boot([3, 5], true, 3);
    let mut rewound = boot([3, 5], true, 4);
    assert!(!rewound.enable_rewind(rewound.positional_len() / 2));
    // Room for the pictures too.
    assert!(rewound.enable_rewind(4 * rewound.positional_len() + (1 << 20)));
    let rewind_job = rewound.capture_rewind().unwrap().unwrap();
    // The first cut is the mirror itself, so the worker has no bytes to pack.
    assert!(rewind_job.bytes().is_empty());
    if let Some(packed) = rewind_job.compress() {
        assert!(rewound.accept_rewind(packed));
    }
    let boot_header = Header::from_session(&straight, Provenance::Boot);
    let opening = [Input {
        tick: 1,
        control: Control::Pad {
            seat: B,
            buttons: 0x18,
        },
    }];
    let opening_bytes = movie::encode(boot_header, &opening);
    assert_eq!(movie::decode(boot_header, &opening_bytes).unwrap(), opening);
    for session in [&mut straight, &mut corrected, &mut restored, &mut rewound] {
        assert_eq!(Header::from_session(session, Provenance::Boot), boot_header);
        replay(session, &opening, ExecutionPhase::Retained);
        flush(session, A);
        flush(session, B);
        session.set_audio_focus(B);
    }

    let rewind_delta = rewound.capture_rewind().unwrap().unwrap();
    let shown = rewound.retained_picture().unwrap().pixels.to_vec();
    assert_eq!(rewound.rewind_available(), 1);
    let changed = rewind_delta.bytes().len();
    assert!(changed != 0 && changed < rewound.positional_len());
    if let Some(packed) = rewind_delta.compress() {
        assert!(rewound.accept_rewind(packed));
    }

    let netplay = save(&mut straight, StateContext::Netplay);
    let file = save(&mut straight, StateContext::File);
    let cut = straight.cut().edge;
    let checkpoint_hash = straight.state_hash().unwrap();
    let provenance = Provenance::Checkpoint {
        cut,
        hash: checkpoint_hash,
    };
    let header = Header::from_session(&straight, provenance);
    let bytes = movie::encode(header, &recorded_events(cut));
    let events = movie::decode(header, &bytes).unwrap();

    let mut wrong = events.clone();
    wrong[1].control = Control::Pad {
        seat: A,
        buttons: 0x20,
    };
    wrong[2].control = Control::Pad {
        seat: B,
        buttons: 0x40,
    };
    let discarded = replay(&mut corrected, &wrong, ExecutionPhase::Speculative);
    assert_eq!(discarded.writes, [None, None]);
    assert!(!corrected.confirm_battery());
    corrected
        .load_state(StateContext::Netplay, StateSource::Bytes(&netplay.0))
        .unwrap();
    assert_eq!(corrected.audio_focus(), B);
    assert_eq!(corrected.state_hash().unwrap(), checkpoint_hash);

    replay(&mut restored, &wrong, ExecutionPhase::Speculative);
    restored
        .load_state(StateContext::File, StateSource::Bytes(&file.0))
        .unwrap();
    replay(&mut rewound, &wrong, ExecutionPhase::Speculative);
    let newest = rewound.capture_rewind().unwrap().unwrap();
    assert_ne!(newest.bytes().len(), rewound.positional_len());
    rewound.rewind(1).unwrap();
    assert_eq!(rewound.state_hash().unwrap(), checkpoint_hash);
    assert_eq!(rewound.retained_picture().unwrap().pixels, shown.as_slice());
    assert!(rewound.slot_ready());
    assert_eq!(rewound.rewind_storage().0, 2);

    let expected = replay(&mut straight, &events, ExecutionPhase::Retained);
    assert_ne!(expected.hash, discarded.hash);
    assert_ne!(expected.video, discarded.video);
    assert_ne!(expected.digests[0], discarded.digests[0]);
    assert_ne!(expected.digests[1], discarded.digests[1]);
    assert!(expected.writes.iter().all(Option::is_some));
    assert_eq!(
        replay(&mut restored, &events, ExecutionPhase::Retained),
        expected
    );
    assert_eq!(
        replay(&mut rewound, &events, ExecutionPhase::Retained),
        expected
    );
    assert_eq!(
        replay(&mut corrected, &events, ExecutionPhase::Replay),
        expected
    );
}

#[test]
fn a_pair_rewind_restores_both_screens_and_saves_and_repeats_the_fields() {
    let mut pair = boot([3, 5], true, 1);
    assert!(pair.configure_rewind(16 << 20, 8));
    pair.capture_rewind().unwrap().unwrap();
    assert!(pair.retained_picture().is_none());
    let press = |pair: &mut GgPairSession, field: u16| {
        pad(pair, A, field << 4, None).unwrap();
        pad(pair, B, (field << 4) | 1, None).unwrap();
    };
    let mut cuts = Vec::new();
    for field in 1..=5 {
        press(&mut pair, field);
        let output = frame(&mut pair, RETAINED);
        let job = pair.capture_rewind().unwrap().unwrap();
        // Half of the history stays raw, as with a busy worker.
        if field % 2 == 0 {
            assert!(pair.accept_rewind(job.compress().unwrap()));
        }
        cuts.push((pair.cut(), pair.state_hash().unwrap(), output));
    }
    let images = GgSeat::ALL.map(|seat| flush(&mut pair, seat));
    assert!(pair.capture_rewind().unwrap().is_none());
    assert_eq!(pair.rewind_storage().0, 6);
    assert_eq!(pair.rewind_available(), 5);
    assert_eq!(pair.rewind(6), Err(StateError::Invalid));

    // Cut 4 is packed. Cut 3 is raw.
    for index in [3, 2] {
        pair.rewind(1).unwrap();
        let (cut, hash, (picture, _)) = &cuts[index];
        assert_eq!(pair.cut(), *cut);
        assert_eq!(pair.state_hash().unwrap(), *hash);
        let shown = VideoOut::Software(pair.retained_picture().unwrap());
        assert_eq!(Frame::from_output(&shown), *picture);
        assert!(pair.slot_ready());
        pair.save_named_slot("rewound").unwrap();
    }
    for (seat, newest) in GgSeat::ALL.into_iter().zip(images) {
        assert_ne!(flush(&mut pair, seat), newest);
    }
    for (field, (cut, hash, output)) in (4..).zip(&cuts[3..]) {
        press(&mut pair, field);
        assert_eq!(frame(&mut pair, RETAINED), *output);
        assert_eq!(pair.cut(), *cut);
        assert_eq!(pair.state_hash().unwrap(), *hash);
    }
    // The cut at power-on has no picture.
    pair.rewind(pair.rewind_available()).unwrap();
    assert_eq!(pair.cut(), Time::md(0));
    assert!(pair.retained_picture().is_none());

    pair.disable_rewind();
    assert_eq!(pair.rewind(1), Err(StateError::Unsupported));
}

fn recorded_events(cut: u64) -> [movie::Input; 3] {
    use movie::{Control, Input};
    [
        Input {
            tick: cut,
            control: Control::Reset,
        },
        Input {
            tick: cut,
            control: Control::Pad {
                seat: A,
                buttons: 0x118,
            },
        },
        Input {
            tick: cut + 10_000,
            control: Control::Pad {
                seat: B,
                buttons: 0x28,
            },
        },
    ]
}

#[test]
fn fixture_codec_checks_manifest_durable_hashes_provenance_and_order() {
    use movie::{Header, Provenance};
    let mut session = boot([3, 5], true, 1);
    let at_boot = Header::from_session(&session, Provenance::Boot);
    frame(&mut session, RETAINED);
    let cut = session.cut().edge;
    let hash = session.state_hash().unwrap();
    let header = Header::from_session(&session, Provenance::Checkpoint { cut, hash });
    let events = recorded_events(cut);
    let bytes = movie::encode(header, &events);
    assert_eq!(movie::decode(header, &bytes).unwrap(), events);
    assert!(movie::decode(header, &bytes[..bytes.len() - 1]).is_none());
    let mut mismatch = header;
    mismatch.identity.manifest.seats.swap(0, 1);
    assert!(movie::decode(mismatch, &bytes).is_none());
    let mut mismatch = header;
    mismatch.durable[1] ^= 1;
    assert!(movie::decode(mismatch, &bytes).is_none());
    assert!(movie::decode(at_boot, &bytes).is_none());
    assert!(movie::decode(header, &movie::encode(header, &[events[2], events[1]])).is_none());
}

#[test]
fn run_ahead_has_one_predicted_picture_and_only_retained_pcm_and_saves() {
    let mut predicted = boot([3, 5], true, 1);
    let mut direct = boot([3, 5], true, 2);
    for session in [&mut predicted, &mut direct] {
        pad(session, A, 0x18, Some(Time::md(FIELD_TICKS + 1))).unwrap();
        pad(session, B, 0x28, Some(Time::md(FIELD_TICKS + 1))).unwrap();
    }
    let (_, retained_audio) = frame(&mut direct, RETAINED);
    let digests = direct.digests();
    let hash = direct.state_hash().unwrap();
    let mut pcm = Audio::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut Effects,
    };
    assert_eq!(
        predicted.run_native_field(NonZeroU8::new(1), RETAINED, &mut out),
        RunOutcome::FrameDone
    );
    let image = Frame::from_output(&out.video);
    assert_eq!(pcm, retained_audio);
    assert_eq!(predicted.state_hash().unwrap(), hash);
    assert_eq!(predicted.digests(), digests);
    for seat in GgSeat::ALL {
        assert_eq!(flush(&mut predicted, seat), flush(&mut direct, seat));
        assert!(predicted.save_write(seat).is_none());
    }
    assert_eq!(image, frame(&mut direct, RETAINED).0);
}

#[test]
fn strict_stop_names_the_seat_and_keeps_provisional_outputs_private() {
    let mut boards = boards([3, 5], false);
    boards[1].payload[..4].copy_from_slice(&[0xdb, 1, 0x76, 0]);
    let system =
        System::<GgPair>::gg_pair_boot(boards, GgLinkOptions::STRICT, NonZeroU64::MIN).unwrap();
    let mut session = GgPairSession::from_gg_pair_system(system);
    let mut audio = Audio::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut Effects,
    };
    let RunOutcome::Stopped(stop) = session.run_frame(RETAINED, &mut out) else {
        panic!("strict session should stop at the EXT access");
    };
    assert_eq!(
        stop.device_errors[0].diagnostics,
        [Diagnostic::Evidence(
            "GG seat B requires HACK-0015 (U-0444)"
        )]
    );
    assert_eq!(stop.cut, session.cut());
    assert!(audio.batches.is_empty());
    assert!(session.digests().is_none());
    assert!(session.save_write(A).is_none() && session.save_write(B).is_none());
    let image = save(&mut session, StateContext::Netplay);
    assert_eq!(image.0.len(), session.positional_len());
}

#[test]
fn integrity_claim_admission_checks_settings_on_both_seats() {
    use top_host_api::{DebugError, ENHANCED_PSG_COLD_BOOT};
    use top_session::IntegrityClaim;

    for seat in GgSeat::ALL {
        let mut boards = boards([3, 5], false);
        boards[seat as usize].enhanced_psg = true;
        let system =
            System::<GgPair>::gg_pair_boot(boards, GgLinkOptions::DEFAULT, NonZeroU64::MIN)
                .unwrap();
        let mut pair = GgPairSession::from_gg_pair_system(system);
        assert_eq!(
            pair.enter_integrity_claim(IntegrityClaim::Ranked),
            Err(DebugError::IntegrityOption(ENHANCED_PSG_COLD_BOOT))
        );
    }
    let mut pair = boot([3, 5], false, 1);
    // The RX error clear (former HACK-0014) is a documented rule.
    assert_eq!(pair.integrity().hacks, ["HACK-0015"]);
    let before = save(&mut pair, StateContext::File);
    pair.enter_integrity_claim(IntegrityClaim::Ranked).unwrap();
    assert_eq!(
        pair.load_state(StateContext::File, StateSource::Bytes(&before.0)),
        Err(StateError::Refused)
    );
    assert!(!pair.enable_rewind(10 * pair.positional_len()));
    pair.set_audio_focus(B);
    pad(&mut pair, B, 8, None).unwrap();
    frame(&mut pair, RETAINED);
    assert_eq!(pair.audio_focus(), B);
}

#[test]
fn external_mid_field_load_marks_the_suffix_incomplete() {
    let mut system = System::<GgPair>::gg_pair_boot(
        boards([3, 5], true),
        GgLinkOptions::DEFAULT,
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut slot = system.slot();
    let cut = Time::md(FIELD_TICKS / 2 + 137);
    assert_eq!(
        system.run_until(&mut top_core::Play, cut, &mut slot),
        top_core::RunOutcome::Reached(cut)
    );
    let image = save(
        &mut GgPairSession::from_gg_pair_system(system),
        StateContext::Netplay,
    );
    let mut restored = boot([3, 5], true, 2);
    restored
        .load_state(StateContext::Netplay, StateSource::Bytes(&image.0))
        .unwrap();

    let mut pcm = Audio::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut Effects,
    };
    assert_eq!(
        restored.run_native_field(NonZeroU8::new(1), RETAINED, &mut out),
        RunOutcome::FrameDone
    );
    assert!(!Frame::from_output(&out.video).unwrap().complete);
    assert!(restored.digests().is_none());

    let mut straight = boot([3, 5], true, 3);
    frame(&mut straight, RETAINED);
    assert_eq!(
        restored.state_hash().unwrap(),
        straight.state_hash().unwrap()
    );
    assert_eq!(
        frame(&mut restored, RETAINED),
        frame(&mut straight, RETAINED)
    );
    assert_eq!(restored.digests(), straight.digests());
}

#[test]
fn gate_p_conformance_gg_pair() {
    use top_host_api::DebugError;
    use top_session::IntegrityClaim;

    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        let mut pair = boot([3, 5], false, 1);
        pair.enter_integrity_claim(claim).unwrap();
        assert_eq!(pair.active_integrity_claim(), Some(claim));
        assert!(pair.integrity_mode());
        let saved = save(&mut pair, StateContext::File);
        assert_eq!(
            pair.load_state(StateContext::File, StateSource::Bytes(&saved.0)),
            Err(StateError::Refused)
        );
        assert_eq!(pair.rewind(1), Err(StateError::Refused));
        assert!(!pair.enable_rewind(10 * pair.positional_len()));
        assert_eq!(pair.active_integrity_claim(), Some(claim));

        pair.leave_integrity_claim();
        assert_eq!(pair.active_integrity_claim(), None);
        assert!(!pair.integrity_mode());
        assert_eq!(
            pair.enter_integrity_claim(claim),
            Err(DebugError::IntegrityRequiresColdBoot)
        );
        pair.load_state(StateContext::File, StateSource::Bytes(&saved.0))
            .unwrap();
        assert_eq!(pair.active_integrity_claim(), None);
    }

    let mut mode = boot([3, 5], false, 2);
    mode.set_integrity_mode(true).unwrap();
    assert_eq!(
        mode.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );
    mode.set_integrity_mode(false).unwrap();
    assert_eq!(mode.active_integrity_claim(), None);
    assert_eq!(
        mode.enter_integrity_claim(IntegrityClaim::Hardcore),
        Err(DebugError::IntegrityRequiresColdBoot)
    );
}
