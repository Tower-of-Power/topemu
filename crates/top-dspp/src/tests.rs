// SPDX-License-Identifier: MPL-2.0
// These programs were assembled with tools/dspp_asm.py.
use super::{Dspp, DsppState, alu};
use top_state::{Pod, Put, StateError, xxh64};

// asm: op_mask 0
// asm: alu 3 mult acc transfer 0 mult2
// asm: imm_hi 2048
// asm: imm_hi -2048
// asm: addr 0x3fe
// asm: alu 3 alu1 alu2 add 7
// asm: imm_hi 4095
// asm: imm_hi 1
// asm: addr 0x3ff
// asm: sleep
const PCM: &[u16] = &[
    0x8280, 0x7c00, 0xe800, 0xf800, 0x83fe, 0x6627, 0xefff, 0xe001, 0x83ff, 0x8380,
];

// asm: alu 0 acc acc inc 0
// asm: branch 1 0 0 fail
// asm: nop
// asm: branch 2 0 0 fail
// asm: nop
// asm: branch 2 1 0 fail
// asm: nop
// asm: branch 1 1 0 nonexact
// asm: sleep
// asm: fail: movd 0x300
// asm: imm -1
// asm: sleep
// asm: nonexact: alu 2 alu1 alu2 add 0
// asm: imm_hi 4095
// asm: imm_hi 1
// asm: blt fail
// asm: nop
// asm: bge pass
// asm: sleep
// asm: pass: movd 0x300
// asm: imm 42
// asm: sleep
const BRANCHES: &[u16] = &[
    0x0060, 0xa009, 0x8000, 0xc009, 0x8000, 0xd009, 0x8000, 0xb00c, 0x8380, 0x9b00, 0xdfff, 0x8380,
    0x4620, 0xefff, 0xe001, 0xe009, 0x8000, 0xe813, 0x8380, 0x9b00, 0xc02a, 0x8380,
];

// asm: jsr sub
// asm: op_mask 1
// asm: jump remote
// asm: bfm done
// asm: sub: movd 0x301
// asm: imm 17
// asm: rts
// asm: rbase 1
// asm: remote: rmap 5
// asm: done: movreg r4
// asm: imm 7
// asm: sleep
const CONTROL_FLOW: &[u16] = &[
    0x8804, 0x8281, 0x8408, 0x8c09, 0x9b01, 0xc011, 0x8200, 0x8101, 0x8185, 0x9004, 0xc007, 0x8380,
];

// asm: movd 0x100
// asm: imm 9
// asm: movd 0x104
// asm: imm 10
// asm: movd 0x105
// asm: imm 0x104
// asm: op_mask 0
// asm: alu 2 alu1 alu2 sub 0
// asm: regs @r5! r8
// asm: op_mask 4
// asm: alu 1 alu1 alu2 add 0
// asm: addr 0x104 wb
// asm: alu 0 alu1 acc transfer 0
// asm: alu 1 acc acc transfer 0
// asm: addr 0x300
// asm: op_mask 0
// asm: alu 3 alu1 alu2 sub 0
// asm: regs r4 @r5 r8
// asm: movd 0x101
// asm: imm 0x3ef
// asm: movi 0x101
// asm: imm 7
// asm: sleep
const OPERANDS: &[u16] = &[
    0x9900, 0xc009, 0x9904, 0xc00a, 0x9905, 0xc104, 0x8280, 0x4640, 0xad15, 0x8284, 0x2620, 0x8904,
    0x0400, 0x2000, 0x8300, 0x8280, 0x6640, 0x22a4, 0x9901, 0xc3ef, 0x9d01, 0xc007, 0x8380,
];

// asm: op_mask 0
// asm: alu 0 mult alu1 add 8 mult2
// asm: imm_hi 2048
// asm: imm_hi 2048
// asm: imm 1
// asm: imm 15
// asm: addr 0x301
// asm: sleep
const DYNAMIC_SHIFT: &[u16] = &[
    0x8280, 0x1d28, 0xe800, 0xe800, 0xc001, 0xc00f, 0x8301, 0x8380,
];

