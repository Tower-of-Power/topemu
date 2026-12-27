// SPDX-License-Identifier: MPL-2.0
//! Authored instruction streams. Only the test bus folds physical pages.

use super::{Boundary, Bus, Cause, Kind, RESET, Reply, Request, Score7, Site, Width};

#[derive(Clone, Debug, Eq, PartialEq)]
struct Ram {
    words: [u32; 256],
    reads: usize,
    stores: usize,
    wait: usize,
    reject: Option<u32>,
    last: Option<Request>,
}

impl Default for Ram {
    fn default() -> Self {
        Self {
            words: [0; 256],
            reads: 0,
            stores: 0,
            wait: 0,
            reject: None,
            last: None,
        }
    }
}

impl Bus for Ram {
    fn transfer(&mut self, req: Request) -> Reply {
        self.last = Some(req);
        if self.wait != 0 {
            self.wait -= 1;
            return Reply::Wait;
        }
        if self.reject == Some(req.physical()) {
            return Reply::Error;
        }
        let word = &mut self.words[(req.physical() as usize >> 2) & 255];
        if req.kind == Kind::Store {
            self.stores += 1;
            *word = req.merge(*word);
            Reply::Ready(0)
        } else {
            self.reads += 1;
            Reply::Ready(*word)
        }
    }
}

fn long(payload: u32) -> u32 {
    0x8000_8000 | ((payload & !0x7fff) << 1) | (payload & 0x7fff)
}

fn reg(dst: u32, left: u32, right: u32, function: u32) -> u32 {
    long((dst << 20) | (left << 15) | (right << 10) | function)
}

fn step(cpu: &mut Score7, bus: &mut Ram) -> Boundary {
    for _ in 0..64 {
        if let Some(event) = cpu.clock(bus, 0) {
            return event;
        }
    }
    panic!("no retirement at {:?}", cpu.site())
}

fn retire(cpu: &mut Score7, bus: &mut Ram, width: Width) {
    let pc = cpu.registers().pc;
    assert_eq!(
        step(cpu, bus),
        Boundary::Retired(Site {
            pc,
            width: Some(width)
        })
    );
}

fn run(cpu: &mut Score7, word: u32) {
    let mut ram = Ram::default();
    ram.words[(cpu.regs.pc as usize >> 2) & 255] = word;
    retire(cpu, &mut ram, Width::Long);
}

fn exception(event: Boundary, expected: Cause) {
    assert!(
        matches!(event, Boundary::Exception { cause, .. } if cause == expected),
        "{event:?}"
    );
}

#[test]
fn reset_discards_a_held_fetch_and_pending_nmi() {
    let mut cpu = Score7::default();
    let mut bus = Ram {
        wait: 1,
        ..Ram::default()
    };
    assert_eq!(cpu.registers().pc, RESET);
    assert_eq!(cpu.registers().cr[3], RESET);
    assert_eq!(cpu.clock(&mut bus, 63), None);
    assert_eq!(cpu.clock(&mut bus, 63), None);
    assert_eq!(bus.last.unwrap().physical(), 0x1f00_0000);
    cpu.request_nmi();
    cpu.reset();
    assert_eq!(cpu, Score7::default());
}

#[test]
fn compact_halves_and_literal_long_word() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    bus.words[0] = 0x5209_5105; // ldiu! r1,5 then ldiu! r2,9
    bus.words[1] = 0x8061_8811; // add.c r3,r1,r2
    retire(&mut cpu, &mut bus, Width::Compact);
    assert_eq!(&cpu.regs.gpr[1..3], &[5, 0]);
    retire(&mut cpu, &mut bus, Width::Compact);
    retire(&mut cpu, &mut bus, Width::Long);
    assert_eq!(cpu.regs.gpr[3], 14);
    assert_eq!(cpu.regs.pc, RESET + 8);
}

#[test]
fn little_endian_pce_runs_only_the_selected_route_and_rejects_reversed_tags() {
    for first in [false, true] {
        let mut cpu = Score7::default();
        cpu.regs.cr[1] = u32::from(first) << 4;
        let mut bus = Ram::default();
        bus.words[0] = 0xd222_5111;
        bus.words[1] = 0x5222_d111; // literal P31:P15 reading of TRM Table 8-1
        retire(&mut cpu, &mut bus, Width::Parallel(first));
        assert_eq!(&cpu.regs.gpr[1..3], if first { &[17, 0] } else { &[0, 34] });
        assert_eq!(cpu.regs.pc, RESET + 4);
        exception(step(&mut cpu, &mut bus), Cause::Parity);
        assert_eq!(cpu.regs.cr[5], RESET + 4);
        assert_eq!(cpu.regs.cr[6], RESET + 4);
    }
}

