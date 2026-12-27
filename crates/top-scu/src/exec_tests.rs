// SPDX-License-Identifier: MPL-2.0
//! DSP programs written from the SCU User's Manual (ST-097-R5-072694). Page
//! numbers are the printed ones.

use super::dsp::{DspState, control};
use super::exec::Event;
use super::*;

const NOP: u32 = 0;
const END: u32 = 0xF000_0000;
const ENDI: u32 = 0xF800_0000;
const BTM: u32 = 0xE000_0000;
const LPS: u32 = 0xE800_0000;
/// `MOV ALU,A`.
const TO_A: u32 = 2 << 17;

/// `MOV SImm,[d]`.
fn mov(destination: u32, value: u32) -> u32 {
    1 << 12 | destination << 8 | value & 0xFF
}

/// `MVI Imm,[d]`, unconditional.
fn mvi(destination: u32, value: u32) -> u32 {
    2 << 30 | destination << 26 | value & 0x01FF_FFFF
}

fn jump(address: u32) -> u32 {
    0xD000_0000 | address
}

fn load(program: &[u32]) -> DspState {
    let mut dsp = DspState::power_on();
    for word in program {
        dsp.program_port_write(*word);
    }
    dsp.control_write(control::LOAD | control::EXECUTE);
    dsp
}

/// Run until the program ends, at most `limit` steps; returns the steps.
fn finish(dsp: &mut DspState, limit: usize) -> usize {
    for count in 0..limit {
        if !dsp.executing() {
            return count;
        }
        dsp.step();
    }
    assert!(!dsp.executing(), "the program did not end");
    limit
}

/// Result and flags of one ALU operation on `ac` and `p`.
fn operate(code: u32, ac: u64, p: u64) -> (u64, u32) {
    let mut dsp = load(&[code << 26 | TO_A]);
    dsp.ac = ac;
    dsp.p = p;
    dsp.step();
    let flags = control::S | control::Z | control::C | control::V;
    (dsp.ac, dsp.flags & flags)
}

#[test]
fn alu_results_and_flags_follow_pages_94_to_104() {
    use control::{C, S, V, Z};
    let table = [
        // AND, OR, XOR
        (1, 0xF0F0, 0x0F0F, 0, Z),
        (2, 0x8000_0000, 1, 0x8000_0001, S),
        (3, 0xFF, 0x0F, 0xF0, 0),
        // ADD
        (4, 1, 2, 3, 0),
        (4, 0xFFFF_FFFF, 1, 0, Z | C),
        (4, 0x7FFF_FFFF, 1, 0x8000_0000, S | V),
        // SUB
        (5, 3, 3, 0, Z),
        (5, 0, 1, 0xFFFF_FFFF, S | C),
        (5, 0x8000_0000, 1, 0x7FFF_FFFF, V),
        // AD2
        (6, 0xFFFF_FFFF, 1, 0x1_0000_0000, 0),
        (6, 0xFFFF_FFFF_FFFF, 1, 0, Z | C),
        (6, 0x7FFF_FFFF_FFFF, 1, 0x8000_0000_0000, S | V),
        // SR, RR, SL, RL, RL8
        (8, 0x8000_0001, 0, 0xC000_0000, S | C),
        (9, 1, 0, 0x8000_0000, S | C),
        (10, 0x8000_0000, 0, 0, Z | C),
        (11, 0x8000_0000, 0, 1, C),
        (15, 0x0180_0000, 0, 0x8000_0001, S | C),
    ];
    for (code, ac, p, value, flags) in table {
        assert_eq!(operate(code, ac, p), (value, flags), "ALU code {code:X}");
    }
}