// asm: alu 2 alu1 alu2 sub 0
// asm: addr 0xf0
// asm: addr 0xf0
// asm: alu 1 acc acc transfer 0
// asm: addr 0x300
// asm: movd 0x301
// asm: addr 0xf0
// asm: movd 0x302
// asm: addr 0xf0
// asm: movd 0x3f0
// asm: addr 0x70
// asm: movd 0x3fd
// asm: imm 1
// asm: sleep
const EI_READS: &[u16] = &[
    0x4640, 0x80f0, 0x80f0, 0x2000, 0x8300, 0x9b01, 0x80f0, 0x9b02, 0x80f0, 0x9bf0, 0x8070, 0x9bfd,
    0xc001, 0x8380,
];

// asm: loop: movd 0x3f0
// asm: imm 9
// asm: jump loop
// asm: nop
const EO_WRITES: &[u16] = &[0x9bf0, 0xc009, 0x8400, 0x8000];

// asm: nop
// asm: rbase 7
// asm: loop: jump loop
// asm: nop
const OVERRUN: &[u16] = &[0x8000, 0x8107, 0x8402, 0x8000];

// asm: sleep
const SLEEP: &[u16] = &[0x8380];

// asm: movd 0x3ec
// asm: imm 0
// asm: movd 0x300
// asm: addr 0xec
// asm: movd 0x3ed
// asm: imm 123
// asm: movd 0x3ee
// asm: imm -5
// asm: movd 0x301
// asm: addr 0xea
// asm: sleep
const IO: &[u16] = &[
    0x9bec, 0xc000, 0x9b00, 0x80ec, 0x9bed, 0xc07b, 0x9bee, 0xdffb, 0x9b01, 0x80ea, 0x8380,
];

// asm: alu 1 alu1 acc transfer 0
// asm: imm landing
// asm: bac
// asm: rbase 1
// asm: sleep
// asm: landing: movd 0x300
// asm: imm 31
// asm: sleep
const BAC_SLOT: &[u16] = &[
    0x2400, 0xc005, 0x8080, 0x8101, 0x8380, 0x9b00, 0xc01f, 0x8380,
];

// asm: movd 0x3fe
// asm: imm 11
// asm: movd 0x3fe
// asm: imm 22
// asm: movd 0x3fe
// asm: imm 33
// asm: movd 0x3ff
// asm: imm -11
// asm: loop: jump loop
// asm: nop
const DAC_STACK: &[u16] = &[
    0x9bfe, 0xc00b, 0x9bfe, 0xc016, 0x9bfe, 0xc021, 0x9bff, 0xdff5, 0x8408, 0x8000,
];

fn program(words: &[u16]) -> Dspp {
    let mut chip = Dspp::power_on();
    for (address, &word) in (0u16..).zip(words) {
        chip.write_n(address, word);
    }
    chip.set_running(true);
    chip
}

fn step(chip: &mut Dspp, ticks: u16) {
    for _ in 0..ticks {
        chip.tick(false);
        chip.state().validate().unwrap();
    }
}

#[test]
fn fractional_multiply_and_clipped_add_feed_dac() {
    let mut chip = program(PCM);
    chip.set_audlock(true);
    step(&mut chip, 12);
    assert!(chip.peek_pipeline().sleeping());
    assert_eq!(chip.peek_pipeline().flags(), alu::N | alu::V | alu::X);
    assert_eq!(chip.peek_dac_depth(), [1, 1]);
    assert_eq!(chip.peek_pcm(), [0, 0]);

    let frame = chip.tick(true).frame.unwrap();
    assert_eq!(frame.pcm, [-8192, 32767]);
    assert!(!frame.overrun);
    assert_eq!(chip.peek_dac_depth(), [0, 0]);
    assert_eq!(chip.peek_pipeline().pc(), 1);
}