#[test]
fn branch_to_second_compact_half_and_misaligned_long() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    bus.words[0] = 0x0000_3007; // jl! +6
    bus.words[1] = 0x5413_54ee;
    bus.words[2] = long(0);
    retire(&mut cpu, &mut bus, Width::Compact);
    assert_eq!((cpu.regs.pc, cpu.regs.gpr[3]), (RESET + 6, RESET + 2));
    retire(&mut cpu, &mut bus, Width::Compact);
    assert_eq!(cpu.regs.gpr[4], 19);
    cpu.regs.pc += 2;
    exception(step(&mut cpu, &mut bus), Cause::Parity);
    assert_eq!(cpu.regs.cr[6], RESET + 10);
}

#[test]
fn register_call_reads_old_link_and_conditional_link_requires_taken_branch() {
    let mut cpu = Score7::default();
    cpu.regs.gpr[3] = RESET + 32;
    run(&mut cpu, reg(0, 3, 15, 9));
    assert_eq!((cpu.regs.pc, cpu.regs.gpr[3]), (RESET + 32, RESET + 4));
    run(&mut cpu, long(0x0800_1009)); // BEQL, Z clear
    assert_eq!((cpu.regs.pc, cpu.regs.gpr[3]), (RESET + 36, RESET + 4));
    run(&mut cpu, long(0x09ff_bffd)); // BL -4
    assert_eq!((cpu.regs.pc, cpu.regs.gpr[3]), (RESET + 32, RESET + 40));
    run(&mut cpu, long(0x0400_0041));
    assert_eq!((cpu.regs.pc, cpu.regs.gpr[3]), (0x9e00_0040, RESET + 36));
}

#[test]
fn count_branch_decrements_only_when_taken() {
    let mut cpu = Score7::default();
    cpu.regs.gpr[4] = 2;
    run(&mut cpu, reg(0, 4, 0, 0x52));
    let mut bus = Ram::default();
    bus.words[1] = 0x4eff_0e05; // TCNZ!, BCNZ! -2
    for count in [2, 1, 0] {
        retire(&mut cpu, &mut bus, Width::Compact);
        assert_eq!(cpu.regs.sr[0], count);
        assert_eq!(cpu.regs.cr[1] & 16 != 0, count != 0);
        retire(&mut cpu, &mut bus, Width::Compact);
    }
    assert_eq!((cpu.regs.pc, cpu.regs.sr[0]), (RESET + 8, 0));
}

#[test]
fn carry_borrow_overflow_and_compare_select_t() {
    let mut cpu = Score7::default();
    cpu.regs.gpr[1] = 0x7fff_ffff;
    cpu.regs.gpr[2] = 1;
    run(&mut cpu, reg(0, 1, 2, 0x11));
    assert_eq!((cpu.regs.gpr[0], cpu.regs.cr[1]), (0x8000_0000, 9));
    run(&mut cpu, reg(4, 0, 2, 0x15));
    assert_eq!((cpu.regs.gpr[4], cpu.regs.cr[1]), (0x7fff_ffff, 3));
    run(&mut cpu, reg(0, 4, 1, 0x19));
    assert_eq!(cpu.regs.cr[1], 0x16);
    run(&mut cpu, reg(5, 1, 1, 0x13));
    assert_eq!((cpu.regs.gpr[5], cpu.regs.cr[1]), (u32::MAX, 0x19));
    run(&mut cpu, reg(6, 2, 2, 0x17));
    assert_eq!((cpu.regs.gpr[6], cpu.regs.cr[1]), (u32::MAX, 0x18));
    run(&mut cpu, reg(1, 2, 4, 0x19));
    assert_eq!(cpu.regs.cr[1], 0x18);
    run(&mut cpu, reg(4, 2, 2, 0x10));
    assert_eq!(cpu.regs.cr[1], 0x18);
}

#[test]
fn all_condition_pairs_and_signed_overflow() {
    let mut cpu = Score7::default();
    for flags in 0..16 {
        cpu.regs.cr[1] = flags;
        for code in (0..14).step_by(2) {
            assert_ne!(cpu.regs.condition(code), cpu.regs.condition(code + 1));
        }
    }
    cpu.regs.cr[1] = 9;
    assert!(cpu.regs.condition(6));
    assert!(cpu.regs.condition(8));
    assert!(!cpu.regs.condition(2));
    assert!(cpu.regs.condition(12));
}

