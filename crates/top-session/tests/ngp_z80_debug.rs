// SPDX-License-Identifier: MPL-2.0
//! The sound Z80 as a second source of the Pocket debugger facet: rules, steps, conditions,
//! call history, trace and last-writer tracking, over a project-authored program. The main
//! CPU loads the Z80 program into the shared RAM and starts the Z80.
use core::num::{NonZeroU32, NonZeroU64};
use top_core::{
    System, Time,
    ngp::{BIOS_LEN, Model, NgpExt},
    observe::StackFlow,
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, DebugError, LastWriter, Probe, Rule, RuleAction,
    RuleOptions, RuleSelector, RuleTrigger, StepUnit, StopDetail, StopReason, TraceConfig,
    TraceCpuMask, TraceRegisters, WriterOrigin,
};
use top_session::{
    NGP_SHARED_RAM, NGP_SOUND_Z80, NGP_SOUND_Z80_SPACE, NgpDebugSession, NgpRun, TLCS900H,
    TLCS900H_SPACE,
};

const START: u32 = 0xff_0000;
const FAR: Time = Time::ngp(1 << 21);

// Z80 addresses of the project-authored sound program.
const Z80_START: u32 = 0x0000;
const LOAD_A: u32 = 0x0003;
const STORE_55: u32 = 0x0005;
const CALL: u32 = 0x0008;
const AFTER_CALL: u32 = 0x000b;
const SUB: u32 = 0x0014;
const SUB_STORE: u32 = 0x0016;
const SUB_RET: u32 = 0x0019;
const IDLE: u32 = 0x0010;

const SOUND: &[(u16, &[u8])] = &[
    (0x0000, &[0x31, 0x00, 0x10]), // LD SP,1000h
    (0x0003, &[0x3e, 0x55]),       // LD A,55h
    (0x0005, &[0x32, 0x00, 0x0f]), // LD (0F00h),A
    (0x0008, &[0xcd, 0x14, 0x00]), // CALL 0014h
    (0x000b, &[0x3e, 0x77]),       // LD A,77h
    (0x000d, &[0x32, 0x02, 0x0f]), // LD (0F02h),A
    (0x0010, &[0x18, 0xfe]),       // JR $
    (0x0014, &[0x3e, 0x66]),       // LD A,66h
    (0x0016, &[0x32, 0x01, 0x0f]), // LD (0F01h),A
    (0x0019, &[0xc9]),             // RET
];

/// The main program: stack, watchdog off, the Z80 program byte by byte into the shared RAM,
/// then the run gate (`$55` to `$B9`) and a loop.
fn main_program() -> Vec<u8> {
    let mut code = vec![
        0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
        0xf1, 0x6e, 0x00, 0x00, 0x04, // LD (006Eh),#04h  (WDMOD: watchdog off)
        0xf1, 0x6f, 0x00, 0x00, 0xb1, // LD (006Fh),#B1h  (WDCR: disable code)
    ];
    for &(base, bytes) in SOUND {
        for (offset, &byte) in (0..).zip(bytes) {
            let address = 0x7000 + base + offset;
            // LD (nn),#imm8
            code.extend_from_slice(&[0xf1, address.to_le_bytes()[0], address.to_le_bytes()[1]]);
            code.extend_from_slice(&[0x00, byte]);
        }
    }
    code.extend_from_slice(&[0xf1, 0xb9, 0x00, 0x00, 0x55]); // LD (00B9h),#55h
    // Multi-byte work that runs while the Z80 does, so the two instruction streams interleave.
    for n in 0..16 {
        code.extend_from_slice(&[0xf1, n, 0x40, 0x00, 0xa0 + n]); // LD (40nnh),#imm8
    }
    code.extend_from_slice(&[0x68, 0xfe]); // JR T,$
    code
}

fn fixture() -> NgpDebugSession {
    let main = main_program();
    let mut bios = vec![0; BIOS_LEN];
    bios[..main.len()].copy_from_slice(&main);
    bios[0xff00..0xff04].copy_from_slice(&START.to_le_bytes());
    let mut cart = vec![0; 0x8_0000];
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU DEBUG");
    NgpDebugSession::new(
        System::ngp_testboot(Model::Ngpc, bios.into(), cart.into(), NonZeroU64::MIN).unwrap(),
    )
}