#[test]
fn appendix_i_branch_equations_exhaust_all_flags() {
    for flags in 0u8..32 {
        let negative = flags & alu::N != 0;
        let overflow = flags & alu::V != 0;
        let carry = flags & alu::C != 0;
        let zero = flags & alu::Z != 0;
        let guard_zero = flags & alu::X != 0;
        let expected = [
            zero && guard_zero,
            overflow,
            negative,
            negative && overflow,
            !(zero && guard_zero),
            zero,
            carry,
            carry && zero,
            false,
            !overflow,
            !negative,
            !negative && !overflow,
            false,
            !zero,
            !carry,
            !carry && !zero,
            negative != overflow,
            negative != overflow || zero,
            negative == overflow,
            negative == overflow && !zero,
            carry && !zero,
            !carry || zero,
            guard_zero,
            !guard_zero,
        ];
        for (opcode, taken) in (0x28u16..=0x3f).zip(expected) {
            assert_eq!(
                alu::branch(opcode << 10, flags),
                taken,
                "{opcode:#x} {flags:#x}"
            );
        }
    }
}

#[test]
fn branch_waits_for_flags_and_decodes_signed_overflow() {
    let mut chip = program(BRANCHES);
    step(&mut chip, 32);
    assert_eq!(chip.peek_eo(0x300), 42);
    assert!(chip.peek_pipeline().sleeping());
}

#[test]
fn delay_slot_bfm_and_subroutine_linkage() {
    let mut chip = program(CONTROL_FLOW);
    chip.tick(false);
    assert_eq!(chip.peek_pipeline().pc(), 4);
    assert_eq!(chip.peek_pipeline().subr(), 1);
    assert_eq!(chip.peek_pipeline().branch_slot(), Some(1));
    step(&mut chip, 21);
    assert!(chip.peek_pipeline().sleeping());
    assert_eq!(chip.peek_pipeline().register_mapping(), (1, 5));
    assert_eq!(chip.peek_pipeline().operand_mask(), 1);
    assert_eq!(chip.peek_eo(0x301), 17);
    assert_eq!(chip.peek_i(0), Some(7));
    assert_eq!(chip.peek_i(0x100), Some(7));
}

#[test]
fn operand_pack_order_indirection_writeback_and_reuse() {
    let mut chip = program(OPERANDS);
    step(&mut chip, 34);
    assert_eq!(chip.peek_i(0x104), Some(1));
    assert_eq!(chip.peek_eo(0x300), 9);
    assert_eq!(chip.peek_eo(0x3ef), 565);
    assert!(chip.peek_pipeline().sleeping());
}

#[test]
fn operand_mask_selects_latches_from_multiplier_to_shift() {
    // Two multiplier inputs, ALU1 and a dynamic shift. A masked shift
    // consumes no extra operand. ALU2 has its own independent mask bit.
    let multiply_add = alu::Arithmetic(0x7d28);
    assert_eq!(multiply_add.requests(0x10), (0b1_0110, 4));
    assert_eq!(multiply_add.requests(0x08), (0b1_0101, 4));
    assert_eq!(multiply_add.requests(0x04), (0b1_0011, 4));
    assert_eq!(multiply_add.requests(0x01), (0b0_0111, 3));
    assert_eq!(alu::Arithmetic(0x4620).requests(0x02), (0b0_0100, 2));
}

#[test]
fn zero_count_with_alu_operand_and_dynamic_shift_loads_five_operands() {
    let mut chip = program(DYNAMIC_SHIFT);
    step(&mut chip, 15);
    assert_eq!(chip.peek_eo(0x301), 4096);
    assert_eq!(chip.peek_pipeline().accumulator(), 0x1_0008);
    assert!(chip.peek_pipeline().sleeping());
}