#[test]
fn immediate_sign_extension_and_logic_preserve_unaffected_flags() {
    let mut cpu = Score7::default();
    cpu.regs.cr[1] = 0x13;
    run(&mut cpu, long(0x020d_fffe));
    assert_eq!(cpu.regs.gpr[0], u32::MAX);
    run(&mut cpu, long(0x0a1d_0000));
    run(&mut cpu, long(0x021a_00fe));
    assert_eq!(cpu.regs.gpr[1], 0x8000_007f);
    run(&mut cpu, long(0x1820_80ff));
    assert_eq!((cpu.regs.gpr[2], cpu.regs.cr[1]), (127, 0x13));
    run(&mut cpu, long(0x1031_7ffe));
    assert_eq!(cpu.regs.gpr[3], 126);
    run(&mut cpu, reg(2, 0, 0, 0x59));
    assert_eq!((cpu.regs.gpr[2], cpu.regs.cr[1]), (u32::MAX, 0x1b));
}

#[test]
fn bit_flags_use_prior_bit_and_rotates_preserve_zero() {
    let mut cpu = Score7::default();
    cpu.regs.gpr[1] = 8;
    run(&mut cpu, reg(2, 1, 31, 0x2b));
    assert_eq!((cpu.regs.gpr[2], cpu.regs.cr[1]), (0x8000_0008, 12));
    run(&mut cpu, reg(2, 2, 1, 0x7f));
    assert_eq!((cpu.regs.gpr[2], cpu.regs.cr[1]), (16, 6));
    run(&mut cpu, reg(3, 2, 1, 0x7b));
    assert_eq!(cpu.regs.gpr[3], 0x8000_0008);
    run(&mut cpu, reg(4, 3, 31, 0x77));
    assert_eq!(cpu.regs.gpr[4], u32::MAX);
    cpu.regs.gpr[5] = 32;
    run(&mut cpu, reg(6, 4, 5, 0x31));
    assert_eq!(cpu.regs.gpr[6], u32::MAX);
}

#[test]
fn signed_unsigned_engine_and_zero_divisor() {
    let mut cpu = Score7::default();
    cpu.regs.gpr[1] = 0xffff_fff9;
    cpu.regs.gpr[2] = 3;
    run(&mut cpu, reg(0, 1, 2, 0x40));
    run(&mut cpu, reg(4, 5, 3, 0x48));
    assert_eq!(&cpu.regs.gpr[4..6], &[u32::MAX, 0xffff_ffeb]);
    run(&mut cpu, reg(0, 1, 2, 0x44));
    assert_eq!((cpu.regs.ceh, cpu.regs.cel), (u32::MAX, 0xffff_fffe));
    run(&mut cpu, reg(0, 1, 2, 0x42));
    assert_eq!((cpu.regs.ceh, cpu.regs.cel), (2, 0xffff_ffeb));
    run(&mut cpu, reg(0, 2, 1, 0x46));
    assert_eq!((cpu.regs.ceh, cpu.regs.cel), (3, 0));
    let mut bus = Ram::default();
    bus.words[5] = reg(0, 2, 0, 0x44);
    exception(step(&mut cpu, &mut bus), Cause::Engine);
    assert_eq!((cpu.regs.ceh, cpu.regs.cel), (3, 0));
}

#[test]
fn division_overflow_is_deterministic() {
    let mut cpu = Score7::default();
    cpu.regs.gpr[0] = 0x8000_0000;
    cpu.regs.gpr[1] = u32::MAX;
    run(&mut cpu, reg(0, 0, 1, 0x44));
    assert_eq!((cpu.regs.ceh, cpu.regs.cel), (0, 0x8000_0000));
}

