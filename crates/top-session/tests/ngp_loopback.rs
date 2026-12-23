// SPDX-License-Identifier: MPL-2.0
//! The continuity loopback of the Pocket session (ADR-0019 "Implementation
//! cuts", SESSION #338). A machine is interrupted at an exclusive cut, its
//! Positional image is restored into a fresh machine, and the live and the
//! restored session each run to the next field cut. Both must match straight
//! execution: the state hash, the indexed PCM pairs and, at a field cut, the
//! digests.
//!
//! The cuts straddle a host input, a soft reset, a PCM pair boundary and the
//! vertical-blank entry, so the restore lands inside a TLCS beat, an open
//! Z80 bus request and a partial output pair. Project-authored bytes only:
//! the paired reset stub and a tiny guest program, no firmware and no game.
use core::num::NonZeroU64;
use top_core::{
    Play, RunOutcome, System, Time,
    ngp::{BIOS_LEN, Input, Model, Ngp, NgpExt, NgpStateExt},
};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, RunControl,
    RunOutcome as Host, VideoOut,
};
use top_session::NgpSession;

const FIELD: u64 = 204_970;

/// Host inputs and a soft reset, on ticks that are not field edges.
const SCRIPT: [(u64, Input); 5] = [
    (70_001, Input::Pad(0x11)),
    (100_000, Input::Reset),
    (130_000, Input::Pad(0x40)),
    (FIELD + 5_000, Input::Pad(0)),
    (FIELD + 99_999, Input::Pad(0x02)),
];

fn fixture() -> System<Ngp> {
    let mut bios = vec![0xff; BIOS_LEN];
    let reset = [
        6, 7, 0x47, 0, 0x6c, 0, 0, 0x08, 0x3c, 0x20, 0x08, 0x3d, 0xff, 0x08, 0x3e, 0x80, 0x08,
        0x3f, 0x7f, 0x08, 0x5c, 0xff, 0x08, 0x5d, 0xff, 0x08, 0x68, 0x17, 0x08, 0x69, 0x17, 0x08,
        0x6a, 0x10, 0xf1, 0, 0x40, 0, 0, 0xe2, 0x1c, 0, 0x20, 0x20, 0xb0, 0xd8,
    ];
    bios[..reset.len()].copy_from_slice(&reset);
    bios[0xff00..0xff04].copy_from_slice(&[0, 0, 0xff, 0]);
    let mut cart = vec![0xff; 0x8_0000];
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU LOOPB");
    // LD (4000),A5 and a loop.
    cart[64..71].copy_from_slice(&[0xf1, 0, 0x40, 0, 0xa5, 0x68, 0xfe]);
    System::ngp_testboot(Model::Ngpc, bios.into(), cart.into(), NonZeroU64::MIN)
        .expect("the synthetic fixture boots")
}

fn scripted() -> System<Ngp> {
    let mut system = fixture();
    for (at, input) in SCRIPT {
        system.submit_ngp(Time::ngp(at), input).unwrap();
    }
    system
}

fn run_to(system: &mut System<Ngp>, at: u64) {
    let target = Time::ngp(at);
    assert_eq!(
        system.run_until(&mut Play, target, &mut system.slot()),
        RunOutcome::Reached(target)
    );
}

fn positional(system: &System<Ngp>) -> Vec<u8> {
    let mut bytes = vec![0; system.ngp_positional_size()];
    system
        .save_ngp_positional(&mut bytes, &mut system.state_scratch())
        .unwrap();
    bytes
}

fn restored(bytes: &[u8]) -> System<Ngp> {
    let mut fresh = fixture();
    fresh
        .load_ngp_positional(bytes, &mut fresh.state_scratch())
        .unwrap();
    fresh
}

#[derive(Default)]
struct Pcm {
    first: Option<u64>,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        let first = *self.first.get_or_insert(batch.first);
        assert_eq!(batch.first, first + self.frames.len() as u64);
        self.frames.extend_from_slice(batch.frames);
    }
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl top_host_api::StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), top_host_api::StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, effect: Effect) {
        panic!("unexpected effect {effect:?}");
    }
}

