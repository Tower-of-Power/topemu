// SPDX-License-Identifier: MPL-2.0
//! Data-access rules on the sound Z80's `IN` and `OUT` cycles (F-NGP-DBG1f): the port space,
//! the same Post-phase semantics as memory rules, and the checks that keep a port rule off
//! the memory map and a memory rule off the ports.
#[path = "support/ngp_z80.rs"]
mod z80;

use top_host_api::{
    AccessKind, AccessSpace, DebugError, Probe, Rule, RuleAction, RuleSelector, StopDetail,
};
use top_session::{
    NGP_SOUND_Z80, NGP_SOUND_Z80_PORTS, NGP_SOUND_Z80_SPACE, TLCS900H, TLCS900H_SPACE,
};
use z80::{FAR, Sound, reached, session as fixture, stopped, watch, z80_reg};

const OUT_12: u32 = 0x0002;
const IN_34: u32 = 0x0004;
const OUT_FF: u32 = 0x0008;

const PORTS: Sound = &[
    (0x0000, &[0x3e, 0x5a]),       // LD A,5Ah
    (0x0002, &[0xd3, 0x12]),       // OUT (12h),A
    (0x0004, &[0xdb, 0x34]),       // IN A,(34h)
    (0x0006, &[0x3e, 0xa5]),       // LD A,0A5h
    (0x0008, &[0xd3, 0xff]),       // OUT (0FFh),A   (the interrupt acknowledge)
    (0x000a, &[0x3e, 0x77]),       // LD A,77h
    (0x000c, &[0x32, 0x00, 0x0f]), // LD (0F00h),A
    (0x000f, &[0x18, 0xfe]),       // JR $
];

fn ports(first: u64, last: u64, kind: AccessKind, value: Option<u64>) -> Rule {
    watch(NGP_SOUND_Z80_PORTS, first, last, kind, value)
}

#[track_caller]
fn assert_access(
    reason: &top_host_api::StopReason,
    address: u64,
    kind: AccessKind,
    value: u64,
    pc: u32,
) {
    assert_eq!(reason.stops.len(), 1, "{reason:?}");
    let stop = &reason.stops[0];
    assert_eq!(stop.source, NGP_SOUND_Z80);
    let StopDetail::Access {
        space,
        address: seen,
        kind: seen_kind,
        value: seen_value,
        ..
    } = stop.detail
    else {
        panic!("an access stop, got {:?}", stop.detail);
    };
    assert_eq!(space, AccessSpace::Architectural(NGP_SOUND_Z80_PORTS));
    assert_eq!((seen, seen_kind, seen_value), (address, kind, Some(value)));
    // The access is reported after its effect, from the `IN` or `OUT` instruction.
    assert_eq!(stop.location.as_ref().unwrap().pc, pc);
}

#[test]
fn the_port_space_is_listed_and_holds_no_storage() {
    let session = fixture(PORTS);
    assert!(
        session
            .address_spaces()
            .contains(&(NGP_SOUND_Z80_PORTS, "Z80 I/O ports"))
    );
    assert_ne!(NGP_SOUND_Z80_PORTS, NGP_SOUND_Z80_SPACE);
    assert_eq!(session.memory_len(NGP_SOUND_Z80_PORTS), None);
    let mut out = [0];
    assert_eq!(
        session.peek(NGP_SOUND_Z80_PORTS, 0x12, &mut out),
        Err(DebugError::InvalidTarget)
    );
}

#[test]
fn an_out_rule_stops_after_the_cycle_on_the_port_number_with_the_byte_sent() {
    let mut session = fixture(PORTS);
    let id = session
        .set_rule(ports(0x12, 0x12, AccessKind::Write, None))
        .unwrap();
    let reason = stopped(session.run_until(FAR));
    assert_eq!(reason.stops[0].rule_id, id);
    // The port is the low address byte. The accumulator, which `OUT (n),A` puts on the high
    // byte, is the byte sent.
    assert_access(&reason, 0x12, AccessKind::Write, 0x5a, OUT_12);
    assert_eq!(z80_reg(&session, "A"), 0x5a);
    // Resuming runs past it, as a memory rule does.
    reached(&session.run_until(FAR));
    assert_eq!(z80::z80_byte(&session, 0xf00), 0x77);
}

#[test]
fn an_in_rule_sees_the_byte_read_and_the_acknowledge_out_is_a_port_cycle_too() {
    let mut session = fixture(PORTS);
    session
        .set_rule(ports(0x34, 0x34, AccessKind::Read, Some(0)))
        .unwrap();
    // The board answers a port read with zero.
    assert_access(
        &stopped(session.run_until(FAR)),
        0x34,
        AccessKind::Read,
        0,
        IN_34,
    );

    let mut session = fixture(PORTS);
    session
        .set_rule(ports(0xff, 0xff, AccessKind::Write, Some(0xa5)))
        .unwrap();
    assert_access(
        &stopped(session.run_until(FAR)),
        0xff,
        AccessKind::Write,
        0xa5,
        OUT_FF,
    );
}