#[test]
fn post_index_and_pre_index_apply_only_at_commit() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    cpu.regs.gpr[1] = 0x8000_0084;
    cpu.regs.gpr[2] = 0xface_cafe;
    bus.words[0] = long(0x0620_ffe4); // SW.B -4
    bus.words[1] = long(0x0e30_8021); // LH.A +4
    while bus.stores == 0 {
        assert_eq!(cpu.clock(&mut bus, 0), None);
    }
    assert_eq!(cpu.regs.gpr[1], 0x8000_0084);
    let mut copy = cpu.clone();
    let mut saved = bus.clone();
    for (chip, ram) in [(&mut cpu, &mut bus), (&mut copy, &mut saved)] {
        retire(chip, ram, Width::Long);
        assert_eq!(chip.regs.gpr[1], 0x8000_0080);
        retire(chip, ram, Width::Long);
        assert_eq!(chip.regs.gpr[1], 0x8000_0084);
        assert_eq!(chip.regs.gpr[3], 0xffff_cafe);
        assert_eq!(ram.stores, 1);
    }
    assert_eq!(cpu, copy);
    assert_eq!(bus, saved);
}

#[test]
fn byte_halfword_sign_and_lane_masks() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    cpu.regs.gpr[1] = 0x8000_0080;
    cpu.regs.gpr[2] = 0x99;
    bus.words[32] = 0x8123_abcd;
    bus.words[..4].copy_from_slice(&[
        long(0x2e20_8001),
        long(0x2630_8001),
        long(0x2c40_8001),
        long(0x2450_8002),
    ]);
    for _ in 0..4 {
        retire(&mut cpu, &mut bus, Width::Long);
    }
    assert_eq!(bus.words[32], 0x8123_99cd);
    assert_eq!(&cpu.regs.gpr[3..6], &[0xffff_ff99, 0x99, 0x8123]);
}

#[test]
fn compact_stack_high_register_and_scaled_bp() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    cpu.regs.gpr[0] = 0x8000_0084;
    cpu.regs.gpr[2] = 0x8000_007c;
    cpu.regs.gpr[17] = 0xaabb_ccdd;
    bus.words[0] = 0x228a_218e;
    bus.words[1] = 0x0000_7308;
    for _ in 0..3 {
        retire(&mut cpu, &mut bus, Width::Compact);
    }
    assert_eq!(cpu.regs.gpr[0], 0x8000_0084);
    assert_eq!(cpu.regs.gpr[18], 0xaabb_ccdd);
    assert_eq!(cpu.regs.gpr[3], 0xaabb_ccdd);
}

#[test]
fn unaligned_combine_stream_round_trips_and_preserves_surrounding_bytes() {
    for lane in 0..4 {
        let mut cpu = Score7::default();
        let mut bus = Ram::default();
        cpu.regs.gpr[1] = 0x8000_0080 + lane;
        cpu.regs.gpr[2] = cpu.regs.gpr[1];
        cpu.regs.gpr[3] = 0x1122_3344;
        cpu.regs.gpr[4] = 0x5566_7788;
        bus.words[32..35].fill(u32::MAX);
        bus.words[..6].copy_from_slice(&[
            reg(3, 1, 0, 0x68),
            reg(4, 1, 0, 0x6a),
            reg(0, 1, 0, 0x6e),
            reg(0, 2, 0, 0x60),
            reg(5, 2, 0, 0x62),
            reg(6, 2, 0, 0x66),
        ]);
        for _ in 0..6 {
            retire(&mut cpu, &mut bus, Width::Long);
        }
        assert_eq!(&cpu.regs.gpr[5..7], &[0x1122_3344, 0x5566_7788]);
        assert_eq!(cpu.regs.gpr[1], 0x8000_008c + lane);
        assert_eq!(cpu.regs.gpr[1], cpu.regs.gpr[2]);
        assert_eq!(bus.stores, if lane == 3 { 2 } else { 3 });
        if lane == 1 {
            assert_eq!(&bus.words[32..35], &[0xffff_1122, 0x3344_5566, 0x7788_ffff]);
        }
    }
}

#[test]
fn misaligned_and_denied_access_preserve_registers_and_issue_no_data_beat() {
    for (opcode, address, cause) in [
        (0x0620_8014, 0x8000_0080, Cause::StoreAddress),
        (0x2020_8001, 0x8000_0080, Cause::LoadAddress),
        (0x2020_8000, 0xff00_0000, Cause::LoadAddress),
    ] {
        let mut cpu = Score7::default();
        let mut bus = Ram::default();
        bus.words[0] = long(opcode);
        cpu.regs.gpr[1] = address;
        let before = cpu.regs.gpr;
        exception(step(&mut cpu, &mut bus), cause);
        assert_eq!(cpu.regs.gpr, before);
        assert_eq!((bus.reads, bus.stores), (1, 0));
        assert_eq!(cpu.regs.cr[5], RESET);
        assert_eq!(
            cpu.regs.cr[6],
            address
                + match opcode & 31 {
                    20 => 2,
                    n => n,
                }
        );
    }
}

