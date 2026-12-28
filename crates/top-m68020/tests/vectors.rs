// SPDX-License-Identifier: MPL-2.0
//! 68EC020 vector harness (`T-1`, issue #3614).
//!
//! # Overview
//!
//! Parses project-authored `.vec` files and runs every supported group
//! through `top-m68020`. No external GPL-2.0 (`cputester`) or
//! unstated-licence (`SingleStepTests/680x0`) vectors are committed; see
//! `tests/vectors/README.md` for the format and licence decision.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*
//!   (M68020UM/AD Rev. 2).
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*
//!   (M68000PM/AD Rev. 1).
//! - \[3] `docs/research/cd32/README.md` (test-suite licence table, R-9).

#[path = "vectors/format.rs"]
mod format;
#[path = "vectors/runner.rs"]
mod runner;

use format::{Group, parse_vectors};

const CORE_VECTORS: &str = include_str!("vectors/core.vec");
const ARITH_VECTORS: &str = include_str!("vectors/arith.vec");
const BCD_VECTORS: &str = include_str!("vectors/bcd.vec");
const BIT_BF_VECTORS: &str = include_str!("vectors/bit_bf.vec");
const CONTROL_VECTORS: &str = include_str!("vectors/control.vec");
const DATA_MOVE_VECTORS: &str = include_str!("vectors/data_move.vec");
const LOGIC_VECTORS: &str = include_str!("vectors/logic.vec");
const MULDIV_W_VECTORS: &str = include_str!("vectors/muldiv_w.vec");
const MULDIV_L_VECTORS: &str = include_str!("vectors/muldiv_l.vec");

fn core_cases(group: Group) -> Vec<format::VectorCase> {
    let cases = parse_vectors(CORE_VECTORS).expect("core.vec must parse cleanly");
    cases
        .into_iter()
        .filter(|case| case.group == group)
        .collect()
}

#[test]
fn arith_kernel_vectors_pass() {
    let cases = parse_vectors(ARITH_VECTORS).expect("arith.vec must parse cleanly");
    assert!(!cases.is_empty());
    for case in &cases {
        assert_eq!(case.group, Group::Arithmetic);
        runner::run_kernel_case(case);
    }
}

#[test]
fn logic_shift_kernel_vectors_pass() {
    let cases = parse_vectors(LOGIC_VECTORS).expect("logic.vec must parse cleanly");
    assert!(!cases.is_empty());
    for case in &cases {
        assert_eq!(case.group, Group::LogicShift);
        runner::run_kernel_case(case);
    }
}

#[test]
fn data_move_kernel_vectors_pass() {
    let cases = parse_vectors(DATA_MOVE_VECTORS).expect("data_move.vec must parse cleanly");
    assert!(!cases.is_empty());
    for case in &cases {
        assert_eq!(case.group, Group::DataMove);
        runner::run_kernel_case(case);
    }
}

#[test]
fn decode_vectors_pass() {
    let cases = core_cases(Group::Decode);
    assert!(!cases.is_empty());
    for case in &cases {
        runner::run_decode_case(case);
    }
}

#[test]
fn effective_address_vectors_pass() {
    let cases = core_cases(Group::EffectiveAddress);
    assert!(!cases.is_empty());
    for case in &cases {
        runner::run_ea_case(case);
    }
}

#[test]
fn exception_and_reset_vectors_pass() {
    let cases = core_cases(Group::Exception);
    assert!(!cases.is_empty());
    for case in &cases {
        runner::run_exception_case(case);
    }
}

#[test]
fn muldiv_kernel_vectors_pass() {
    let word_cases = core_cases(Group::MulDivWord);
    let long_cases = core_cases(Group::MulDivLong);
    assert!(!word_cases.is_empty());
    assert!(!long_cases.is_empty());
    for case in word_cases.iter().chain(&long_cases) {
        runner::run_kernel_case(case);
    }
}

#[test]
fn muldiv_word_vectors_pass() {
    let cases = parse_vectors(MULDIV_W_VECTORS).expect("muldiv_w.vec must parse cleanly");
    assert!(!cases.is_empty());
    for case in &cases {
        assert_eq!(case.group, Group::MulDivWord);
        runner::run_kernel_case(case);
    }
}