#[test]
fn overflow_flag_latches_across_arithmetic_until_control_read() {
    use control::{C, S, V, Z};
    // Exact R-07 probe: 7FFF_FFFF + 1 sets S | V, then 0 + 0 sets Z and keeps V.
    let mut dsp = load(&[4 << 26 | TO_A, 1 << 17, 4 << 26 | TO_A]);
    dsp.ac = 0x7FFF_FFFF;
    dsp.p = 1;
    dsp.step();
    assert_eq!(dsp.flags & (S | Z | C | V), S | V);
    // Clear AC (NOP ALU) and set P = 0, then ADD 0 + 0.
    dsp.step();
    dsp.p = 0;
    dsp.step();
    assert_eq!(dsp.flags & (S | Z | C | V), Z | V);

    // Non-overflowing SUB (0 - 1) sets S | C and preserves latched V; reading
    // PPAF clears V, after which 0 - 1 leaves V clear.
    let mut dsp = load(&[5 << 26 | TO_A, 5 << 26 | TO_A, 6 << 26 | TO_A]);
    dsp.flags |= V;
    dsp.ac = 0;
    dsp.p = 1;
    dsp.step();
    assert_eq!(dsp.flags & (S | Z | C | V), S | C | V);
    assert_ne!(dsp.control_read() & V, 0);
    assert_eq!(dsp.flags & V, 0);
    dsp.ac = 0;
    dsp.p = 1;
    dsp.step();
    assert_eq!(dsp.flags & (S | Z | C | V), S | C);

    // R-07 contrast: 0000_FFFF_FFFF + 1 under AD2 clears Z despite zero low word.
    dsp.ac = 0x0000_FFFF_FFFF;
    dsp.p = 1;
    dsp.step();
    assert_eq!(dsp.ac, 0x0001_0000_0000);
    assert_eq!(dsp.flags & (S | Z | C | V), 0);

    // AD2 overflow latches V across subsequent non-overflowing AD2 and AND.
    let mut dsp = load(&[6 << 26 | TO_A, 6 << 26 | TO_A, 1 << 26 | TO_A]);
    dsp.ac = 0x7FFF_FFFF_FFFF;
    dsp.p = 1;
    dsp.step();
    assert_eq!(dsp.flags & (S | Z | C | V), S | V);
    dsp.ac = 0;
    dsp.p = 0;
    dsp.step();
    assert_eq!(dsp.flags & (S | Z | C | V), Z | V);
    dsp.step();
    assert_eq!(dsp.flags & (S | Z | C | V), Z | V);
}

#[test]
fn a_product_sum_runs_in_one_instruction_per_term() {
    // MOV MC0,X  MOV MUL,P  MOV MC1,Y ; AD2 with MOV ALU,A.
    let term = 6 << 26 | 1 << 25 | 2 << 23 | 4 << 20 | 1 << 19 | TO_A | 5 << 14;
    let clear = 1 << 25 | 4 << 20 | 1 << 19 | 1 << 17 | 5 << 14;
    let mut dsp = load(&[clear, term, term, term, 6 << 26 | TO_A, END]);
    dsp.data[0][..3].copy_from_slice(&[2, 0xFFFF_FFFD, 5]);
    dsp.data[1][..3].copy_from_slice(&[10, 100, 1000]);
    finish(&mut dsp, 10);
    // 2 * 10 - 3 * 100 + 5 * 1000; the first term adds the product left in P, which is zero.
    assert_eq!(dsp.ac, 4720);
    assert_eq!(&dsp.ct[..2], [4, 4]);
}

#[test]
fn moves_to_p_and_a_extend_the_sign() {
    // MOV M0,P  MOV M0,A
    let mut dsp = load(&[3 << 23 | 3 << 17]);
    dsp.data[0][0] = 0x8000_0000;
    dsp.step();
    assert_eq!(dsp.p, 0xFFFF_8000_0000);
    assert_eq!(dsp.ac, 0xFFFF_8000_0000);
    assert_eq!(dsp.ct[0], 0);
}

#[test]
fn immediates_are_signed_and_registers_keep_their_width() {
    let mut dsp = load(&[
        mov(4, 0xFF),
        mov(12, 0xFF),
        mvi(10, 0x1FFF),
        mov(0, 5),
        mvi(1, 0x01FF_FFFE),
    ]);
    for _ in 0..5 {
        dsp.step();
    }
    assert_eq!(dsp.rx, 0xFFFF_FFFF);
    assert_eq!(dsp.lop, 0xFFF);
    assert_eq!(dsp.data[0][63], 5);
    assert_eq!(dsp.ct, [0, 1, 0, 0]);
    assert_eq!(dsp.data[1][0], 0xFFFF_FFFE);
}

#[test]
fn the_instruction_after_a_jump_still_runs() {
    let mut dsp = load(&[jump(4), mov(12, 1), mov(13, 1), NOP, mov(14, 1), END]);
    assert_eq!(finish(&mut dsp, 10), 4);
    assert_eq!(dsp.ct, [1, 0, 1, 0]);
    // The program counter stops at the address after END (p. 88).
    assert_eq!(dsp.pc, 6);
}

#[test]
fn conditional_jumps_look_at_the_selected_flags() {
    for (condition, flags, taken) in [
        (0x21, control::Z, true),
        (0x21, 0, false),
        (0x01, 0, true),
        (0x22, control::S, true),
        (0x24, control::C, true),
        (0x28, control::T0, true),
        (0x23, control::S, true),
        (0x03, control::Z, false),
        (0x03, 0, true),
    ] {
        let mut dsp = load(&[0xD200_0000 | condition << 19 | 9]);
        dsp.flags |= flags;
        dsp.step();
        dsp.step();
        assert_eq!(
            dsp.pc,
            if taken { 9 } else { 2 },
            "condition {condition:02X}"
        );
    }
}