#[test]
fn stalled_fetch_replays_one_request_and_distinguishes_slave_error() {
    let mut cpu = Score7::default();
    let mut bus = Ram {
        wait: 3,
        reject: Some(0x1f00_0000),
        ..Ram::default()
    };
    for _ in 0..2 {
        assert_eq!(cpu.clock(&mut bus, 0), None);
    }
    let request = bus.last.unwrap();
    let mut restored = cpu.clone();
    let event = step(&mut restored, &mut bus.clone());
    assert_eq!(event, step(&mut cpu, &mut bus));
    assert_eq!(restored, cpu);
    assert!(matches!(event, Boundary::Exception {
        cause: Cause::FetchBus, beat: Some(beat), posted: None, ..
    } if beat == request));
    assert_eq!(bus.reads, 0);
}

#[test]
fn bus_fault_and_rte_retry_a_pre_indexed_store_once() {
    let mut cpu = Score7::default();
    let mut bus = Ram {
        reject: Some(128),
        ..Ram::default()
    };
    bus.words[0] = long(0x0620_8024);
    bus.words[128] = long(0x0c00_0084);
    cpu.regs.gpr[1] = 0x8000_007c;
    cpu.regs.gpr[2] = 7;
    let event = step(&mut cpu, &mut bus);
    assert!(matches!(
        event,
        Boundary::Exception {
            cause: Cause::DataBus,
            beat: Some(Request {
                address: 0x8000_0080,
                ..
            }),
            ..
        }
    ));
    assert_eq!((cpu.regs.gpr[1], bus.stores), (0x8000_007c, 0));
    bus.reject = None;
    retire(&mut cpu, &mut bus, Width::Long);
    retire(&mut cpu, &mut bus, Width::Long);
    assert_eq!(
        (cpu.regs.gpr[1], bus.stores, bus.words[32]),
        (0x8000_0080, 1, 7)
    );
}

#[test]
fn user_address_and_control_checks_precede_effects() {
    let mut bus = Ram::default();
    let mut cpu = Score7::default();
    cpu.regs.cr[0] = 2;
    exception(step(&mut cpu, &mut bus), Cause::FetchAddress);
    assert_eq!((cpu.regs.cr[6], bus.reads), (RESET, 0));
    cpu.reset();
    cpu.regs.cr[0] = 2;
    cpu.regs.pc = 0;
    bus.words[0] = long(0x0c00_0001);
    exception(step(&mut cpu, &mut bus), Cause::Unusable);
    assert_eq!(cpu.regs.cr[0], 8);
    assert_eq!(cpu.regs.gpr[0], 0);
    cpu.reset();
    cpu.regs.pc = 1;
    exception(step(&mut cpu, &mut bus), Cause::FetchAddress);
    assert_eq!(cpu.regs.cr[6], 1);
}

#[test]
fn masked_irq_between_compacts_and_nested_nmi_restore_both_stacks() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    cpu.regs.cr[0] = (5 << 18) | 1;
    cpu.regs.cr[1] = 0x1d;
    cpu.regs.cr[3] |= 1;
    assert_eq!(cpu.clock(&mut bus, 5), None);
    retire(&mut cpu, &mut bus, Width::Compact);
    exception(cpu.clock(&mut bus, 6).unwrap(), Cause::Interrupt);
    assert_eq!((cpu.regs.pc, cpu.regs.cr[5]), (RESET + 0x260, RESET + 2));
    assert_eq!(cpu.regs.cr[2], (6 << 18) | 0x14);
    cpu.regs.cr[1] |= 7;
    cpu.request_nmi();
    exception(step(&mut cpu, &mut bus), Cause::Nmi);
    assert_eq!(cpu.regs.cr[5], RESET + 0x260);
    assert_eq!(cpu.regs.cr[1], (0x1d << 10) | (7 << 5));
    run(&mut cpu, long(0x0c00_0084));
    assert_eq!(cpu.regs.cr[1] & 31, 7);
    cpu.regs.cr[5] = RESET + 2; // handler restores the one EPC
    run(&mut cpu, long(0x0c00_0084));
    assert_eq!(
        (cpu.regs.pc, cpu.regs.cr[0] & 3, cpu.regs.cr[1] & 31),
        (RESET + 2, 1, 0x1d)
    );
}

