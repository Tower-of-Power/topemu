// SPDX-License-Identifier: MPL-2.0
//! Jaguar debugger commands over an authored DSP program uploaded by the 68000.

use core::num::NonZeroU64;
use top_core::jag::Firmware;
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AudioSink, CoreSession, Effect, EffectSink,
    ExecutionPhase, FrameOutputs, LastWriter, PcmBatch, Probe, Rule, RuleAction, RuleSelector,
    RunControl, RunOutcome, StepUnit, StopDetail, VideoOut, WriterOrigin,
};
use top_session::jag::{DSP, DSP_SPACE, JagSession};

const START: u32 = 0xf1_b000;
const DRAM_WORD: u64 = 0x1008;

fn session() -> JagSession {
    let dsp = [
        53 << 10 | 2 << 5,     // JR +2
        35 << 10 | 7 << 5 | 2, // MOVEQ #7,R2 (delay slot)
        57 << 10,              // NOP (skipped)
        48 << 10 | 2,          // MIRROR R2 (DSP opcode)
        38 << 10 | 1,
        0x1234,
        0, // MOVEI #$1234,R1
        38 << 10,
        0xa148,
        0x00f1,       // MOVEI #LTXD,R0
        47 << 10 | 1, // STORE R1,(R0)
        38 << 10,
        0x1008,
        0,                  // MOVEI #$1008,R0
        47 << 10 | 1,       // STORE R1,(R0)
        53 << 10 | 31 << 5, // JR to itself
        57 << 10,           // NOP
    ];
    let mut rom = vec![0; 0x100];
    rom[..4].copy_from_slice(&0x0020_0000u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x00e0_0100u32.to_be_bytes());
    let mut write_word = |address: u32, word: u16| {
        // MOVE.W #word,(abs.l)
        rom.extend(0x33fcu16.to_be_bytes());
        rom.extend(word.to_be_bytes());
        rom.extend(address.to_be_bytes());
    };
    write_word(0xf0_0000, 0x0019); // ROMHI
    write_word(0xf0_0002, 0x100c); // 64-bit DRAM, big endian
    write_word(0xf0_0028, 1); // enable Tom video timing
    write_word(0xf1_a156, 0x15); // internal serial, every word
    for (offset, word) in (0..).zip(dsp) {
        write_word(START + 2 * offset, word);
    }
    write_word(0xf1_a110, 0x00f1);
    write_word(0xf1_a112, 0xb000);
    write_word(0xf1_a114, 0);
    write_word(0xf1_a116, 1); // GO
    rom.extend([0x60, 0xfe]); // BRA.S to itself
    JagSession::boot(
        Firmware::synthetic(&rom),
        None,
        0,
        NonZeroU64::MIN,
        "Jaguar",
        &Default::default(),
    )
    .unwrap()
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Pcm(Vec<(u64, [i16; 2])>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.0
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

struct Effects;

impl EffectSink for Effects {
    fn stage(&mut self, _: Effect) {}
}

fn run(session: &mut JagSession, pcm: &mut Pcm) -> RunOutcome {
    session.run_frame(
        RunControl {
            video: false,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: pcm,
            effects: &mut Effects,
        },
    )
}

#[test]
fn dsp_breakpoint_and_both_step_units() {
    for (unit, expected) in [
        (StepUnit::Instruction { master: DSP }, 0),
        (StepUnit::BranchAndDelaySlot { master: DSP }, 7),
    ] {
        let mut session = session();
        let bp = session
            .set_rule(Rule {
                source: DSP,
                selector: RuleSelector::Instruction { pc: START },
            })
            .unwrap();
        let mut pcm = Pcm::default();
        let RunOutcome::Stopped(stop) = run(&mut session, &mut pcm) else {
            panic!("DSP breakpoint did not stop");
        };
        assert_eq!(stop.stops[0].detail, StopDetail::Instruction { pc: START });
        assert_eq!(stop.stops[0].rule_id, bp);
        assert!(stop.stops[0].pending);
        assert!(session.steps_branch_delay_slot(DSP));
        assert!(
            session.listing(DSP, START + 6, 1).unwrap()[0]
                .text
                .contains("MIRROR")
        );
        let id = session.step(unit).unwrap();
        let RunOutcome::Stopped(stop) = run(&mut session, &mut pcm) else {
            panic!("DSP step did not stop");
        };
        assert_eq!(stop.stops[0].rule_id, id);
        assert_eq!(stop.stops[0].detail, StopDetail::Step(unit));
        let regs = session.registers(DSP).unwrap();
        let register = |name| regs.iter().find(|r| r.name == name).unwrap();
        assert_eq!(register("B0:R2").value, expected);
        assert_eq!(register("B1:R2").value, 0);
        assert_eq!(register("ACC").bits, 40);
        assert_eq!(register("DIVCTRL").value, 0);
    }
}

#[test]
fn dsp_watch_writer_profile_and_load_leave_pcm_identical() {
    let mut reference = session();
    let mut observed = session();
    let mut expected = Pcm::default();
    let mut actual = Pcm::default();
    observed.set_profiler(true).unwrap();
    observed.set_jag_load(true).unwrap();
    observed.set_last_writer_tracking(true).unwrap();
    let watch = observed
        .set_rule(Rule {
            source: DSP,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(DSP_SPACE),
                addresses: DRAM_WORD..=DRAM_WORD,
                kind: AccessKind::Write,
                lanes: 0,
                phase: AccessPhase::Post,
                value: Some(0x1234),
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    let RunOutcome::Stopped(stop) = run(&mut observed, &mut actual) else {
        panic!("DSP write watch did not stop");
    };
    assert_eq!(stop.stops[0].rule_id, watch);
    assert!(!stop.stops[0].pending);
    let LastWriter::Covered { write, .. } = observed.last_writer(DSP_SPACE, DRAM_WORD).unwrap()
    else {
        panic!("missing DSP write attribution");
    };
    assert_eq!(write.source, DSP);
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: START + 28 });
    observed.clear_rule(watch).unwrap();
    assert_eq!(run(&mut observed, &mut actual), RunOutcome::FrameDone);
    assert_eq!(run(&mut reference, &mut expected), RunOutcome::FrameDone);
    assert_eq!(reference.cut(), observed.cut());
    assert!(expected.0.iter().any(|&(_, frame)| frame != [0; 2]));
    assert_eq!(actual, expected);

    let profiles = observed.profiler_view().unwrap();
    let dsp = profiles.cpu(DSP).unwrap();
    assert!(dsp.pcs.iter().any(|row| row.address.pc == START + 6));
    assert!(dsp.total.ticks > 0);
    let load = observed.jag_load_view().unwrap();
    assert!(load.dsp.busy > 0 && load.m68k.busy > 0);
    // The serial store is local. The DRAM store crosses the main bus.
    assert!(load.dsp.transfers >= 1);
    assert!(
        load.m68k.busy
            + load.gpu.busy
            + load.dsp.busy
            + load.object_processor.busy
            + load.blitter.busy
            <= load.end.edge - load.start.edge
    );
}