fn breakpoint(pc: u32) -> Rule {
    Rule {
        source: NGP_SOUND_Z80,
        selector: RuleSelector::Instruction { pc },
    }
}

fn watch(first: u64, last: u64, kind: AccessKind, value: Option<u64>) -> Rule {
    Rule {
        source: NGP_SOUND_Z80,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(NGP_SOUND_Z80_SPACE),
            addresses: first..=last,
            kind,
            lanes: 1,
            phase: AccessPhase::Post,
            value,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

fn conditional(pc: u32, condition: &str) -> Rule {
    Rule {
        source: NGP_SOUND_Z80,
        selector: RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(pc),
            options: RuleOptions {
                condition: Some(condition.into()),
                action: RuleAction::Stop,
                every: None::<NonZeroU32>,
                once: false,
            },
        },
    }
}

#[track_caller]
fn stopped(run: NgpRun) -> StopReason {
    match run {
        NgpRun::Stopped(reason) => reason,
        other => panic!("expected a stop, got {other:?}"),
    }
}

#[track_caller]
fn stop_pc(reason: &StopReason) -> u32 {
    assert_eq!(reason.stops.len(), 1, "{reason:?}");
    assert_eq!(reason.stops[0].source, NGP_SOUND_Z80);
    reason.stops[0].location.as_ref().unwrap().pc
}

fn z80_byte(session: &NgpDebugSession, address: u64) -> u8 {
    let mut out = [0];
    session
        .peek(NGP_SOUND_Z80_SPACE, address, &mut out)
        .unwrap();
    out[0]
}

fn z80_reg(session: &NgpDebugSession, name: &str) -> u64 {
    session
        .registers(NGP_SOUND_Z80)
        .unwrap()
        .iter()
        .find(|r| r.name == name)
        .unwrap()
        .value
}

/// A session stopped at the first instruction of the sound program.
fn at_start() -> NgpDebugSession {
    let mut session = fixture();
    session.set_rule(breakpoint(Z80_START)).unwrap();
    stopped(session.run_until(FAR));
    session
}

#[test]
fn the_z80_is_a_second_source_with_its_own_map() {
    let session = at_start();
    let cpus = session.cpus();
    assert_eq!(cpus.len(), 2);
    assert_eq!((cpus[0].source, cpus[0].space), (TLCS900H, TLCS900H_SPACE));
    assert_eq!(
        (cpus[1].source, cpus[1].space, cpus[1].address_digits),
        (NGP_SOUND_Z80, NGP_SOUND_Z80_SPACE, 4)
    );
    assert!(session.sources().contains(&(NGP_SOUND_Z80, "Z80")));
    assert!(
        session
            .address_spaces()
            .contains(&(NGP_SOUND_Z80_SPACE, "Z80"))
    );
    assert_eq!(
        session.trace_cpus(),
        TraceCpuMask::TLCS900H.union(TraceCpuMask::Z80)
    );

    // The program the main CPU loaded is what the Z80 sees.
    assert_eq!(z80_byte(&session, 0), 0x31);
    assert_eq!(z80_byte(&session, 0x19), 0xc9);
    let mut out = [0; 2];
    // A device address is unavailable, never a made-up value, and the map ends at 64 KiB.
    assert_eq!(
        session.peek(NGP_SOUND_Z80_SPACE, 0x4000, &mut out),
        Err(DebugError::Unavailable)
    );
    assert_eq!(
        session.peek(NGP_SOUND_Z80_SPACE, 0xffff, &mut out),
        Err(DebugError::InvalidTarget)
    );

    let rows = session.listing(NGP_SOUND_Z80, Z80_START, 6).unwrap();
    assert_eq!(rows[0].bytes, [0x31, 0x00, 0x10]);
    assert!(rows[0].text.starts_with("LD SP"), "{}", rows[0].text);
    assert_eq!(rows[1].pc, LOAD_A);
    assert_eq!(rows[3].pc, CALL);
    assert!(rows[3].text.starts_with("CALL"), "{}", rows[3].text);
    assert_eq!(rows[4].pc, AFTER_CALL);

    // The registers are the Z80's: the PC row names the instruction about to run.
    assert_eq!(z80_reg(&session, "PC"), u64::from(Z80_START));
    assert!(
        session
            .registers(NGP_SOUND_Z80)
            .unwrap()
            .iter()
            .any(|r| r.name == "IFF1")
    );
    let here = session.location(NGP_SOUND_Z80).unwrap();
    assert_eq!(
        (here.pc, here.bytes.as_slice()),
        (Z80_START, &[0x31, 0x00, 0x10][..])
    );
    assert_eq!(
        session.registers(SourceIdOther::BAD),
        Err(DebugError::InvalidTarget)
    );
}

struct SourceIdOther;
impl SourceIdOther {
    const BAD: top_host_api::SourceId = top_host_api::SourceId(99);
}

#[test]
fn an_instruction_rule_stops_before_the_instruction_and_resumes_past_it() {
    let mut session = fixture();
    let id = session.set_rule(breakpoint(SUB)).unwrap();
    assert!(session.armed());
    let reason = stopped(session.run_until(FAR));
    let stop = &reason.stops[0];
    assert_eq!(stop.rule_id, id);
    assert_eq!(stop.source, NGP_SOUND_Z80);
    assert_eq!(stop.detail, StopDetail::Instruction { pc: SUB });
    assert_eq!(stop_pc(&reason), SUB);
    assert!(stop.pending);
    assert_eq!(z80_reg(&session, "PC"), u64::from(SUB));
    // The CALL has run and the sub has not: the return address is on the Z80's stack.
    assert_eq!(z80_reg(&session, "SP"), 0x0ffe);
    assert_eq!(z80_byte(&session, 0x0ffe), AFTER_CALL.to_le_bytes()[0]);
    assert_eq!(z80_byte(&session, 0xf00), 0x55);
    assert_eq!(z80_byte(&session, 0xf01), 0);

    // Resuming runs past the instruction and nothing else stops.
    assert!(matches!(session.run_until(FAR), NgpRun::Reached(_)));
    assert_eq!(z80_byte(&session, 0xf01), 0x66);
    assert_eq!(z80_byte(&session, 0xf02), 0x77);
    // The Z80 spins on its `JR $`.
    assert_eq!(z80_reg(&session, "PC"), u64::from(IDLE));

    // A rule that is not an address of the Z80 map is refused.
    assert_eq!(
        session.set_rule(breakpoint(0x1_0000)),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn steps_into_over_out_and_run_to_follow_the_z80_stack() {
    let into = StepUnit::Instruction {
        master: NGP_SOUND_Z80,
    };
    let over = StepUnit::Over {
        master: NGP_SOUND_Z80,
    };
    let out = StepUnit::Out {
        master: NGP_SOUND_Z80,
    };

    let mut session = fixture();
    session.set_rule(breakpoint(LOAD_A)).unwrap();
    stopped(session.run_until(FAR));
    session.step(into).unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(stop_pc(&reason), STORE_55);
    assert_eq!(reason.stops[0].detail, StopDetail::Step(into));
    assert!(!session.armed() || session.rules().len() == 1);

    // Over a call: stops after it returns, at the stack it left.
    let mut session = fixture();
    session.set_rule(breakpoint(CALL)).unwrap();
    stopped(session.run_until(FAR));
    let sp = z80_reg(&session, "SP");
    session.step(over).unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(stop_pc(&reason), AFTER_CALL);
    assert_eq!(z80_reg(&session, "SP"), sp);
    assert_eq!(z80_byte(&session, 0xf01), 0x66);

    // Into a call lands on its first instruction.
    let mut session = fixture();
    session.set_rule(breakpoint(CALL)).unwrap();
    stopped(session.run_until(FAR));
    session.step(into).unwrap();
    assert_eq!(stop_pc(&stopped(session.run_until(FAR))), SUB);

    // Over a plain instruction is one instruction.
    let mut session = fixture();
    session.set_rule(breakpoint(LOAD_A)).unwrap();
    stopped(session.run_until(FAR));
    session.step(over).unwrap();
    assert_eq!(stop_pc(&stopped(session.run_until(FAR))), STORE_55);

    // Out of the sub: stops after its return.
    let mut session = fixture();
    session.set_rule(breakpoint(SUB)).unwrap();
    stopped(session.run_until(FAR));
    session.step(out).unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(stop_pc(&reason), AFTER_CALL);
    assert_eq!(z80_reg(&session, "SP"), 0x1000);

    // Run to a later address; a step cleared by hand never fires.
    let mut session = fixture();
    session.set_rule(breakpoint(Z80_START)).unwrap();
    stopped(session.run_until(FAR));
    session
        .step(StepUnit::RunTo {
            master: NGP_SOUND_Z80,
            pc: SUB_RET,
        })
        .unwrap();
    assert_eq!(stop_pc(&stopped(session.run_until(FAR))), SUB_RET);
    let id = session
        .step(StepUnit::RunTo {
            master: NGP_SOUND_Z80,
            pc: IDLE,
        })
        .unwrap();
    session.clear_rule(id).unwrap();
    assert!(matches!(session.run_until(FAR), NgpRun::Reached(_)));
    assert_eq!(
        session.step(StepUnit::RunTo {
            master: NGP_SOUND_Z80,
            pc: 0x1_0000
        }),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.step(StepUnit::Line), Err(DebugError::Unsupported));
}

#[test]
fn a_data_rule_on_shared_ram_fires_on_a_z80_write_and_only_on_it() {
    let mut session = fixture();
    let id = session
        .set_rule(watch(0xf00, 0xf00, AccessKind::Write, None))
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    let stop = &reason.stops[0];
    assert_eq!((stop.rule_id, stop.source), (id, NGP_SOUND_Z80));
    let StopDetail::Access {
        space,
        address,
        kind,
        value,
        ..
    } = stop.detail
    else {
        panic!("an access stop, got {:?}", stop.detail);
    };
    assert_eq!(space, AccessSpace::Architectural(NGP_SOUND_Z80_SPACE));
    assert_eq!(
        (address, kind, value),
        (0xf00, AccessKind::Write, Some(0x55))
    );
    // The access is reported after its effect, from the store instruction.
    assert_eq!(stop.location.as_ref().unwrap().pc, STORE_55);
    assert_eq!(z80_byte(&session, 0xf00), 0x55);

    // A value filter that does not match never fires, a read rule does not fire on a write.
    for rule in [
        watch(0xf01, 0xf01, AccessKind::Write, Some(0x99)),
        watch(0xf00, 0xf02, AccessKind::Read, None),
    ] {
        let mut session = fixture();
        session.set_rule(rule).unwrap();
        assert!(matches!(session.run_until(FAR), NgpRun::Reached(_)));
    }
    let mut session = fixture();
    session
        .set_rule(watch(0xf01, 0xf01, AccessKind::Write, Some(0x66)))
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops[0].location.as_ref().unwrap().pc, SUB_STORE);

    // The main CPU's own rules do not see the Z80: its bus has nothing at this address.
    let mut session = fixture();
    session
        .set_rule(Rule {
            source: TLCS900H,
            selector: RuleSelector::Access {
                space: AccessSpace::Architectural(TLCS900H_SPACE),
                addresses: 0xf00..=0xf02,
                kind: AccessKind::Write,
                lanes: 0,
                phase: AccessPhase::Post,
                value: None,
                status: None,
                action: RuleAction::Stop,
            },
        })
        .unwrap();
    assert!(matches!(session.run_until(FAR), NgpRun::Reached(_)));
    // And a main-CPU breakpoint at a Z80 address is never hit by the Z80.
    let mut session = fixture();
    session
        .set_rule(Rule {
            source: TLCS900H,
            selector: RuleSelector::Instruction { pc: SUB },
        })
        .unwrap();
    let run = session.run_until(FAR);
    assert!(matches!(run, NgpRun::Reached(_)), "{run:?}");

    // Lanes beyond the Z80's one byte lane, a wrong space, and a status filter are refused.
    let mut bad = watch(0, 0xff, AccessKind::Write, None);
    if let RuleSelector::Access { lanes, .. } = &mut bad.selector {
        *lanes = 2;
    }
    assert_eq!(session.set_rule(bad), Err(DebugError::InvalidTarget));
    let mut bad = watch(0, 0xff, AccessKind::Write, None);
    if let RuleSelector::Access { space, .. } = &mut bad.selector {
        *space = AccessSpace::Architectural(TLCS900H_SPACE);
    }
    assert_eq!(session.set_rule(bad), Err(DebugError::InvalidTarget));
    assert_eq!(
        session.set_rule(watch(0, 0x1_0000, AccessKind::Write, None)),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn conditions_read_the_z80_registers_at_the_start_of_the_instruction() {
    // The store in the sub runs with A = 66h.
    let mut session = fixture();
    session
        .set_rule(conditional(SUB_STORE, "z80.A == $66 && z80.SP == $0ffe"))
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(stop_pc(&reason), SUB_STORE);
    assert_eq!(reason.stops[0].source, NGP_SOUND_Z80);

    // One that reads memory settles at the stop: the byte below the store is not yet 66h.
    let mut session = fixture();
    session
        .set_rule(conditional(
            SUB_STORE,
            "peek8(z80, $0f01) == 0 && peek16le(z80, z80.SP) == $000b",
        ))
        .unwrap();
    assert_eq!(stop_pc(&stopped(session.run_until(FAR))), SUB_STORE);

    // A false one costs no stop.
    let mut session = fixture();
    let id = session
        .set_rule(conditional(SUB_STORE, "z80.A == $67"))
        .unwrap();
    assert!(matches!(session.run_until(FAR), NgpRun::Reached(_)));
    assert_eq!(session.rule_status(id).unwrap().matches, 0);

    // A register of the other CPU, a TLCS space and a Z80 syntax error are refused.
    for (condition, offset) in [
        ("tlcs.XWA0 == 0", 0),
        ("peek8(tlcs, 0) == 0", 6),
        ("z80.", 0),
    ] {
        assert_eq!(
            session.set_rule(conditional(SUB_STORE, condition)),
            Err(DebugError::InvalidCondition { offset }),
            "{condition}"
        );
    }
    assert_eq!(
        session.set_rule(conditional(0x1_0000, "1")),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn the_call_history_records_the_z80_calls_and_returns() {
    let mut session = fixture();
    session.set_rule(breakpoint(AFTER_CALL)).unwrap();
    stopped(session.run_until(FAR));
    let history = session.call_history(NGP_SOUND_Z80).unwrap();
    assert!(!history.approximate);
    let flows: Vec<_> = history.events.iter().map(|(b, _)| b.flow).collect();
    assert_eq!(flows.len(), 2, "{flows:?}");
    let StackFlow::Call { return_pc, caller } = flows[0] else {
        panic!("a call first, got {:?}", flows[0]);
    };
    assert_eq!((return_pc, caller.sp), (AFTER_CALL, 0x1000));
    assert!(matches!(flows[1], StackFlow::Return { popped } if popped.sp == 0x1000));
    // The main CPU's history is its own and has no Z80 frame in it.
    let main = session.call_history(TLCS900H).unwrap();
    assert!(main.events.iter().all(|(b, _)| b.level.sp != 0x0ffe));
    assert!(session.call_history(top_host_api::SourceId(99)).is_none());
}

/// The edge at which the Z80 first reaches its idle loop.
fn idle_edge() -> u64 {
    let mut session = fixture();
    session.set_rule(breakpoint(IDLE)).unwrap();
    stopped(session.run_until(FAR)).cut.edge
}

#[test]
fn the_z80_trace_interleaves_with_the_main_cpu_without_corrupting_either() {
    let mut config = TraceConfig::for_cpus(TraceCpuMask::Z80);
    config.capture_registers = true;
    let idle = idle_edge();
    let mut session = fixture();
    session.set_trace_logging(Some(config)).unwrap();
    let end = Time::ngp(idle + 40);
    assert!(matches!(session.run_until(end), NgpRun::Reached(cut) if cut == end));
    let view = session.trace_log().unwrap();
    assert!(view.entries.iter().all(|e| e.source == NGP_SOUND_Z80));
    let pcs: Vec<u32> = view.entries.iter().take(10).map(|e| e.pc).collect();
    assert_eq!(
        pcs,
        [0x00, 0x03, 0x05, 0x08, 0x14, 0x16, 0x19, 0x0b, 0x0d, 0x10]
    );
    assert_eq!(view.entries[0].instruction_bytes(), [0x31, 0x00, 0x10]);
    assert_eq!(view.entries[3].instruction_bytes(), [0xcd, 0x14, 0x00]);
    assert_eq!(view.entries[6].instruction_bytes(), [0xc9]);
    // The registers are those before the instruction.
    let Some(TraceRegisters::Z80 { af, sp, .. }) = view.entries[1].registers else {
        panic!("a Z80 register snapshot");
    };
    assert_eq!((af >> 8, sp), (0xff, 0x1000));
    let Some(TraceRegisters::Z80 { af, sp, .. }) = view.entries[5].registers else {
        panic!("a Z80 register snapshot");
    };
    assert_eq!((af >> 8, sp), (0x66, 0x0ffe));

    // Both CPUs at once: every main-CPU entry keeps all its bytes, however the Z80's
    // entries fall between its byte fetches, and the order follows the edges. A split run
    // gives the same log as a straight one.
    let mut both = TraceConfig::for_cpus(TraceCpuMask::TLCS900H.union(TraceCpuMask::Z80));
    both.capacity = 4096;
    let mut straight = fixture();
    let mut split = fixture();
    straight.set_trace_logging(Some(both)).unwrap();
    split.set_trace_logging(Some(both)).unwrap();
    let end = idle + 3000;
    assert!(matches!(
        straight.run_until(Time::ngp(end)),
        NgpRun::Reached(_)
    ));
    for edge in (997..end).step_by(997).chain([end]) {
        assert!(matches!(
            split.run_until(Time::ngp(edge)),
            NgpRun::Reached(_)
        ));
    }
    let view = straight.trace_log().unwrap();
    assert_eq!(view, split.trace_log().unwrap());
    let z80 = view
        .entries
        .iter()
        .filter(|e| e.source == NGP_SOUND_Z80)
        .count();
    let main = view.entries.iter().filter(|e| e.source == TLCS900H).count();
    assert!(z80 >= 10 && main > 30, "{z80} Z80 and {main} main entries");
    let switches = view
        .entries
        .windows(2)
        .filter(|w| w[0].source != w[1].source)
        .count();
    assert!(
        switches >= 6,
        "the two streams barely interleave: {switches}"
    );
    // The newest main-CPU entry may still be waiting for its last byte at the end of the run.
    let newest = view
        .entries
        .iter()
        .rposition(|e| e.source == TLCS900H)
        .unwrap();
    for entry in view.entries[..newest]
        .iter()
        .filter(|e| e.source == TLCS900H)
    {
        let row = &straight.listing(TLCS900H, entry.pc, 1).unwrap()[0];
        assert_eq!(entry.instruction_bytes(), row.bytes, "{:06X}", entry.pc);
    }
    assert!(
        view.entries
            .windows(2)
            .all(|w| w[0].cut.edge <= w[1].cut.edge)
    );
    assert!(view.entries.windows(2).all(|w| w[0].seq < w[1].seq));
    // A mask the facet does not trace is still refused.
    assert_eq!(
        session.set_trace_logging(Some(TraceConfig::for_cpus(TraceCpuMask::M68K))),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn a_z80_write_to_shared_ram_is_the_last_writer_of_that_byte() {
    let mut session = fixture();
    session.set_last_writer_tracking(true).unwrap();
    assert!(matches!(session.run_until(FAR), NgpRun::Reached(_)));
    // The Z80's own map names the shared RAM at its bottom.
    let (space, offset) = session
        .last_writer_storage(NGP_SOUND_Z80_SPACE, 0xf00)
        .unwrap();
    assert_eq!((space, offset), (NGP_SHARED_RAM, 0xf00));
    assert_eq!(
        session.last_writer_storage(NGP_SOUND_Z80_SPACE, 0x1000),
        None
    );
    let LastWriter::Covered { write, .. } = session.last_writer(space, offset).unwrap() else {
        panic!("the store is covered");
    };
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: STORE_55 });
    assert_eq!(write.source, NGP_SOUND_Z80);
    assert_eq!(write.value, 0x55);

    // A byte the main CPU loaded names the main CPU's store instead.
    let LastWriter::Covered { write, .. } =
        session.last_writer(NGP_SHARED_RAM, u64::from(SUB)).unwrap()
    else {
        panic!("the load is covered");
    };
    assert_eq!(write.source, TLCS900H);
    assert_eq!(write.value, 0x3e);
    let LastWriter::Covered { write, .. } = session.last_writer(NGP_SHARED_RAM, 0xf01).unwrap()
    else {
        panic!("covered");
    };
    assert_eq!(write.origin, WriterOrigin::Instruction { pc: SUB_STORE });
    assert_eq!((write.source, write.value), (NGP_SOUND_Z80, 0x66));
}

#[test]
fn a_tick_condition_stops_at_the_edge_of_the_instruction() {
    let mut session = fixture();
    session.set_rule(breakpoint(SUB_STORE)).unwrap();
    let edge = stopped(session.run_until(FAR)).cut.edge;
    // The in-run check of a condition that reads no memory sees the same tick as the cut.
    let mut session = fixture();
    session
        .set_rule(conditional(SUB_STORE, &format!("tick == {edge}")))
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!((stop_pc(&reason), reason.cut.edge), (SUB_STORE, edge));
    let mut session = fixture();
    session
        .set_rule(conditional(SUB_STORE, &format!("tick == {}", edge + 1)))
        .unwrap();
    assert!(matches!(session.run_until(FAR), NgpRun::Reached(_)));
}

#[test]
fn a_stop_on_the_z80_keeps_its_entry_in_the_trace_while_a_main_instruction_is_in_flight() {
    let mut both = TraceConfig::for_cpus(TraceCpuMask::TLCS900H.union(TraceCpuMask::Z80));
    both.capacity = 4096;
    let idle = idle_edge();
    let end = Time::ngp(idle + 3000);
    // Stop the Z80 at each of its instructions in turn, wherever the main CPU stands.
    let mut interleaved = 0;
    for pc in [LOAD_A, STORE_55, CALL, SUB, SUB_STORE, SUB_RET, AFTER_CALL] {
        let mut session = fixture();
        session.set_trace_logging(Some(both)).unwrap();
        let id = session.set_rule(breakpoint(pc)).unwrap();
        stopped(session.run_until(FAR));
        let view = session.trace_log().unwrap();
        let newest = view
            .entries
            .iter()
            .rev()
            .find(|e| e.source == NGP_SOUND_Z80)
            .unwrap();
        assert_eq!(newest.pc, pc, "the stopping instruction is traced");
        if view.entries.last().unwrap().source == NGP_SOUND_Z80
            && view.entries[view.entries.len() - 2].source == TLCS900H
        {
            interleaved += 1;
        }
        session.clear_rule(id).unwrap();
        assert!(matches!(session.run_until(end), NgpRun::Reached(_)));
        let view = session.trace_log().unwrap();
        assert!(view.entries.windows(2).all(|w| w[0].seq < w[1].seq));
        assert!(
            view.entries
                .windows(2)
                .all(|w| w[0].cut.edge <= w[1].cut.edge)
        );
        let newest = view
            .entries
            .iter()
            .rposition(|e| e.source == TLCS900H)
            .unwrap();
        for entry in view.entries[..newest]
            .iter()
            .filter(|e| e.source == TLCS900H)
        {
            let row = &session.listing(TLCS900H, entry.pc, 1).unwrap()[0];
            assert_eq!(entry.instruction_bytes(), row.bytes, "{:06X}", entry.pc);
        }
    }
    assert!(interleaved > 0, "no stop landed after a main-CPU entry");
}

#[test]
fn a_tiny_ring_that_evicts_whole_passes_keeps_the_newest_entries_exact() {
    let both = |capacity| {
        let mut config = TraceConfig::for_cpus(TraceCpuMask::TLCS900H.union(TraceCpuMask::Z80));
        config.capacity = capacity;
        config
    };
    let end = idle_edge() + 3000;
    let mut straight = fixture();
    straight.set_trace_logging(Some(both(4096))).unwrap();
    assert!(matches!(
        straight.run_until(Time::ngp(end)),
        NgpRun::Reached(_)
    ));
    let full = straight.trace_log().unwrap().entries;
    assert!(full.len() > 40, "{} entries", full.len());
    // A pass longer than the ring evicts everything the log held, including a main-CPU entry
    // that is still receiving bytes. Slices of every few edges cut both CPUs' instructions at
    // every byte, and the log still ends with what the straight run ends with.
    for capacity in [1, 2, 3, 5] {
        for step in [13, 211, 997] {
            let mut session = fixture();
            session.set_trace_logging(Some(both(capacity))).unwrap();
            for edge in (step..end)
                .step_by(usize::try_from(step).unwrap())
                .chain([end])
            {
                assert!(
                    matches!(session.run_until(Time::ngp(edge)), NgpRun::Reached(_)),
                    "capacity {capacity}, step {step}, edge {edge}"
                );
            }
            let kept = session.trace_log().unwrap().entries;
            assert_eq!(
                kept.as_slice(),
                &full[full.len() - capacity..],
                "capacity {capacity}, step {step}"
            );
        }
    }
}