#[test]
fn sleep_wakes_on_unmasked_irq_and_software_pending_is_writable() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    cpu.regs.cr[0] = 1;
    run(&mut cpu, long(0x0c00_00c4));
    assert_eq!(cpu.clock(&mut bus, 0), None);
    exception(cpu.clock(&mut bus, 56).unwrap(), Cause::Interrupt);
    assert_eq!(cpu.regs.pc, RESET + 0x2e0);
    assert_eq!(cpu.regs.cr[5], RESET + 4);
    cpu.reset();
    cpu.regs.cr[0] = 1;
    cpu.regs.gpr[2] = u32::MAX;
    run(&mut cpu, long(0x0c21_0000));
    exception(step(&mut cpu, &mut bus), Cause::Software);
    assert_eq!(cpu.regs.cr[2], 0x0003_0013);
}

#[test]
fn faults_distinguish_syscall_trap_reserved_and_compact_mode() {
    for (word, cause, mode) in [
        (long(2), Cause::Syscall, 0),
        (long(0x3c04), Cause::Trap, 0),
        (long(0x3e00_0000), Cause::Reserved, 0),
        (0x1000, Cause::Reserved, 1),
        (0x9000_0000, Cause::Reserved, 3),
    ] {
        let mut cpu = Score7::default();
        let mut bus = Ram::default();
        bus.words[0] = word;
        exception(step(&mut cpu, &mut bus), cause);
        assert_eq!(cpu.regs.cr[5], RESET + mode);
        assert_eq!(cpu.regs.pc, RESET + 0x200);
    }
}

#[test]
fn breakpoint_and_debug_return_do_not_use_epc() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    bus.words[0] = 0x6002;
    assert!(matches!(step(&mut cpu, &mut bus), Boundary::Breakpoint(_)));
    assert_eq!(
        (cpu.regs.pc, cpu.regs.cr[30], cpu.regs.cr[5]),
        (RESET + 0x1fc, RESET + 1, 0)
    );
    run(&mut cpu, long(0x0c00_00a4));
    assert_eq!(cpu.regs.pc, RESET);
}

#[test]
fn same_line_dma_is_stale_until_separate_instruction_and_data_invalidation() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    cpu.regs.gpr[1] = 0xa000_0080;
    bus.words[32] = 0x0000_5301;
    let load = long(0x2020_8000);
    bus.words[0..5].copy_from_slice(&[load, load, long(0x30a0_8000), load, long(0x3020_8000)]);
    retire(&mut cpu, &mut bus, Width::Long);
    cpu.regs.pc = 0xa000_0080;
    retire(&mut cpu, &mut bus, Width::Compact);
    assert_eq!(cpu.regs.gpr[3], 1);
    bus.words[32] = 0x5302;
    cpu.regs.pc = RESET + 4;
    retire(&mut cpu, &mut bus, Width::Long);
    assert_eq!(cpu.regs.gpr[2], 0x5301);
    retire(&mut cpu, &mut bus, Width::Long);
    retire(&mut cpu, &mut bus, Width::Long);
    assert_eq!(cpu.regs.gpr[2], 0x5302);
    cpu.regs.pc = 0xa000_0080;
    retire(&mut cpu, &mut bus, Width::Compact);
    assert_eq!(cpu.regs.gpr[3], 1);
    cpu.regs.pc = RESET + 16;
    retire(&mut cpu, &mut bus, Width::Long);
    cpu.regs.pc = 0xa000_0080;
    retire(&mut cpu, &mut bus, Width::Compact);
    assert_eq!(cpu.regs.gpr[3], 2);
}

#[test]
fn locked_way_survives_two_conflicting_line_fills() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    cpu.regs.gpr[1] = 0xa000_0080;
    bus.words[32] = 33;
    bus.words[..4].copy_from_slice(&[
        long(0x3090_8000),
        long(0x2020_8800),
        long(0x2020_9000),
        long(0x2020_8000),
    ]);
    retire(&mut cpu, &mut bus, Width::Long);
    bus.words[32] = 44;
    for _ in 0..3 {
        retire(&mut cpu, &mut bus, Width::Long);
    }
    assert_eq!((cpu.regs.gpr[2], bus.reads), (33, 16));
}

