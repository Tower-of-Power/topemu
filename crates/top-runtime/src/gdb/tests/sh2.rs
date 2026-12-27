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

use crate::tests::mars as fixture;

type Session = NativeSession<top_core::S32xPeer>;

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
        .load_s32x_profile::<true>(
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
fn cooperative_cartridge_refuses_gdb_before_attachment() {
    use crate::{RuntimeSession, gdb::GdbTarget};

    let mut fast = MdSettings::default()
        .load_s32x(
            &fixture::cartridge(),
            Format::Raw,
            Box::default(),
            fixture::firmware(),
            std::num::NonZeroU64::MIN,
            None,
        )
        .unwrap();
    assert!(!fast.permits_gdb());
    assert!(fast.gdb_target().is_none());
    assert!(session().permits_gdb());
}

#[test]
fn serves_both_processors_in_the_order_of_gdb() {
    let mut session = session();
    let mut handler = Handler::new(GdbConfig::default());
    assert_eq!(reply(&mut handler, &mut session, "qfThreadInfo"), "m1,2");
    let xml = reply(
        &mut handler,
        &mut session,
        "qXfer:features:read:target.xml:0,1000",
    );
    assert!(xml.contains("<architecture>sh2</architecture>"));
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
    assert_eq!(finish_run(&mut handler, &mut session), "T05thread:2;");
}

fn finish_run(handler: &mut Handler, session: &mut Session) -> String {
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
        panic!("the target did not stop");
    };
    handler.finish_stop(session, &reason)
}

#[test]
fn both_threads_report_breakpoints_and_data_stops() {
    // Loop over an uncached longword store and load on both processors.
    let mut firmware = fixture::firmware();
    for rom in [&mut firmware.master[..], &mut firmware.slave[..]] {
        let code = [
            0xd103_u16, 0xe05a, // $08 MOV.L @($18,PC),R1; MOV #$5a,R0
            0x2102, 0x6212, // $0c MOV.L R0,@R1; MOV.L @R1,R2
            0xaffc, 0x0009, // $10 BRA $0c; NOP
        ];
        for (pair, word) in rom[8..].chunks_exact_mut(2).zip(code) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        rom[0x18..0x1c].copy_from_slice(&0x2600_1000_u32.to_be_bytes());
    }
    let mut session = session_with(firmware);
    let mut handler = Handler::new(GdbConfig::default());
    for thread in [1, 2] {
        for selection in ["Hg", "Hc"] {
            assert_eq!(
                reply(&mut handler, &mut session, &format!("{selection}{thread}")),
                "OK"
            );
        }
        for (rule, stop) in [
            ("0,c,2", "swbreak:;"),
            ("1,e,2", "hwbreak:;"),
            ("2,26001003,1", "watch:26001003;"),
            ("3,26001003,1", "rwatch:26001003;"),
            ("4,26001003,1", "awatch:26001003;"),
        ] {
            assert_eq!(reply(&mut handler, &mut session, &format!("Z{rule}")), "OK");
            assert!(matches!(
                handler.dispatch(&mut session, b"c"),
                PacketAction::Resume { step: false }
            ));
            assert_eq!(
                finish_run(&mut handler, &mut session),
                format!("T05thread:{thread};{stop}")
            );
            assert_eq!(reply(&mut handler, &mut session, &format!("z{rule}")), "OK");
            assert!(session.rules().is_empty());
        }
        assert!(matches!(
            handler.dispatch(&mut session, b"s"),
            PacketAction::Resume { step: true }
        ));
        assert_eq!(
            finish_run(&mut handler, &mut session),
            format!("T05thread:{thread};")
        );
    }
}
