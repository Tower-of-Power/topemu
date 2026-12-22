// SPDX-License-Identifier: MPL-2.0
//! Synthetic packet tests for the PC Engine family target.

use std::{io::ErrorKind, num::NonZeroU64};

use top_core::{
    CdMedia, CdSector, CdTrack,
    pce::{
        PceAccessories, PceProfile,
        cd::{CdBoard, CdBoot, CdUnit, FirmwareRole},
    },
};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PCE_CPU_SOURCE,
    PcmBatch, Probe, Rule, RuleSelector, RunControl, RunOutcome, VideoOut,
};
use top_session::PceSession;

use super::super::{
    GdbConfig, GdbServer, GdbTarget,
    server::{Handler, PacketAction},
};

struct Silent;

impl AudioSink for Silent {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Silent {
    fn stage(&mut self, _: Effect) {}
}

fn card(profile: PceProfile) -> PceSession {
    let mut rom = vec![0; 8192];
    rom[..12].copy_from_slice(&[
        0xa9, 0xf8, // LDA #$F8
        0x53, 0x02, // TAM #$02 (MPR1)
        0xa9, 0x42, // LDA #$42
        0x8d, 0x00, 0x20, // STA $2000
        0x4c, 0x09, 0xe0, // JMP $E009
    ]);
    rom[0x1ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
    PceSession::boot(profile, &rom, NonZeroU64::MIN).unwrap()
}

fn cd() -> PceSession {
    let mut firmware = vec![0; 0x4_0000];
    firmware[0x1ffe..0x2000].copy_from_slice(&0xe000u16.to_le_bytes());
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let sectors = vec![
        CdSector {
            raw: [0; 2352],
            subcode: [0; 96]
        };
        151
    ];
    let disc = CdMedia::new(Box::new([track]), 151)
        .unwrap()
        .with_sectors(sectors.into_boxed_slice())
        .unwrap();
    PceSession::boot_cd(
        PceProfile::default(),
        CdBoot {
            board: CdBoard {
                unit: CdUnit::Duo,
                firmware: FirmwareRole::ArcadeDuo,
            },
            firmware: &firmware,
            discs: Box::new([disc]),
            bram: None,
        },
        PceAccessories::default(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

struct Stub {
    handler: Handler,
    session: PceSession,
}

impl Stub {
    fn new(session: PceSession, allow_writes: bool) -> Self {
        Self {
            handler: Handler::new(GdbConfig { allow_writes }),
            session,
        }
    }

    fn send(&mut self, packet: &str) -> String {
        match self.handler.dispatch(&mut self.session, packet.as_bytes()) {
            PacketAction::Reply(reply) => reply,
            PacketAction::Detach | PacketAction::Kill | PacketAction::StartNoAckMode => {
                "OK".to_owned()
            }
            PacketAction::Resume { .. } => self.run(),
        }
    }

    fn run(&mut self) -> String {
        let control = RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        let (mut audio, mut effects) = (Silent, Silent);
        for _ in 0..4 {
            let outcome = self.session.run_frame(
                control,
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut effects,
                },
            );
            if let RunOutcome::Stopped(reason) = outcome {
                return self.handler.finish_stop(&mut self.session, &reason);
            }
        }
        panic!("no stop")
    }
}

fn assert_read_only_target(session: PceSession) {
    assert!(!session.default_allow_writes());
    let mut stub = Stub::new(session, false);
    assert!(crate::session::RuntimeSession::gdb_target(&mut stub.session).is_some());
    assert_eq!(stub.send("?"), "T05thread:1;");
    let xml = stub.send("qXfer:features:read:target.xml:0,3fff");
    assert!(xml.contains("<architecture>huc6280</architecture>"));
    assert_eq!(xml.matches("<reg ").count(), 15);
    assert_eq!(stub.send("g").len(), 32);
    assert_eq!(stub.send("P0=42"), "E30");
    assert_eq!(stub.send("M2000,1:42"), "E30");
}

#[test]
fn attaches_to_hucard_supergrafx_and_cd() {
    assert_read_only_target(card(PceProfile::default()));
    assert_read_only_target(card(PceProfile::supergrafx()));
    assert_read_only_target(cd());
}

#[test]
fn steps_and_watches_mapped_addresses_and_releases_only_remote_rules() {
    let mut stub = Stub::new(card(PceProfile::default()), false);
    let native_rule = stub
        .session
        .set_rule(Rule {
            source: PCE_CPU_SOURCE,
            selector: RuleSelector::Instruction { pc: 0xe000 },
        })
        .unwrap();
    assert_eq!(stub.send("Z0,10000,1"), "E22");
    assert_eq!(stub.send("Z0,e000,2"), "E22");
    assert_eq!(stub.send("Z0,e000,1"), "OK");
    assert_eq!(stub.send("c"), "T05thread:1;swbreak:;");
    assert_eq!(stub.send("p5"), "00e0");
    assert_eq!(stub.send("s"), "T05thread:1;");
    assert_eq!(stub.send("p5"), "02e0");
    assert_eq!(stub.send("Z2,2000,1"), "OK");
    assert_eq!(stub.send("c"), "T05thread:1;watch:2000;");
    assert_eq!(stub.send("p7"), "f8");
    assert_eq!(stub.send("m2000,1"), "42");
    assert_eq!(stub.send("D"), "OK");
    assert_eq!(stub.session.rules()[0].0, native_rule);
    assert_eq!(stub.session.rules().len(), 1);
}

#[test]
fn register_and_mapped_memory_mutations_are_atomic() {
    let mut stub = Stub::new(card(PceProfile::default()), true);
    assert_eq!(stub.send("Z0,e000,1"), "OK");
    assert!(stub.send("c").contains("swbreak"));
    assert_eq!(stub.send("P7=f8"), "OK");
    assert_eq!(stub.send("M3fff,1:aa"), "OK");
    assert_eq!(stub.send("M3fff,2:bbcc"), "E30");
    assert_eq!(stub.send("m3fff,1"), "aa");
    assert_eq!(stub.send("m10000,1"), "E14");

    let before = stub.send("g");
    let other_speed = if before.ends_with("00") { "01" } else { "00" };
    assert_eq!(
        stub.send(&format!("G77{}{other_speed}", &before[2..30])),
        "E30"
    );
    assert_eq!(stub.send("g"), before);
    assert_eq!(stub.send(&format!("G77{}", &before[2..])), "OK");
    assert_eq!(stub.send("p0"), "77");
    assert_eq!(stub.send("P5=09e0"), "OK");
    assert_eq!(stub.send("p5"), "09e0");
}

#[test]
fn integrity_refuses_packets_and_blocking_attach() {
    let mut stub = Stub::new(card(PceProfile::default()), true);
    assert_eq!(stub.send("Z0,e000,1"), "OK");
    stub.session.set_pce_integrity_mode(true);
    assert!(stub.session.rules().is_empty());
    assert_eq!(stub.send("g"), "E30");
    assert_eq!(stub.send("P0=42"), "E30");

    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    assert_eq!(
        server.serve(&mut stub.session).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(
        GdbServer::bind("0.0.0.0:0".parse().unwrap())
            .err()
            .unwrap()
            .kind(),
        ErrorKind::PermissionDenied
    );
}
