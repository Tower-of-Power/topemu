// SPDX-License-Identifier: MPL-2.0
//! Synthetic packet tests for the PC-FX V810 target.

use std::num::NonZeroU64;

use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, Probe,
    RunControl, RunOutcome, VideoOut,
};
use top_session::{PcfxBios, PcfxBoot, PcfxSession};

use super::super::{
    GdbConfig,
    server::{Handler, PacketAction},
};

#[path = "../../../../../testroms/pcfx/v810.rs"]
mod fixture;

struct Silent;

impl AudioSink for Silent {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Silent {
    fn stage(&mut self, _: Effect) {}
}

/// `MOVEA 0x1000, r0, r1; MOV 7, r2; ST.W r2, 0[r1]; HALT` behind the reset
/// trampoline.
fn session() -> PcfxSession {
    let mut asm = fixture::Asm::new();
    asm.op32(0x28, 0, 1, 0x1000);
    asm.op16(0x10, 7, 2);
    asm.op32(0x37, 1, 2, 0);
    asm.op16(0x1a, 0, 0);
    let bios = fixture::boot_image(&asm.finish()).into_boxed_slice();
    let boot = PcfxBoot {
        bios: PcfxBios::synthetic(bios).unwrap(),
        fxbmp: false,
        discs: Vec::new(),
        program: None,
    };
    PcfxSession::boot(boot, NonZeroU64::MIN).unwrap()
}

struct Stub {
    handler: Handler,
    session: PcfxSession,
}

impl Stub {
    fn new(allow_writes: bool) -> Self {
        Self {
            handler: Handler::new(GdbConfig { allow_writes }),
            session: session(),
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

#[test]
fn describes_the_lldb_register_order_in_little_endian() {
    let mut stub = Stub::new(true);
    let xml = stub.send("qXfer:features:read:target.xml:0,3fff");
    assert!(xml.contains("<architecture>v810</architecture>"));
    assert_eq!(xml.matches("<reg ").count(), 46);
    let all = stub.send("g");
    assert_eq!(all.len(), 46 * 8);
    // r0, then the reset PC in the last slot.
    assert_eq!(&all[..8], "00000000");
    assert_eq!(&all[45 * 8..], "f0ffffff");
    assert_eq!(stub.send("p2d"), "f0ffffff");
    // sr29..sr31 are not exposed by the probe.
    assert_eq!(&all[42 * 8..45 * 8], "x".repeat(24));
    assert_eq!(stub.send("p2e"), "E22");
}

#[test]
fn breaks_steps_watches_and_detaches() {
    let mut stub = Stub::new(true);
    assert_eq!(stub.send("Z0,fff00001,0"), "E22");
    assert_eq!(stub.send("Z0,fff00000,4"), "E22");
    assert_eq!(stub.send("Z0,fff00000,0"), "OK");
    assert_eq!(stub.send("c"), "T05thread:1;swbreak:;");
    assert_eq!(stub.send("p2d"), "0000f0ff");
    assert_eq!(stub.send("z0,fff00000,0"), "OK");
    assert!(stub.send("s").starts_with("T05thread:1;"));
    assert_eq!(stub.send("p2d"), "0400f0ff");
    assert_eq!(stub.send("p1"), "00100000");
    // A halfword watch inside the stored word reports the watched address.
    assert_eq!(stub.send("Z2,1002,2"), "OK");
    assert_eq!(stub.send("c"), "T05thread:1;watch:1002;");
    assert_eq!(stub.send("Z0,fff00000,0"), "OK");
    assert_eq!(stub.send("D"), "OK");
    assert!(stub.session.rules().is_empty());
}

#[test]
fn memory_and_register_writes_are_atomic() {
    let mut stub = Stub::new(true);
    assert_eq!(stub.send("Z0,fff00000,0"), "OK");
    assert_eq!(stub.send("c"), "T05thread:1;swbreak:;");

    assert_eq!(stub.send("X1000,0:"), "OK");
    assert_eq!(stub.send("M1000,4:01020304"), "OK");
    assert_eq!(stub.send("m1000,4"), "01020304");
    // The whole 32-bit space answers; a read past its end is clamped.
    assert_eq!(stub.send("mffffffff,4").len(), 2);
    assert_eq!(stub.send("Mfff00000,1:00"), "E30");
    let before = stub.send("m1ffffe,4");
    assert_eq!(stub.send("M1ffffe,4:aaaaaaaa"), "E30");
    assert_eq!(stub.send("m1ffffe,4"), before);

    assert_eq!(stub.send("P2=78563412"), "OK");
    assert_eq!(stub.send("p2"), "78563412");
    assert_eq!(stub.send("P2d=01000000"), "E22");
    assert_eq!(stub.send("P24=00000000"), "E30");
    assert_eq!(stub.send("P2a=00000000"), "E30");
    let all = stub.send("g");
    assert_eq!(stub.send(&format!("G{all}")), "OK");
    // A refused register leaves the accepted ones unchanged.
    let mut bad = all.clone();
    bad.replace_range(2 * 8..3 * 8, "00000000");
    bad.replace_range(36 * 8..37 * 8, "01000000");
    assert_eq!(stub.send(&format!("G{bad}")), "E30");
    assert_eq!(stub.send("p2"), "78563412");
    // Zeros echoed for unexposed registers are ignored; other values refuse.
    let mut hidden = all.clone();
    hidden.replace_range(42 * 8..43 * 8, "00000000");
    assert_eq!(stub.send(&format!("G{hidden}")), "OK");
    hidden.replace_range(2 * 8..3 * 8, "00000000");
    hidden.replace_range(42 * 8..43 * 8, "01000000");
    assert_eq!(stub.send(&format!("G{hidden}")), "E30");
    assert_eq!(stub.send("p2"), "78563412");
}

#[test]
fn read_only_refuses_every_mutation() {
    let mut stub = Stub::new(false);
    for packet in [
        "M1000,1:00",
        "X1000,0:",
        "P1=00000000",
        "Gff",
        "cfff00000",
        "sfff00000",
    ] {
        assert_eq!(stub.send(packet), "E30", "{packet}");
    }
}