#[test]
fn failed_fill_is_not_visible_and_can_restart_from_a_partial_checkpoint() {
    let mut cpu = Score7::default();
    let mut bus = Ram {
        reject: Some(0x88),
        ..Ram::default()
    };
    cpu.regs.pc = 0xa000_0080;
    while bus.reads < 2 {
        assert_eq!(cpu.clock(&mut bus, 0), None);
    }
    let mut copy = cpu.clone();
    let mut saved = bus.clone();
    let event = step(&mut cpu, &mut bus);
    assert_eq!(event, step(&mut copy, &mut saved));
    assert!(
        matches!(event, Boundary::Exception { cause: Cause::FetchBus, beat: Some(req), .. } if req.physical() == 0x88)
    );
    bus.reject = None;
    bus.words[32] = 0x5107;
    cpu.regs.pc = 0xa000_0080;
    retire(&mut cpu, &mut bus, Width::Compact);
    assert_eq!((cpu.regs.gpr[1], bus.reads), (7, 6));
}

#[test]
fn four_posted_words_drain_once_in_order_across_waits() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    cpu.regs.gpr[1] = 0xa000_0080;
    cpu.regs.gpr[2] = 77;
    bus.words[0] = long(0x31b0_0000);
    bus.words[1..5].fill(long(0x0e20_8024));
    bus.words[5] = long(0x31a0_0000);
    for _ in 0..5 {
        retire(&mut cpu, &mut bus, Width::Long);
    }
    assert_eq!(bus.stores, 0);
    bus.wait = 3;
    while bus.stores == 0 {
        assert_eq!(cpu.clock(&mut bus, 0), None);
    }
    assert_eq!(&bus.words[32..36], &[77, 0, 0, 0]);
    let mut restored = cpu.clone();
    let mut saved = bus.clone();
    retire(&mut cpu, &mut bus, Width::Long);
    retire(&mut restored, &mut saved, Width::Long);
    assert_eq!(cpu, restored);
    assert_eq!(bus, saved);
    assert_eq!(bus.stores, 4);
    assert_eq!(&bus.words[32..36], &[77; 4]);
}

#[test]
fn imprecise_error_reports_posted_origin() {
    let mut cpu = Score7::default();
    let mut bus = Ram {
        reject: Some(128),
        ..Ram::default()
    };
    cpu.regs.gpr[1] = 0xa000_0080;
    bus.words[..3].copy_from_slice(&[long(0x31b0_0000), long(0x2820_8000), long(0x31a0_0000)]);
    retire(&mut cpu, &mut bus, Width::Long);
    retire(&mut cpu, &mut bus, Width::Long);
    assert!(matches!(step(&mut cpu, &mut bus), Boundary::Exception {
        cause: Cause::DataBus, posted: Some(site), beat: Some(req), ..
    } if site.pc == RESET + 4 && req.physical() == 128));
    assert_eq!(bus.stores, 0);
}

#[test]
fn atomic_pair_consumes_reservation() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    cpu.regs.gpr[1] = 0x8000_0080;
    cpu.regs.gpr[4] = 42;
    bus.words[..3].copy_from_slice(&[reg(2, 1, 0, 12), reg(4, 1, 0, 14), reg(4, 1, 0, 14)]);
    retire(&mut cpu, &mut bus, Width::Long);
    retire(&mut cpu, &mut bus, Width::Long);
    assert_eq!((cpu.regs.gpr[4], bus.words[32]), (1, 42));
    retire(&mut cpu, &mut bus, Width::Long);
    assert_eq!((cpu.regs.gpr[4], bus.stores), (0, 1));
}

#[test]
fn unusable_unit_identifies_control_or_coprocessor_before_cra() {
    for mode in [0, 2, 0x1000_0002] {
        for unit in 0..=3 {
            let mut cpu = Score7::default();
            let mut bus = Ram::default();
            cpu.regs.pc = 0;
            cpu.regs.cr[0] = mode;
            bus.words[0] = long(0x0c10_0001 | (unit << 3));
            if unit == 0 && mode != 2 {
                retire(&mut cpu, &mut bus, Width::Long);
                assert_eq!(cpu.regs.gpr[1], mode);
            } else {
                exception(step(&mut cpu, &mut bus), Cause::Unusable);
                assert_eq!(cpu.regs.cr[2], (unit << 6) | 8);
                assert_eq!(cpu.regs.gpr[1], 0);
            }
        }
    }
}

#[test]
fn reserved_control_or_enabled_absent_unit_has_no_usable_target() {
    for (mode, code) in [(2, 0x0c00_0002), (0x4000_0002, 0x0c00_0014)] {
        let mut cpu = Score7::default();
        let mut bus = Ram::default();
        cpu.regs.pc = 0;
        cpu.regs.cr[0] = mode;
        bus.words[0] = long(code);
        exception(step(&mut cpu, &mut bus), Cause::Reserved);
        assert_eq!(cpu.regs.cr[2], 9);
    }
}

