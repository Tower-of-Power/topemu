// SPDX-License-Identifier: MPL-2.0
//! Two independent guest programs exchange bytes via shared RAM and SIO0.
#[path = "support/ngp_z80.rs"]
mod z80;

use core::num::NonZeroU64;
use top_core::{
    System, Time,
    ngp::{BIOS_LEN, Model, Ngp, NgpExt},
};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, HostEvent,
    HostEventKind, PcmBatch, RunControl, RunOutcome, StateContext, StateError, StateSink,
    StateSource, VideoOut,
};
use top_session::{
    NGP_AUDIO_FOCUS_KEY, NgpPairSession,
    NgpSeat::{A, B},
};

fn board(model: Model, value: u8) -> System<Ngp> {
    // The Z80 publishes a byte to $7F00, then copies the received byte
    // from $7F01 to $7F02. Only the TLCS-900/H has access to SIO0.
    let mut code = z80::main_program(&[(
        0,
        &[
            0x3a, 0x03, 0x0f, // LD A,($0F03)
            0x32, 0x00, 0x0f, // LD ($0F00),A
            0x3a, 0x01, 0x0f, // LD A,($0F01)
            0x32, 0x02, 0x0f, // LD ($0F02),A
            0x18, 0xf8, // JR back to the read
        ],
    )]);
    code.splice(0..0, [0xf1, 3, 0x7f, 0, value]);
    code.truncate(code.len() - 2); // Replace the helper's final JR $.
    code.extend([
        0x08, 0xa2, value, // Distinct right DAC levels.
        0x08, 0x20, 0x80, 0x08, 0x53, 5, 0x08, 0x52, 0x69, 0xc1, 0, 0x7f,
        0x21, // LD A,($7F00)
        0xf0, 0x50, 0x41, // LD ($50),A
        0xc0, 0x50, 0x21, // LD A,($50)
        0xf1, 1, 0x7f, 0x41, // LD ($7F01),A
        0x68, 0xf7, // JR back to the read
    ]);
    let mut bios = vec![0; BIOS_LEN];
    bios[..code.len()].copy_from_slice(&code);
    bios[0xff00..0xff04].copy_from_slice(&z80::START.to_le_bytes());
    let mut cart = vec![0; 0x8_0000];
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU CABLE");
    System::ngp_testboot(model, bios.into(), cart.into(), NonZeroU64::MIN).unwrap()
}

fn pair() -> NgpPairSession {
    NgpPairSession::from_seats(
        [board(Model::Ngp, 0x38), board(Model::Ngpc, 0xe7)],
        NonZeroU64::MIN,
    )
    .unwrap()
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

#[derive(Default)]
struct Pcm(Vec<[i16; 2]>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.first, self.0.len() as u64);
        self.0.extend_from_slice(batch.frames);
    }
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, effect: Effect) {
        panic!("unexpected effect {effect:?}");
    }
}

fn frame(session: &mut NgpPairSession) -> Pcm {
    let mut pcm = Pcm::default();
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut pcm,
        effects: &mut NoEffects,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
    let VideoOut::Software(picture) = out.video else {
        panic!("missing panels")
    };
    assert_eq!(
        (picture.width, picture.height, picture.pitch),
        (320, 152, 1280)
    );
    pcm
}

#[test]
fn both_z80s_receive_peer_data_through_the_tlcs_and_joint_file() {
    let mut s = pair();
    for (port, buttons) in [(0, 1 << 8), (1, 1)] {
        s.push_event(HostEvent {
            at: Some(Time::ngp(50_001)),
            kind: HostEventKind::Pad { port, buttons },
        })
        .unwrap();
    }
    s.advance_to(Time::ngp(11_111), None).unwrap();
    let mut save = Bytes::default();
    s.save_state(StateContext::File, &mut save).unwrap();
    let mut resumed = pair();
    resumed
        .load_state(StateContext::File, StateSource::Bytes(&save.0))
        .unwrap();
    for session in [&mut s, &mut resumed] {
        session.advance_to(Time::ngp(204_970), None).unwrap();
        let sys = session.system();
        assert_eq!(sys.ngp_pair_peek(A, 0x7f02), 0xe7);
        assert_eq!(sys.ngp_pair_peek(B, 0x7f02), 0x38);
        assert_eq!(sys.ngp_pair_peek(A, 0xb0), 0x10);
        assert_eq!(sys.ngp_pair_peek(B, 0xb0), 0x20);
    }
    assert_eq!(resumed.state_hash().unwrap(), s.state_hash().unwrap());
}

#[test]
fn pocket_audio_focus_selects_one_mixer_without_changing_the_timeline() {
    let mut a = pair();
    let mut b = pair();
    assert_eq!(b.options().schema()[0].key, NGP_AUDIO_FOCUS_KEY);
    b.push_event(HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: NGP_AUDIO_FOCUS_KEY.into(),
            value: "b".into(),
        },
    })
    .unwrap();
    assert_eq!(b.options().value(NGP_AUDIO_FOCUS_KEY), Some("b"));
    assert_eq!(b.audio_focus(), B);
    let left = frame(&mut a);
    let right = frame(&mut b);
    assert_eq!(left.0.len(), 801);
    assert_eq!(left.0.len(), right.0.len());
    assert_ne!(left.0, right.0);
    assert_eq!(a.state_hash().unwrap(), b.state_hash().unwrap());
}