#[test]
fn carry_math_and_rotate_use_twenty_bit_internal_values() {
    let addc = alu::Arithmetic(0x0030);
    let addc_mult = alu::Arithmetic(0x0c30);
    let subb = alu::Arithmetic(0x0050);
    let rotate = alu::Arithmetic(0x0008);
    let neg = alu::Arithmetic(0x0110);
    let mult = alu::Arithmetic(0x1c00);
    assert_eq!(
        addc.compute(-16, alu::C, [0; 5]),
        (0, alu::C | alu::Z | alu::X)
    );
    assert_eq!(
        addc_mult.compute(0, alu::C, [0x4000, 0, 0, 0, 0]),
        (-0x3_fff0, alu::N | alu::X)
    );
    assert_eq!(subb.compute(0, alu::C, [0; 5]), (-16, alu::N | alu::X));
    assert_eq!(
        rotate.compute(-0x7_fffd, 0, [0, 0, 0, 0, 8]),
        (19, alu::N | alu::C)
    );
    assert_eq!(
        neg.compute(0, 0, [0, 0, 0x8000, 0, 0]),
        (-0x8_0000, alu::N | alu::V | alu::X)
    );
    assert_eq!(
        mult.compute(0, 0, [0x8000, 0x8000, 0, 0, 0]),
        (-0x8_0000, alu::N | alu::X)
    );
}

#[test]
fn ei_promotes_after_next_issue_and_repeats_last_on_underflow() {
    let mut chip = program(EI_READS);
    for value in [0x1111, 0x2222, 0x3333] {
        assert!(chip.push_ei(0, value));
    }
    step(&mut chip, 2);
    assert_eq!(chip.peek_data(0xf0), 0x1111);
    assert_eq!(chip.peek_ei_sample(0, 0), Some(0x2222));
    assert_eq!(chip.peek_ei_status(0), Some(2));
    step(&mut chip, 1);
    assert_eq!(chip.peek_ei_head(0), Some(0x2222));
    assert_eq!(chip.peek_ei_sample(0, 0), Some(0x3333));
    step(&mut chip, 1);
    assert_eq!(chip.peek_ei_head(0), Some(0x3333));
    step(&mut chip, 26);

    assert_eq!(chip.peek_eo(0x300), 0);
    assert_eq!(chip.peek_eo(0x301), 0x3333);
    assert_eq!(chip.peek_eo(0x302), 0x3333);
    assert_eq!(chip.peek_ei_status(0), Some(16));
    assert_eq!(chip.peek_eo_status(0), Some(33));
    assert_eq!(chip.fifo_errors(), 1);
    assert_ne!(chip.fifo_dma_requests() & (1 << 16), 0);
    assert_eq!(chip.pop_eo(0), Some(0x3333));
    assert_eq!(chip.pop_eo(0), None);
    chip.reset_ei(0);
    chip.clear_eo_flush(0);
    assert_eq!(chip.peek_ei_head(0), Some(0));
    assert_eq!(chip.peek_eo_status(0), Some(0));
    assert_eq!(chip.fifo_errors(), 0);
    assert_eq!(chip.fifo_dma_requests(), 0x1fff);
}

#[test]
fn dma_request_lines_follow_every_queue_change() {
    let mut chip = Dspp::power_on();
    assert_eq!(chip.fifo_dma_requests(), 0x1fff);
    for value in 0..3 {
        assert!(chip.push_ei(4, value));
    }
    assert_eq!(chip.fifo_dma_requests(), 0x1fef);
    // The lines are not saved. A load rebuilds them.
    assert_eq!(round_trip(chip.state()).fifo_dma_requests(), 0x1fef);
    chip.reset_ei(4);
    assert_eq!(chip.fifo_dma_requests(), 0x1fff);

    let mut chip = program(EO_WRITES);
    step(&mut chip, 42);
    assert_eq!(chip.fifo_dma_requests(), 0x1_1fff);
    assert_eq!(round_trip(chip.state()).fifo_dma_requests(), 0x1_1fff);
    assert!(chip.pop_eo(0).is_some());
    assert!(chip.pop_eo(0).is_some());
    assert!(chip.pop_eo(0).is_some());
    assert_eq!(chip.fifo_dma_requests(), 0x1fff);
    chip.reset_eo(0);
    assert_eq!(chip.fifo_dma_requests(), 0x1fff);
}

