// SPDX-License-Identifier: MPL-2.0
//! The fixture of the sound-Z80 debugger suites: a project-authored main program loads a
//! project-authored sound program into the shared RAM byte by byte, opens the sound gate
//! and loops. Each suite brings its own sound program.
#![allow(dead_code)]
use core::num::NonZeroU64;
use top_core::{
    System, Time,
    ngp::{BIOS_LEN, Model, NgpExt},
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, Probe, RegisterPoke, Rule, RuleAction,
    RuleSelector, StopReason, TraceConfig, TraceCpuMask,
};
use top_session::{NGP_SOUND_Z80, NGP_SOUND_Z80_SPACE, NgpDebugSession, NgpRun};

pub const START: u32 = 0xff_0000;
pub const FAR: Time = Time::ngp(1 << 21);

/// A sound program: bytes at addresses of the Z80's map.
pub type Sound = &'static [(u16, &'static [u8])];

/// The main program: stack, watchdog off, the Z80 program byte by byte into the shared RAM,
/// then the run gate (`$55` to `$B9`) and a loop.
pub fn main_program(sound: Sound) -> Vec<u8> {
    let mut code = vec![
        0x47, 0x00, 0x60, 0x00, 0x00, // LD XSP,6000h
        0xf1, 0x6e, 0x00, 0x00, 0x04, // LD (006Eh),#04h  (WDMOD: watchdog off)
        0xf1, 0x6f, 0x00, 0x00, 0xb1, // LD (006Fh),#B1h  (WDCR: disable code)
    ];
    for &(base, bytes) in sound {
        for (offset, &byte) in (0..).zip(bytes) {
            let address = 0x7000 + base + offset;
            // LD (nn),#imm8
            code.extend_from_slice(&[0xf1, address.to_le_bytes()[0], address.to_le_bytes()[1]]);
            code.extend_from_slice(&[0x00, byte]);
        }
    }
    code.extend_from_slice(&[0xf1, 0xb9, 0x00, 0x00, 0x55]); // LD (00B9h),#55h
    // Work that runs while the Z80 does, so the two instruction streams interleave.
    for n in 0..16 {
        code.extend_from_slice(&[0xf1, n, 0x40, 0x00, 0xa0 + n]); // LD (40nnh),#imm8
    }
    code.extend_from_slice(&[0x68, 0xfe]); // JR T,$
    code
}

pub fn session(sound: Sound) -> NgpDebugSession {
    let main = main_program(sound);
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

pub fn breakpoint(pc: u32) -> Rule {
    Rule {
        source: NGP_SOUND_Z80,
        selector: RuleSelector::Instruction { pc },
    }
}

/// A data-access rule of the Z80 in `space`, which is its memory map or its port space.
pub fn watch(
    space: AddressSpace,
    first: u64,
    last: u64,
    kind: AccessKind,
    value: Option<u64>,
) -> Rule {
    Rule {
        source: NGP_SOUND_Z80,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space),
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

#[track_caller]
pub fn stopped(run: NgpRun) -> StopReason {
    match run {
        NgpRun::Stopped(reason) => reason,
        other => panic!("expected a stop, got {other:?}"),
    }
}

#[track_caller]
pub fn reached(run: &NgpRun) {
    assert!(matches!(run, NgpRun::Reached(_)), "{run:?}");
}

pub fn z80_byte(session: &NgpDebugSession, address: u64) -> u8 {
    let mut out = [0];
    session
        .peek(NGP_SOUND_Z80_SPACE, address, &mut out)
        .unwrap();
    out[0]
}

pub fn z80_reg(session: &NgpDebugSession, name: &str) -> u64 {
    session
        .registers(NGP_SOUND_Z80)
        .unwrap()
        .iter()
        .find(|r| r.name == name)
        .unwrap()
        .value
}

pub fn z80_poke(name: &'static str, value: u64) -> RegisterPoke {
    RegisterPoke {
        master: NGP_SOUND_Z80,
        name,
        value,
    }
}

/// The edges at which the Z80 starts an instruction at `pc`, in order, over a run of `span`
/// edges past the first start. A cut at one of them is a candidate for a cut at which the Z80
/// stands between instructions, which a poke that changes nothing confirms.
pub fn starts_at(sound: Sound, pc: u32, span: u64) -> Vec<u64> {
    let mut probe = session(sound);
    probe
        .set_trace_logging(Some(TraceConfig::for_cpus(TraceCpuMask::Z80)))
        .unwrap();
    probe.set_rule(breakpoint(pc)).unwrap();
    // The stop is cut one edge after the start.
    let first = stopped(probe.run_until(FAR)).cut.edge - 1;
    let id = probe.rules()[0].0;
    probe.clear_rule(id).unwrap();
    reached(&probe.run_until(Time::ngp(first + span)));
    probe
        .trace_log()
        .unwrap()
        .entries
        .iter()
        .filter(|e| e.source == NGP_SOUND_Z80 && e.pc == pc)
        .map(|e| e.cut.edge)
        .collect()
}