#[test]
fn a_loop_body_runs_one_time_more_than_the_counter() {
    // MOV 1,MC0 is the body, from TOP to BTM. The final BTM sees LOP == 0,
    // does not branch, and wraps LOP to FFFh (R-07 M6/Y4/F4).
    let mut dsp = load(&[mvi(10, 3), mov(11, 2), mov(0, 1), BTM, NOP, END]);
    finish(&mut dsp, 40);
    assert_eq!(dsp.ct[0], 4);
    assert_eq!(dsp.lop, 0x0FFF);
    let mut dsp = load(&[mvi(10, 3), LPS, mov(0, 1), END]);
    assert_eq!(finish(&mut dsp, 40), 7);
    assert_eq!(dsp.ct[0], 4);
}

#[test]
fn a_subroutine_returns_to_the_instruction_after_the_call() {
    // Figure 4.4, p. 90: the instruction after the call runs twice.
    let mut dsp = load(&[mov(10, 1), mvi(12, 5), mov(0, 1), END, NOP, BTM, mov(1, 1)]);
    finish(&mut dsp, 20);
    assert_eq!(&dsp.ct[..2], [2, 1]);
}

#[test]
fn endi_raises_one_interrupt_until_the_flag_is_read() {
    let mut scu = Scu::new(Config { version: 4 });
    let run = |scu: &mut Scu| {
        scu.write(reg::PPAF, control::LOAD);
        scu.write(reg::PPD, ENDI);
        scu.write(reg::PPAF, control::LOAD | control::EXECUTE);
        assert!(!scu.step_dsp());
        let raised = scu.state().status & Source::DspEnd.bit() != 0;
        scu.write(reg::IST, !Source::DspEnd.bit());
        raised
    };
    assert!(run(&mut scu));
    assert!(!run(&mut scu));
    assert_eq!(scu.read(reg::PPAF), Some(control::E | 1));
    assert!(run(&mut scu));
}

#[test]
fn pause_and_single_step_control_the_program() {
    let mut dsp = load(&[mov(0, 1), mov(0, 1), mov(0, 1)]);
    dsp.control_write(control::EXECUTE | control::PAUSE);
    dsp.step();
    assert_eq!(dsp.ct[0], 0);
    dsp.control_write(control::EXECUTE | control::PAUSE_RELEASE);
    dsp.step();
    assert_eq!(dsp.ct[0], 1);
    dsp.control_write(0);
    dsp.step();
    assert_eq!(dsp.ct[0], 1);
    dsp.control_write(control::STEP);
    dsp.step();
    dsp.step();
    assert_eq!(dsp.ct[0], 2);
}

#[test]
fn a_transfer_from_the_bus_fills_a_page_while_the_program_runs() {
    // DMA D0,[M2],3 with address add 1.
    let mut dsp = load(&[mov(14, 62), mvi(6, 0x100), 0xC000_8203, NOP]);
    dsp.step();
    dsp.step();
    assert_eq!(dsp.step(), Event::Transfer);
    assert!(dsp.transferring());
    assert_eq!(dsp.step(), Event::None);
    assert_eq!(dsp.transfer_read(), None);
    for word in [11, 22, 33] {
        assert!(dsp.transfer_write(word));
    }
    assert!(!dsp.transferring());
    assert!(!dsp.transfer_write(44));
    assert_eq!(
        [dsp.data[2][62], dsp.data[2][63], dsp.data[2][0]],
        [11, 22, 33]
    );
    assert_eq!(dsp.ct[2], 1);
    assert_eq!(dsp.ra0, 0x103);
}

#[test]
fn a_held_transfer_keeps_the_address_and_takes_its_count_from_ram() {
    // DMAH [M0],D0,MC1 with address add 64.
    let mut dsp = load(&[mvi(7, 0x40), 0xC000_0000 | 7 << 15 | 1 << 14 | 3 << 12 | 5]);
    dsp.data[0][..2].copy_from_slice(&[7, 8]);
    dsp.data[1][0] = 2;
    dsp.step();
    assert_eq!(dsp.step(), Event::Transfer);
    assert_eq!(dsp.transfer.address, 0x40);
    assert_eq!(dsp.transfer_read(), Some(7));
    assert_eq!(dsp.transfer.address, 0x80);
    assert_eq!(dsp.transfer_read(), Some(8));
    assert_eq!(dsp.transfer_read(), None);
    assert_eq!(dsp.wa0, 0x40);
    assert_eq!(dsp.ct, [2, 1, 0, 0]);
}