#[test]
fn muldiv_long_vectors_pass() {
    let cases = parse_vectors(MULDIV_L_VECTORS).expect("muldiv_l.vec must parse cleanly");
    assert!(!cases.is_empty());
    for case in &cases {
        assert_eq!(case.group, Group::MulDivLong);
        runner::run_kernel_case(case);
    }
}

#[test]
fn bcd_and_bitfield_kernel_vectors_pass() {
    let bcd_cases = core_cases(Group::Bcd);
    let bf_cases = core_cases(Group::BitField);
    assert!(!bcd_cases.is_empty());
    assert!(!bf_cases.is_empty());
    for case in bcd_cases.iter().chain(&bf_cases) {
        runner::run_kernel_case(case);
    }
}

#[test]
fn bcd_edge_vectors_pass() {
    let cases = parse_vectors(BCD_VECTORS).expect("bcd.vec must parse cleanly");
    assert!(!cases.is_empty());
    for case in &cases {
        assert_eq!(case.group, Group::Bcd);
        runner::run_kernel_case(case);
    }
}

#[test]
fn bit_instruction_vectors_pass() {
    let cases = parse_vectors(BIT_BF_VECTORS).expect("bit_bf.vec must parse cleanly");
    assert!(!cases.is_empty());
    for case in &cases {
        assert_eq!(case.group, Group::BitField);
        runner::run_kernel_case(case);
    }
}

#[test]
fn control_vectors_pass() {
    let cases = parse_vectors(CONTROL_VECTORS).expect("control.vec must parse cleanly");
    assert!(!cases.is_empty());
    for case in &cases {
        assert_eq!(case.group, Group::Control);
        runner::run_control_case(case);
    }
}

#[test]
fn format_parses_all_group_slugs() {
    let slugs = [
        "decode",
        "ea",
        "data-move",
        "arith",
        "logic-shift",
        "muldiv-w",
        "muldiv-l",
        "bit-bf",
        "bcd",
        "control",
        "cas-chk",
        "system",
        "callm-rtm",
        "exception",
        "interrupt",
        "cache",
    ];
    for slug in slugs {
        let group = Group::from_slug(slug).unwrap_or_else(|| panic!("missing slug {slug}"));
        assert_eq!(group.slug(), slug);
    }
    assert_eq!(Group::from_slug("unknown"), None);
}

#[test]
fn format_rejects_malformed_input() {
    assert!(parse_vectors("group decode\n").is_err());
    assert!(parse_vectors("case only_name\n").is_err());
    assert!(parse_vectors("case x\ngroup bogus\n").is_err());
    assert!(parse_vectors("case x\ngroup decode\nport 24\n").is_err());
    assert!(parse_vectors("case x\ngroup decode\ncode 123\n").is_err());
    assert!(parse_vectors("case x\ngroup decode\nunknown_key 1\n").is_err());
    assert!(parse_vectors("case x\ncase y\ngroup decode\n").is_err());
}

#[test]
fn bus_access_log_records_dynamic_port_cycles() {
    let cases = core_cases(Group::EffectiveAddress);
    let case = cases
        .iter()
        .find(|case| case.name == "ea_immediate_long_byte_port")
        .expect("immediate byte-port vector");
    assert_eq!(case.confidence, format::Confidence::Official);
    assert!(case.note.as_deref().is_some());

    let (mut cpu, mut bus) = runner::apply_init(case);
    cpu.start_effective_address(top_m68020::ea::Mode::Immediate, top_m68020::ea::Size::Long);
    let _ = runner::run_until(
        &mut cpu,
        &mut bus,
        256,
        top_m68020::cpu::Cpu::effective_ready,
    );
    let accesses = bus.accesses();
    assert!(!accesses.is_empty());
    assert!(accesses.iter().all(|access| {
        !access.write
            && access.size == 1
            && access.function_code == top_m68020::bus::FC_SUPERVISOR_PROGRAM
            && access.address >= 0x1000
    }));
    assert_eq!(accesses[0].data, 0x1200_0000);
}