#[test]
fn fifo_bounds_overflow_and_dma_order() {
    let mut chip = program(EO_WRITES);
    for value in 0..8 {
        assert!(chip.push_ei(12, value));
    }
    assert!(!chip.push_ei(12, 8));
    chip.set_ei_end_of_dma(12, true);
    assert_eq!(chip.peek_data(0xdc), 40);
    assert_eq!(chip.fifo_dma_requests() & (1 << 12), 0);
    assert!(chip.push_ei(15, 123));
    assert!(!chip.push_ei(16, 123));
    assert_eq!(chip.peek_data(0xff), 0);

    step(&mut chip, 42);
    assert_eq!(chip.peek_eo_status(0), Some(24));
    assert_eq!(chip.fifo_errors(), 1 << 16);
    assert_ne!(chip.fifo_dma_requests() & (1 << 16), 0);
    for _ in 0..8 {
        assert_eq!(chip.pop_eo(0), Some(9));
    }
    assert_eq!(chip.pop_eo(0), None);
    assert_eq!(chip.peek_eo_status(0), Some(16));
    chip.reset_eo(0);
    assert_eq!(chip.peek_eo_status(0), Some(0));
}

#[test]
fn empty_ei_pop_precedes_tied_dma_refill() {
    let mut chip = program(EI_READS);
    chip.write_ei(0x70, 0x1234);
    step(&mut chip, 2);
    assert_eq!(chip.peek_ei_status(0), Some(16));
    assert!(chip.push_ei(0, 0x4321));
    step(&mut chip, 20);
    assert_eq!(chip.peek_eo(0x300), 0xcf13);
    assert_eq!(chip.peek_ei_status(0), Some(16));
}

#[test]
fn free_run_budget_and_locked_audws_edges_are_independent() {
    let mut chip = program(SLEEP);
    chip.set_reload(2);
    chip.reset(false);
    chip.set_running(true);
    assert_eq!(chip.peek_counter(), 2);
    for _ in 0..5 {
        assert!(chip.tick(true).frame.is_none());
    }
    assert_eq!(chip.peek_counter(), 0);
    assert!(!chip.tick(false).frame.unwrap().overrun);

    chip.set_audlock(true);
    for _ in 0..12 {
        assert!(chip.tick(false).frame.is_none());
    }
    assert!(chip.audws_falling_edge().is_some());
    assert_eq!(chip.peek_pipeline().pc(), 0);
    assert_eq!(chip.peek_counter(), 2);
    assert!(chip.tick(false).frame.is_none());

    chip.set_audlock(false);
    chip.set_reload(0);
    chip.reset(false);
    chip.set_running(true);
    for _ in 0..12 {
        assert!(chip.tick(true).frame.is_none());
    }
    assert!(chip.peek_pipeline().sleeping());
}

#[test]
fn overrun_restarts_before_tied_issue_and_preserves_memory() {
    let mut chip = program(OVERRUN);
    chip.set_audlock(true);
    chip.write_n(0x210, 0xabcd);
    chip.write_ei(0, 0x2468);
    step(&mut chip, 6);
    assert_eq!(chip.peek_pipeline().register_mapping(), (7, 0));
    assert!(chip.tick(true).frame.unwrap().overrun);
    assert_eq!(chip.peek_pipeline().register_mapping(), (0, 0));
    assert_eq!(chip.peek_pipeline().pc(), 1);
    assert_eq!(chip.peek_n(0x10), Some(0xabcd));
    assert_eq!(chip.peek_data(0x80), 0x2468);
}

#[test]
fn io_interrupt_mailbox_noise_and_peeks() {
    let mut chip = program(IO);
    chip.write_semaphore(0x1234);
    chip.acknowledge_semaphore();
    assert_eq!(chip.peek_semaphore(), 0xa_1234);
    let mut interrupt = None;
    for _ in 0..20 {
        let events = chip.tick(false);
        if events.interrupt.is_some() {
            assert!(interrupt.is_none());
            interrupt = events.interrupt;
        }
    }
    assert_eq!(interrupt, Some(0xfffb));
    assert_eq!(chip.peek_eo(0x3ee), 0xfffb);
    assert_eq!(chip.peek_eo(0x300), 11);
    assert_eq!(chip.peek_semaphore(), 0x4_007b);
    let saved = *chip.state();
    let noise = chip.peek_data(0xea);
    assert_eq!(chip.peek_data(0xea), noise);
    assert_eq!(chip.state(), &saved);
    step(&mut chip, 1);
    assert_ne!(chip.peek_data(0xea), noise);
}