fn field(session: &mut NgpSession) -> Pcm {
    let mut pcm = Pcm::default();
    let mut effects = NoEffects;
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut effects,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: false,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained,
            },
            &mut out,
        ),
        Host::FrameDone,
    );
    pcm
}

#[test]
fn an_interrupted_and_restored_session_matches_straight_execution() {
    // Straight execution is the reference: two fields.
    let mut straight = NgpSession::from_system(scripted());
    let mut audio: Vec<[i16; 2]> = Vec::new();
    let mut ends = Vec::new();
    let mut hashes = Vec::new();
    let mut digests = Vec::new();
    for _ in 0..2 {
        let pcm = field(&mut straight);
        if !pcm.frames.is_empty() {
            assert_eq!(pcm.first, Some(u64::try_from(audio.len()).unwrap()));
        }
        audio.extend(pcm.frames);
        ends.push(straight.cut());
        hashes.push(straight.state_hash().unwrap());
        digests.push(straight.digests());
    }
    assert_eq!(ends[0], Time::ngp(FIELD));
    assert_eq!(
        u64::try_from(audio.len()).unwrap(),
        ends[1].edge.div_ceil(256)
    );
    assert!(digests[0].is_some() && digests[1].is_some());

    let edge = ends[0].edge;
    let cuts = [
        1,
        255,
        256,
        257,
        70_000,
        70_001,
        70_002,
        99_999,
        100_000,
        100_001,
        100_002,
        129_999,
        130_000,
        edge - 1,
        edge,
        edge + 1,
        edge + 5_000,
        edge + 99_998,
        edge + 99_999,
        edge + 100_000,
    ];
    for cut in cuts {
        let index = usize::from(cut >= edge);
        let mut live = scripted();
        run_to(&mut live, cut);
        let image = positional(&live);
        let fresh = restored(&image);
        for (name, system) in [("live", live), ("restored", fresh)] {
            let mut session = NgpSession::from_system(system);
            assert_eq!(session.cut(), Time::ngp(cut), "{name} at {cut}");
            let pcm = field(&mut session);
            assert_eq!(session.cut(), ends[index], "{name} at {cut}");
            assert_eq!(
                session.state_hash().unwrap(),
                hashes[index],
                "{name} at {cut}: state"
            );
            // The pairs of `[cut, end)`, indexed from power-on.
            let first = usize::try_from(cut.div_ceil(256)).unwrap();
            let last = usize::try_from(ends[index].edge.div_ceil(256)).unwrap();
            assert_eq!(pcm.frames.len(), last - first, "{name} at {cut}: pairs");
            assert_eq!(pcm.frames, audio[first..last], "{name} at {cut}: PCM");
            if !pcm.frames.is_empty() {
                assert_eq!(pcm.first, Some(first as u64), "{name} at {cut}: index");
            }
            // Only a whole field has digests.
            if cut == edge {
                assert_eq!(session.digests(), digests[1], "{name} at {cut}: digests");
            } else {
                assert_eq!(session.digests(), None, "{name} at {cut}: partial field");
            }
        }
    }
}

#[test]
fn a_file_at_a_field_cut_restores_into_a_fresh_session_and_matches_too() {
    let mut straight = NgpSession::from_system(scripted());
    field(&mut straight);
    let end = straight.cut();
    assert!(straight.slot_ready());
    let mut file = Bytes::default();
    straight
        .save_state(top_host_api::StateContext::File, &mut file)
        .unwrap();
    let file = file.0;
    let second = field(&mut straight);
    let reference = (straight.state_hash().unwrap(), straight.digests());

    let mut again = NgpSession::from_system(fixture());
    again
        .load_state(
            top_host_api::StateContext::File,
            top_host_api::StateSource::Bytes(&file),
        )
        .unwrap();
    assert_eq!(again.cut(), end);
    let replayed = field(&mut again);
    assert_eq!(replayed.frames, second.frames);
    assert_eq!((again.state_hash().unwrap(), again.digests()), reference);
}