#[test]
fn condition_ignores_bit_four_but_cnz_is_reserved_for_move_and_trap() {
    let mut cpu = Score7::default();
    run(&mut cpu, reg(0, 0, 31, 0x54)); // TSET with bit 14 set
    assert_eq!(cpu.regs.cr[1], 16);
    for function in [4, 0x56] {
        let mut bus = Ram::default();
        cpu.reset();
        bus.words[0] = reg(0, 0, 14, function);
        exception(step(&mut cpu, &mut bus), Cause::Reserved);
    }
}

#[test]
fn prefetch_of_uncached_io_has_no_bus_effect_but_checks_protection() {
    for op in [0, 1, 8, 9] {
        let mut cpu = Score7::default();
        let mut bus = Ram::default();
        cpu.regs.gpr[1] = 0x8816_0000;
        bus.words[0] = long(0x3000_8000 | (op << 20));
        retire(&mut cpu, &mut bus, Width::Long);
        assert_eq!(bus.reads, 1);
        assert_eq!(cpu.instruction, super::Cache::default());
        assert_eq!(cpu.data, super::Cache::default());
        cpu.regs.pc = 0;
        cpu.regs.cr[0] = 0x1000_0002;
        exception(step(&mut cpu, &mut bus), Cause::LoadAddress);
        assert_eq!(cpu.regs.cr[6], 0x8816_0000);
        assert_eq!(bus.reads, 5); // four beats of user instruction fetch
    }
}

#[test]
fn both_cache_prefetches_report_data_errors_at_the_cache_instruction() {
    for op in [0, 1, 8, 9] {
        let mut cpu = Score7::default();
        let mut bus = Ram {
            reject: Some(0x88),
            ..Ram::default()
        };
        cpu.regs.gpr[1] = 0xa000_0084;
        bus.words[0] = long(0x3000_8000 | (op << 20));
        let event = step(&mut cpu, &mut bus);
        assert!(matches!(
            event,
            Boundary::Exception {
                cause: Cause::DataBus,
                beat: Some(Request {
                    kind: Kind::Load,
                    address: 0xa000_0088,
                    ..
                }),
                posted: None,
                ..
            }
        ));
        assert_eq!(cpu.regs.cr[5], RESET);
        assert_eq!(cpu.instruction, super::Cache::default());
        assert_eq!(cpu.data, super::Cache::default());
    }
}

#[test]
fn instruction_prefetch_installs_only_in_instruction_cache() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    cpu.regs.gpr[1] = 0xa000_0080;
    bus.words[0] = long(0x3000_8000);
    bus.words[32] = 0x5207;
    retire(&mut cpu, &mut bus, Width::Long);
    assert_eq!(cpu.data, super::Cache::default());
    bus.words[32] = 0x5209;
    cpu.regs.pc = 0xa000_0080;
    retire(&mut cpu, &mut bus, Width::Compact);
    assert_eq!((bus.reads, cpu.regs.gpr[2]), (5, 7));
}

#[test]
fn rejected_posted_store_does_not_toggle_buffer_enable() {
    let mut cpu = Score7::default();
    let mut bus = Ram {
        reject: Some(128),
        ..Ram::default()
    };
    cpu.regs.gpr[1] = 0xa000_0080;
    bus.words[..3].copy_from_slice(&[long(0x31b0_0000), long(0x2820_8000), long(0x31b0_0000)]);
    retire(&mut cpu, &mut bus, Width::Long);
    retire(&mut cpu, &mut bus, Width::Long);
    exception(step(&mut cpu, &mut bus), Cause::DataBus);
    assert_eq!(cpu.regs.cr[4] & 1, 1);
    assert_eq!(bus.stores, 0);
}

#[test]
fn unreserved_atomic_store_still_checks_the_address() {
    let mut cpu = Score7::default();
    let mut bus = Ram::default();
    cpu.regs.gpr[1] = 0x8000_0081;
    cpu.regs.gpr[4] = 42;
    bus.words[0] = reg(4, 1, 0, 14);
    exception(step(&mut cpu, &mut bus), Cause::StoreAddress);
    assert_eq!((cpu.regs.gpr[4], bus.stores), (42, 0));
}