#[test]
fn a_range_rule_stops_on_each_port_cycle_in_turn() {
    let mut session = fixture(PORTS);
    session
        .set_rule(ports(0x00, 0xff, AccessKind::Write, None))
        .unwrap();
    assert_access(
        &stopped(session.run_until(FAR)),
        0x12,
        AccessKind::Write,
        0x5a,
        OUT_12,
    );
    assert_access(
        &stopped(session.run_until(FAR)),
        0xff,
        AccessKind::Write,
        0xa5,
        OUT_FF,
    );
    reached(&session.run_until(FAR));
}

#[test]
fn rules_that_do_not_name_the_cycle_never_fire_on_it() {
    for rule in [
        // A port that is not used, a kind that is not used and a value that is not sent.
        ports(0x13, 0x33, AccessKind::Write, None),
        ports(0x12, 0x12, AccessKind::Read, None),
        ports(0x12, 0x12, AccessKind::Write, Some(0x5b)),
        // The memory write of the same byte is not a port cycle.
        ports(0x00, 0xff, AccessKind::Write, Some(0x77)),
        // And the port cycles are not memory cycles: neither the port number nor the 16-bit
        // address the cycle drives, with the accumulator on its high byte.
        watch(NGP_SOUND_Z80_SPACE, 0x12, 0x12, AccessKind::Write, None),
        watch(NGP_SOUND_Z80_SPACE, 0x5a12, 0x5a12, AccessKind::Write, None),
        watch(NGP_SOUND_Z80_SPACE, 0x34, 0x34, AccessKind::Read, None),
        watch(NGP_SOUND_Z80_SPACE, 0xff, 0xff, AccessKind::Write, None),
    ] {
        let mut session = fixture(PORTS);
        session.set_rule(rule.clone()).unwrap();
        let run = session.run_until(FAR);
        reached(&run);
    }
}

#[test]
fn port_rules_are_checked_when_they_are_installed() {
    let mut session = fixture(PORTS);
    // The ports are eight bits wide, the Z80 has one byte lane, and a value is a byte.
    assert_eq!(
        session.set_rule(ports(0, 0x100, AccessKind::Write, None)),
        Err(DebugError::InvalidTarget)
    );
    let mut two_lanes = ports(0, 0xff, AccessKind::Write, None);
    if let RuleSelector::Access { lanes, .. } = &mut two_lanes.selector {
        *lanes = 2;
    }
    assert_eq!(session.set_rule(two_lanes), Err(DebugError::InvalidTarget));
    assert_eq!(
        session.set_rule(ports(0, 0xff, AccessKind::Write, Some(0x100))),
        Err(DebugError::InvalidTarget)
    );
    // A port is read or written, never executed, and the main CPU has no ports.
    assert_eq!(
        session.set_rule(ports(0, 0xff, AccessKind::Execute, None)),
        Err(DebugError::InvalidTarget)
    );
    let main = Rule {
        source: TLCS900H,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(NGP_SOUND_Z80_PORTS),
            addresses: 0..=0xff,
            kind: AccessKind::Write,
            lanes: 0,
            phase: top_host_api::AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    };
    assert_eq!(session.set_rule(main), Err(DebugError::InvalidTarget));
    // The Z80's own rule on the main CPU's map is still refused too.
    let mut wrong = ports(0, 0xff, AccessKind::Write, None);
    if let RuleSelector::Access { space, .. } = &mut wrong.selector {
        *space = AccessSpace::Architectural(TLCS900H_SPACE);
    }
    assert_eq!(session.set_rule(wrong), Err(DebugError::InvalidTarget));
    assert!(session.rules().is_empty());
}

#[test]
fn replacing_a_port_rule_keeps_one_rule_and_a_cleared_one_stops_nothing() {
    let mut session = fixture(PORTS);
    let id = session
        .set_rule(ports(0x12, 0x12, AccessKind::Write, None))
        .unwrap();
    let id = session
        .replace_rule(id, ports(0xff, 0xff, AccessKind::Write, None))
        .unwrap();
    assert_eq!(session.rules().len(), 1);
    assert_access(
        &stopped(session.run_until(FAR)),
        0xff,
        AccessKind::Write,
        0xa5,
        OUT_FF,
    );
    session.clear_rule(id).unwrap();
    assert!(!session.armed());
    reached(&session.run_until(FAR));
}