#[test]
fn a_second_transfer_waits_for_the_first() {
    let dma = 0xC000_8001;
    let mut dsp = load(&[dma, dma]);
    assert_eq!(dsp.step(), Event::Transfer);
    assert_eq!(dsp.step(), Event::None);
    assert_eq!(dsp.pc, 1);
    assert!(dsp.transfer_write(0));
    assert_eq!(dsp.step(), Event::Transfer);
    assert_eq!(dsp.pc, 2);
}

#[test]
fn d1_store_into_a_bank_read_in_parallel_is_suppressed() {
    // X reads M0 (no increment) while D1 attempts MOV 0x77,MC0 -> store suppressed.
    let x_read_same = 1 << 25 | mov(0, 0x77);
    // X reads MC0 (with increment) while D1 attempts MOV 0x77,MC0 -> store suppressed, CT0 advances once.
    let x_inc_same = 1 << 25 | 4 << 20 | mov(0, 0x77);
    // Y reads M1 while D1 attempts MOV 0x55,MC1 -> store suppressed.
    let y_read_same = 1 << 19 | 1 << 14 | mov(1, 0x55);
    // D1 reads MC2 and writes MC2 -> store suppressed, CT2 advances once.
    let d1_self = 3 << 12 | 2 << 8 | 6;
    // X reads M0 while D1 writes MC3 (different bank) -> store succeeds.
    let diff_bank = 1 << 25 | mov(3, 0x33);

    let mut dsp = load(&[x_read_same, x_inc_same, y_read_same, d1_self, diff_bank]);
    dsp.data[0][0] = 0x1111_1111;
    dsp.data[1][0] = 0x2222_2222;
    dsp.data[2][0] = 0x3333_3333;
    dsp.data[3][0] = 0x4444_4444;

    dsp.step();
    assert_eq!(dsp.rx, 0x1111_1111);
    assert_eq!(dsp.data[0][0], 0x1111_1111);
    assert_eq!(dsp.ct[0], 0);

    dsp.step();
    assert_eq!(dsp.data[0][0], 0x1111_1111);
    assert_eq!(dsp.ct[0], 1);

    dsp.step();
    assert_eq!(dsp.ry, 0x2222_2222);
    assert_eq!(dsp.data[1][0], 0x2222_2222);
    assert_eq!(dsp.ct[1], 0);

    dsp.step();
    assert_eq!(dsp.data[2][0], 0x3333_3333);
    assert_eq!(dsp.ct[2], 1);

    dsp.step();
    assert_eq!(dsp.data[3][0], 0x33);
    assert_eq!(dsp.ct[3], 1);
}

#[test]
fn d1_unused_source_returns_all_ones_and_unused_dest_advances_source_ct() {
    // D1 move from unused source 8 to RX, from unused source 15 to PL, and
    // from MC0 to unassigned destinations 8 and 9.
    let mut dsp = load(&[
        3 << 12 | 4 << 8 | 8,
        3 << 12 | 5 << 8 | 15,
        3 << 12 | 8 << 8 | 4,
        3 << 12 | 9 << 8 | 4,
    ]);
    dsp.step();
    assert_eq!(dsp.rx, u32::MAX);
    dsp.step();
    assert_eq!(dsp.p, 0xFFFF_FFFF_FFFF);
    dsp.step();
    assert_eq!(dsp.ct[0], 1);
    dsp.step();
    assert_eq!(dsp.ct[0], 2);
}

#[test]
fn d1_wins_over_x_bus_on_simultaneous_rx_or_p_write() {
    // MOV M0,X alongside MOV 0x2A,RX; MOV M0,P alongside MOV -2,PL (Mednafen M5).
    let both_rx = 1 << 25 | mov(4, 0x2A);
    let both_p = 3 << 23 | mov(5, 0xFE);
    let mut dsp = load(&[both_rx, both_p]);
    dsp.data[0][0] = 0x1234_5678;
    dsp.step();
    assert_eq!(dsp.rx, 0x2A);
    dsp.step();
    assert_eq!(dsp.p, 0xFFFF_FFFF_FFFE);
}

#[test]
fn pause_and_resume_work_without_setting_execute_bit() {
    let mut dsp = load(&[mov(0, 1), mov(0, 2), mov(0, 3)]);
    dsp.step();
    assert_eq!(dsp.ct[0], 1);
    // Pause with EP alone (bit 16 clear).
    dsp.control_write(control::PAUSE);
    assert_eq!(dsp.control_read() & control::EXECUTE, 0);
    dsp.step();
    assert_eq!(dsp.ct[0], 1);
    // Resume with PR alone (bit 16 clear).
    dsp.control_write(control::PAUSE_RELEASE);
    assert_ne!(dsp.control_read() & control::EXECUTE, 0);
    dsp.step();
    assert_eq!(dsp.ct[0], 2);
}
