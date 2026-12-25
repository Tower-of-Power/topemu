// SPDX-License-Identifier: MPL-2.0
//! Packet tests for the SH-2 target, on an authored 32X cartridge.

use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, Probe,
    RunControl, RunOutcome, VideoOut,
};
use top_session::{Format, MdSettings, NativeSession, SH_MASTER, SH_SLAVE};

use super::super::{
    GdbConfig,
    server::{Handler, PacketAction},
};

#[allow(dead_code)] // The session tests use the rest of this fixture.
#[path = "../../../../top-session/tests/support/mars_cartridge.rs"]
mod fixture;

type Session = NativeSession<top_core::S32x>;

struct Silent;
impl AudioSink for Silent {
    fn push(&mut self, _: PcmBatch<'_>) {}
}
impl EffectSink for Silent {
    fn stage(&mut self, _: Effect) {}
}

fn session() -> Session {
    session_with(fixture::firmware())
}

fn session_with(firmware: top_session::S32xFirmware) -> Session {
    MdSettings::default()
        .load_s32x(
            &fixture::cartridge(),
            Format::Raw,
            Box::default(),
            firmware,
            std::num::NonZeroU64::MIN,
            None,
        )
        .unwrap()
}

fn reply(handler: &mut Handler, session: &mut Session, packet: &str) -> String {
    match handler.dispatch(session, packet.as_bytes()) {
        PacketAction::Reply(reply) => reply,
        _ => panic!("expected a reply for {packet}"),
    }
}

#[test]
fn serves_both_processors_in_the_order_of_gdb() {
    let mut session = session();
    let mut handler = Handler::new(GdbConfig::default());
    assert_eq!(reply(&mut handler, &mut session, "qfThreadInfo"), "m1,2");
    for (thread, source) in [("Hg1", SH_MASTER), ("Hg2", SH_SLAVE)] {
        assert_eq!(reply(&mut handler, &mut session, thread), "OK");
        let registers = Probe::registers(&session, source).unwrap();
        let word = |name: &str| {
            let register = registers.iter().find(|register| register.name == name);
            format!("{:08x}", register.unwrap().value)
        };
        let all = reply(&mut handler, &mut session, "g");
        assert_eq!(all.len(), 23 * 8);
        for (index, name) in [(0, "R0"), (15, "R15"), (16, "PC"), (17, "PR"), (22, "SR")] {
            assert_eq!(all[index * 8..][..8], word(name), "{name}");
        }
        assert_eq!(reply(&mut handler, &mut session, "p10"), word("PC"));
    }
    for (packet, expected) in [
        ("P0=00000001", "E30"),
        ("M26001000,2:1234", "OK"),
        ("m26001000,2", "1234"),
        ("M0,1:00", "E30"),
        ("Z0,100,2", "OK"),
        ("Z0,101,2", "E22"),
        ("Z2,26000000,4", "OK"),
    ] {
        assert_eq!(reply(&mut handler, &mut session, packet), expected);
    }
    assert_eq!(
        handler.take_note(),
        None,
        "a write watch reports everything"
    );
    assert_eq!(reply(&mut handler, &mut session, "Z3,6000000,4"), "OK");
    assert_eq!(handler.take_note(), None, "a read watch does too");
    assert!(
        session
            .rules()
            .iter()
            .all(|(_, rule)| rule.source == SH_SLAVE)
    );
    handler.clear_all(&mut session);
    assert!(session.rules().is_empty());
}

#[test]
fn steps_the_slave() {
    // The slave of the fixture sleeps. This one runs `NOP; BRA back; NOP`.
    let mut firmware = fixture::firmware();
    firmware.slave[8..14].copy_from_slice(&[0, 9, 0xaf, 0xfd, 0, 9]);
    let mut session = session_with(firmware);
    let mut handler = Handler::new(GdbConfig::default());
    assert_eq!(reply(&mut handler, &mut session, "Hc2"), "OK");
    assert!(matches!(
        handler.dispatch(&mut session, b"s"),
        PacketAction::Resume { step: true }
    ));
    let control = RunControl {
        video: true,
        audio: false,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let (mut audio, mut effects) = (Silent, Silent);
    let outcome = session.run_frame(
        control,
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        },
    );
    let RunOutcome::Stopped(reason) = outcome else {
        panic!("the slave did not step");
    };
    assert_eq!(handler.finish_stop(&mut session, &reason), "T05thread:2;");
}