struct Wire {
    words: [u8; DsppState::WIRE_LEN],
    len: usize,
}

impl Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        self.words[self.len..end].copy_from_slice(bytes);
        self.len = end;
    }
}

fn round_trip(state: &DsppState) -> Dspp {
    let mut wire = Wire {
        words: [0; DsppState::WIRE_LEN],
        len: 0,
    };
    state.put(&mut wire);
    assert_eq!(wire.len, DsppState::WIRE_LEN);
    let mut decoded = DsppState::power_on();
    let mut input = wire.words.as_slice();
    decoded.get(&mut input).unwrap();
    assert!(input.is_empty());
    assert_eq!(&decoded, state);
    Dspp::from_state(&decoded).unwrap()
}

#[test]
fn mid_frame_snapshot_retains_pipeline_and_scheduled_fifo_refill() {
    let mut first = program(EI_READS);
    first.set_audlock(true);
    assert!(first.push_ei(0, 111));
    assert!(first.push_ei(0, 222));
    step(&mut first, 2);
    assert_eq!(first.peek_pipeline().operands_remaining(), 1);
    assert_eq!(first.state().ei_fifo[0].promotion, Some(222));
    let mut second = round_trip(first.state());
    step(&mut first, 1);
    step(&mut second, 1);
    assert_eq!(first.peek_pipeline().compute_ticks_remaining(), 2);
    assert_eq!(first.state(), second.state());
    let mut third = round_trip(first.state());
    for tick in 0..20 {
        let edge = tick == 18;
        assert_eq!(first.tick(edge), third.tick(edge));
        assert_eq!(first.state(), third.state());
    }
}

#[test]
fn invalid_state_is_rejected_without_replacing_live_snapshot() {
    let mut chip = program(PCM);
    step(&mut chip, 5);
    let saved = *chip.state();
    let mut invalid = saved;
    invalid.pipeline.cruncher.left = 4;
    assert_eq!(chip.load_state(&invalid), Err(StateError::InvalidScalar));
    invalid = saved;
    invalid.ei_fifo[0].queue.head = 8;
    assert_eq!(chip.load_state(&invalid), Err(StateError::InvalidScalar));
    invalid = saved;
    invalid.dac[1].count = 3;
    assert!(matches!(
        Dspp::from_state(&invalid),
        Err(StateError::InvalidScalar)
    ));
    invalid = saved;
    invalid.pipeline.pc = 0x400;
    assert_eq!(chip.load_state(&invalid), Err(StateError::InvalidScalar));
    assert_eq!(chip.state(), &saved);
}

#[test]
fn bac_uses_prefetched_slot_even_if_host_rewrites_n_memory() {
    let mut chip = program(BAC_SLOT);
    step(&mut chip, 3);
    assert_eq!(chip.peek_pipeline().branch_slot(), Some(3));
    assert_eq!(chip.peek_pipeline().nr(), 0x8101);
    chip.write_n(3, SLEEP[0]);
    step(&mut chip, 10);
    assert_eq!(chip.peek_pipeline().register_mapping(), (1, 0));
    assert_eq!(chip.peek_eo(0x300), 31);
}

#[test]
fn overrun_transfers_earned_dac_pairs_in_order() {
    let mut chip = program(DAC_STACK);
    chip.set_audlock(true);
    step(&mut chip, 9);
    assert_eq!(chip.peek_dac_depth(), [2, 1]);
    let first = chip.audws_falling_edge().unwrap();
    let second = chip.audws_falling_edge().unwrap();
    assert!(first.overrun && second.overrun);
    assert_eq!(first.pcm, [11, -11]);
    assert_eq!(second.pcm, [22, -11]);
    assert_eq!(chip.peek_dac_depth(), [0, 0]);
}

fn checked_run(exact: &mut Dspp, batched: &mut Dspp, limit: u64) -> super::TickRun {
    let run = batched.run_ticks(limit);
    assert!(run.ticks > 0 && run.ticks <= limit);
    for i in 1..=run.ticks {
        let events = exact.tick(false);
        if i == run.ticks && run.event.is_some() {
            assert_eq!(Some(events), run.event);
        } else {
            assert_eq!(events.frame, None);
            assert_eq!(events.interrupt, None);
            assert_eq!(events.ei_drained, 0);
            assert!(!events.fifo_activity);
        }
    }
    assert_eq!(batched.state(), exact.state());
    assert_eq!(batched.fifo_errors(), exact.fifo_errors());
    run
}

#[test]
fn batched_ticks_match_single_ticks_through_idle_restart_and_fifo_reads() {
    for mut exact in [Dspp::power_on(), program(EI_READS)] {
        assert!(exact.push_ei(0, 0x1234));
        exact.set_ei_end_of_dma(0, true);
        let mut batched = round_trip(exact.state());
        for width in [1, 7, 8, 23, 1024, 1000] {
            let mut left = width;
            while left != 0 {
                left -= checked_run(&mut exact, &mut batched, left).ticks;
            }
        }
    }
}

/// Runs pseudo-random programs with host accesses between runs of uneven
/// length, and folds every event and every saved byte into one value.
fn random_programs_digest() -> u64 {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let [_, _, a, b, c, d, _, _] = seed.to_le_bytes();
        (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]))
    };
    // Moves and jumps that meet the FIFOs, the control words and `SLEEP`.
    let special = [
        0x9bff, 0x9bfe, 0x9bf0, 0x9bfd, 0x9bee, 0x9bed, 0x9bef, 0x9beb, 0x80f0, 0x80f1, 0x80ea,
        0x80ee, 0x80ef, 0x80d0, 0x8380, 0x8408, 0x8810, 0x8200, 0x8000, 0x9c05,
    ];
    let mut digest = 0;
    for _ in 0..64 {
        let mut chip = Dspp::power_on();
        for address in 0..512 {
            let (word, pick) = random();
            let word = match pick % 4 {
                0 => special[usize::from(word) % special.len()],
                1 => word & 0x7fff,
                _ => word,
            };
            chip.write_n(address, word);
        }
        chip.set_running(true);
        for _ in 0..200 {
            let (value, pick) = random();
            let channel = usize::from(pick >> 8);
            let mut events = [0; 6];
            match pick % 8 {
                0..=3 => {
                    let mut exact = Dspp::from_state(chip.state()).unwrap();
                    let run = checked_run(&mut exact, &mut chip, u64::from(value % 97) + 1);
                    events[0] = run.ticks;
                    if let Some(event) = run.event {
                        events[1] = 1 + u64::from(event.interrupt.unwrap_or(0));
                        events[2] = u64::from(event.ei_drained);
                        events[3] = u64::from(event.fifo_activity);
                        events[4] = event.frame.map_or(0, |frame| 1 + u64::from(frame.overrun));
                    }
                }
                4 => events[0] = u64::from(chip.tick(value & 1 != 0).fifo_activity),
                5 => events[0] = u64::from(chip.push_ei(channel % 13, value)),
                6 => events[0] = u64::from(chip.pop_eo(channel % 4).unwrap_or(0)),
                _ => chip.set_audlock(value.trailing_zeros() >= 2),
            }
            events[5] = u64::from(chip.fifo_errors());
            assert_eq!(chip.fifo_dma_requests(), chip.state().fifo_request_mask());
            let mut wire = Wire {
                words: [0; DsppState::WIRE_LEN],
                len: 0,
            };
            chip.state().put(&mut wire);
            for event in events {
                digest = xxh64(digest, &event.to_le_bytes());
            }
            digest = xxh64(digest, &wire.words);
        }
    }
    digest
}

// The OP_MASK correction changes which operands these programs consume.
// Each batch must also agree with single ticks before it enters the digest.
#[test]
fn random_programs_keep_every_event_and_saved_byte() {
    assert_eq!(random_programs_digest(), 0x2742_5a33_2ed1_446c);
}
