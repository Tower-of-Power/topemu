// SPDX-License-Identifier: MPL-2.0
//! Architectural comparisons against Exact. NOP spacing removes continued
//! ALU and indexed-store races from the generated comparisons.

use top_jrisc::{
    Bus, Cpu, Kind, PlayAccess, PlayCache, PlayMemory, PlayReply, PlayStep, Request, Variant,
};

const NOP: u16 = ins(57, 0, 0);

const fn ins(op: u16, a: u16, b: u16) -> u16 {
    (op << 10) | (a << 5) | b
}

#[derive(Default)]
struct Memory;

impl Bus for Memory {
    fn access(&mut self, now: u64, request: Request) -> Option<u64> {
        assert_eq!(request.kind, Kind::Read);
        (now >= 10).then_some(0xfedc_ba98)
    }

    fn local(&mut self, _: u64, _: Request) -> u64 {
        unreachable!("no device accesses in the vectors");
    }
}

impl PlayMemory for Memory {
    fn transfer(&mut self, _: &mut Cpu, access: PlayAccess) -> PlayReply {
        assert_eq!(access.kind, Kind::Read);
        PlayReply {
            data: 0xfedc_ba98,
            clocks: 8,
        }
    }
}

fn cpu(variant: Variant, words: &[u16]) -> Cpu {
    let mut cpu = Cpu::new(variant);
    for (row, pair) in (0..).zip(words.chunks(2)) {
        let value = u32::from(pair[0]) << 16 | u32::from(*pair.get(1).unwrap_or(&NOP));
        assert!(cpu.write_local(variant.sram_base() + 4 * row, value));
    }
    assert!(cpu.write_local(variant.control_base() + 20, 1));
    cpu
}

fn compare(mut exact: Cpu, end: u32, seed: u32) {
    let mut plain = Memory;
    let mut play = Memory;
    let mut fast = Cpu::from_state(exact.state()).unwrap();
    let mut reached = false;
    for _ in 0..8000 {
        if exact
            .tick(&mut plain, false)
            .issue
            .is_some_and(|issue| issue.pc == end)
        {
            reached = true;
            break;
        }
    }
    assert!(reached, "Exact never reached the sentinel, seed {seed}");
    for _ in 0..8000 {
        if fast.pc() == end {
            break;
        }
        assert!(matches!(
            fast.play_step(&mut play),
            PlayStep::Retired { .. }
        ));
    }
    assert_eq!(fast.pc(), end);
    assert!(fast.play_ready());
    for bank in 0..=1 {
        assert_eq!(
            exact.registers(bank),
            fast.registers(bank),
            "seed {seed}, bank {bank}"
        );
    }
    assert_eq!(exact.flags(), fast.flags(), "seed {seed}, FLAGS");
    assert_eq!(exact.accumulator(), fast.accumulator(), "seed {seed}, ACC");
    assert_eq!(exact.remainder(), fast.remainder(), "seed {seed}, REMAIN");
    let variant = exact.variant();
    for offset in (0..variant.sram_size()).step_by(4) {
        let address = variant.sram_base() + offset;
        assert_eq!(
            exact.read_local(address),
            fast.read_local(address),
            "seed {seed}, SRAM {address:#x}"
        );
    }
}

fn random(seed: &mut u32) -> u16 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    let [a, b, ..] = seed.to_le_bytes();
    u16::from_le_bytes([a, b])
}

#[test]
fn generated_programs_match_at_an_instruction_boundary() {
    for variant in [Variant::Gpu, Variant::Dsp] {
        for seed in [1, 0x1234, 0xabad_2701, 0xcafe_f00d] {
            let mut rng = seed;
            let mut words = Vec::new();
            for _ in 0..45 {
                let a = 1 + random(&mut rng) % 12;
                let b = 1 + random(&mut rng) % 12;
                match random(&mut rng) % 12 {
                    0 => words.extend([ins(38, 0, b), random(&mut rng), random(&mut rng)]),
                    1 => words.extend([ins(53, 2, 0), ins(35, 7, b), ins(35, 9, b)]),
                    2 => words.extend([ins(21, a, b), NOP, ins(0, b, b)]),
                    3 => words.extend([ins(36, a, b), NOP, ins(37, b, a)]),
                    4 => words.extend([ins(18, a, b), NOP, ins(20, a, b), ins(19, 0, b)]),
                    5 => words.extend([ins(47, 16, b), NOP, ins(41, 16, a)]),
                    6 => words.extend([ins(49, 3, b), NOP, NOP, NOP, ins(43, 3, a)]),
                    7 => words.extend([ins(61, 20, b), NOP, NOP, NOP, ins(59, 20, a)]),
                    8 => words.extend([ins(54, a, b), NOP, NOP, NOP, ins(0, b, b)]),
                    _ => words.push(ins(random(&mut rng) % 18, a, b)),
                }
                words.extend([NOP; 5]);
            }
            let end = variant.sram_base() + 2 * u32::try_from(words.len()).unwrap();
            words.extend([NOP; 6]);
            let mut exact = cpu(variant, &words);
            exact.set_register(0, 14, variant.sram_base() + 0x800);
            exact.set_register(0, 15, variant.sram_base() + 0x900);
            exact.set_register(0, 16, variant.sram_base() + 0xa00);
            exact.set_register(0, 20, 12);
            assert!(exact.write_local(variant.control_base() + 4, 3));
            assert!(exact.write_local(variant.control_base() + 8, 0x800));
            compare(exact, end, seed);
        }
    }
}

#[test]
fn adjacent_external_load_wins_over_a_write_only_move() {
    let variant = Variant::Gpu;
    let mut exact = cpu(
        variant,
        &[
            ins(41, 1, 2),
            ins(35, 9, 2),
            ins(34, 2, 3),
            NOP,
            NOP,
            NOP,
            NOP,
        ],
    );
    exact.set_register(0, 1, 0x4000);
    compare(exact, variant.sram_base() + 12, 0);
}

#[test]
fn turns_match_retirement_across_a_rewritten_branch_loop() {
    for chip in [Variant::Gpu, Variant::Dsp] {
        let start = chip.sram_base();
        let init = ins(35, 1, 1);
        let mut single = cpu(chip, &[init, ins(2, 1, 1), ins(53, 30, 0), NOP]);
        let mut batched = Cpu::from_state(single.state()).unwrap();
        let mut cache = PlayCache::default();
        for (until, step) in [(1, 7), (8, 3), (33, 5), (64, 9), (111, 1)] {
            batched.play_run(until, &mut cache, &mut Memory);
            while single.now() < until {
                assert!(matches!(
                    single.play_step(&mut Memory),
                    PlayStep::Retired { .. }
                ));
            }
            assert_eq!(batched.state(), single.state(), "{chip:?}, through {until}");
            let row = u32::from(init) << 16 | u32::from(ins(2, step, 1));
            assert!(single.write_local(start, row));
            assert!(batched.write_local(start, row));
        }
    }
}

#[test]
fn a_turn_yields_to_irq_after_consuming_the_old_register_bank() {
    for chip in [Variant::Gpu, Variant::Dsp] {
        let base = chip.sram_base();
        let mut cpu = cpu(chip, &[ins(47, 1, 2), ins(35, 7, 5), ins(35, 9, 6), NOP]);
        cpu.set_register(0, 1, chip.control_base());
        cpu.set_register(0, 2, 0x4010); // Select bank 1 and enable IRQ0.
        cpu.set_register(0, 31, base + 0x804);
        cpu.assert_irq(0);
        cpu.play_step(&mut Memory);
        assert_eq!(cpu.pc(), base + 2);

        cpu.play_run(64, &mut PlayCache::default(), &mut Memory);
        assert_eq!(cpu.pc(), base + 4);
        assert_eq!(cpu.registers(0)[5], 7);
        assert_eq!(cpu.registers(1)[5], 0);
        assert_eq!(cpu.registers(0)[6], 0);
        assert_eq!(cpu.registers(1)[6], 0);
        assert_play_irq_entry(&mut cpu, base + 2);
    }
}

#[test]
fn a_turn_yields_to_irq_when_the_mac_chain_ends() {
    for chip in [Variant::Gpu, Variant::Dsp] {
        let base = chip.sram_base();
        let mut cpu = cpu(
            chip,
            &[ins(18, 1, 2), ins(20, 1, 2), ins(19, 0, 3), ins(35, 9, 6)],
        );
        assert!(cpu.write_local(chip.control_base(), 0x10)); // Enable IRQ0.
        cpu.set_register(0, 31, base + 0x804);
        cpu.play_step(&mut Memory); // IMULTN opens the MAC chain.
        cpu.assert_irq(0);

        cpu.play_run(64, &mut PlayCache::default(), &mut Memory);
        assert_eq!(cpu.pc(), base + 6); // IMACN and RESMAC retire, MOVEQ does not.
        assert_eq!(cpu.registers(0)[6], 0);
        assert_play_irq_entry(&mut cpu, base + 4);
    }
}

fn assert_play_irq_entry(cpu: &mut Cpu, stacked_pc: u32) {
    let base = cpu.variant().sram_base();
    assert!(matches!(
        cpu.play_step(&mut Memory),
        PlayStep::Retired { .. }
    ));
    assert_eq!(cpu.pc(), base);
    assert_ne!(cpu.flags() & 8, 0);
    assert_eq!(cpu.read_local(base + 0x800), Some(stacked_pc));
}

#[test]
fn a_turn_stops_before_gpu_device_io() {
    let mut gpu = cpu(Variant::Gpu, &[ins(35, 13, 2), ins(47, 1, 2), NOP]);
    gpu.set_register(0, 1, 0xf0_2238);
    gpu.play_run(100, &mut PlayCache::default(), &mut Memory);
    assert_eq!(gpu.now(), 1);
    assert_eq!(gpu.pc(), Variant::Gpu.sram_base() + 2);
    assert_eq!(gpu.registers(0)[2], 13);
}

#[test]
fn a_stable_blitter_poll_skips_whole_iterations() {
    struct Poll(u32);

    impl PlayMemory for Poll {
        fn stable_local_read(&self, address: u32, _: top_jrisc::Width) -> bool {
            address == 0xf0_2238
        }

        fn repeat_stamp(&self, _: u64) -> Option<[Option<u32>; 2]> {
            Some([None; 2])
        }

        fn transfer(&mut self, _: &mut Cpu, access: PlayAccess) -> PlayReply {
            assert_eq!(access.address, 0xf0_2238);
            assert_eq!(access.kind, Kind::Read);
            self.0 += 1;
            PlayReply::default()
        }
    }

    // BTST #0,R30; JR NZ-clear to BTST; LOAD (R1),R30 in the delay slot.
    let mut plain = cpu(
        Variant::Gpu,
        &[ins(13, 0, 30), ins(53, 30, 2), ins(41, 1, 30)],
    );
    plain.set_register(0, 1, 0xf0_2238);
    let mut skipped = Cpu::from_state(plain.state()).unwrap();
    let mut reference = Poll(0);
    let mut fast = Poll(0);
    let mut cache = PlayCache::default();
    while plain.now() < 1024 {
        plain.play_step(&mut reference);
    }
    skipped.play_run(1024, &mut cache, &mut fast);
    assert_eq!(skipped.state(), plain.state());
    assert!(reference.0 > 100 && fast.0 <= 3);
}

struct TrackedMemory {
    dram: [u32; 64],
    sram_writes: Vec<(u32, u32)>,
    transfers: Vec<(u32, Kind, u64)>,
}

impl Default for TrackedMemory {
    fn default() -> Self {
        Self {
            dram: [0; 64],
            sram_writes: Vec::new(),
            transfers: Vec::new(),
        }
    }
}

impl PlayMemory for TrackedMemory {
    fn quiet_operand(&self, address: u32, _width: top_jrisc::Width, _kind: Kind) -> bool {
        address < 0x100
    }

    fn repeat_stamp(&self, _: u64) -> Option<[Option<u32>; 2]> {
        Some([Some(0), None])
    }

    fn transfer(&mut self, _: &mut Cpu, access: PlayAccess) -> PlayReply {
        self.transfers
            .push((access.address, access.kind, access.data));
        let idx = ((access.address >> 2) as usize) & 63;
        if access.kind == Kind::Write {
            let [b0, b1, b2, b3, ..] = access.data.to_le_bytes();
            self.dram[idx] = u32::from_le_bytes([b0, b1, b2, b3]);
            PlayReply { data: 0, clocks: 4 }
        } else {
            PlayReply {
                data: u64::from(self.dram[idx]),
                clocks: 6,
            }
        }
    }

    fn sram_write(&mut self, address: u32, value: u32) {
        self.sram_writes.push((address, value));
    }
}

fn load_program_with_endian(variant: Variant, words: &[u16], big_inst: bool) -> Cpu {
    let mut cpu = Cpu::new(variant);
    let end_value = if variant == Variant::Gpu { 3 } else { 1 } | if big_inst { 4 } else { 0 };
    assert!(cpu.write_local(variant.control_base() + 12, end_value));
    for (row, pair) in (0_u32..).zip(words.chunks(2)) {
        let first = u32::from(pair[0]);
        let second = u32::from(*pair.get(1).unwrap_or(&NOP));
        let value = if big_inst {
            (first << 16) | second
        } else {
            (second << 16) | first
        };
        assert!(cpu.write_local(variant.sram_base() + 4 * row, value));
    }
    assert!(cpu.write_local(variant.control_base() + 20, 1));
    cpu
}

fn generated_sram_program(rng: &mut u32) -> Vec<u16> {
    const ALU_OPS: [u16; 36] = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 22, 23, 24, 25,
        26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36,
    ];
    let mut words = Vec::new();
    // Emit a mixed sequence of pure ALU, shifts, moves, MOVEI, SRAM loads and
    // stores, boundary ops (LOADW/STOREW/MMULT), and conditional branches.
    for idx in 0..48 {
        let a = 1 + random(rng) % 10;
        let b = 1 + random(rng) % 10;
        match idx % 12 {
            0 => words.extend([ins(38, 0, b), random(rng), random(rng)]),
            1 => words.extend([ins(47, 16, b), ins(41, 16, a)]),
            2 => words.extend([ins(49, 2, b), ins(43, 2, a)]),
            3 => words.extend([ins(50, 3, b), ins(44, 3, a)]),
            4 => words.extend([ins(60, 17, b), ins(58, 17, a)]),
            5 => words.extend([ins(61, 17, b), ins(59, 17, a)]),
            6 => words.extend([ins(18, a, b), ins(20, a, b), ins(19, 0, b)]),
            7 => words.extend([ins(37, a, b), ins(51, 0, a), ins(55, a, b)]),
            8 => words.extend([ins(56, a, b), ins(62, a, b), ins(63, a, b)]),
            9 => {
                let cc = random(rng) % 4;
                words.extend([ins(53, 2, cc), ins(2, 1, b), ins(35, 5, a)]);
            }
            10 => words.extend([ins(46, 16, b), ins(40, 16, a), ins(54, 1, b)]),
            _ => words.push(ins(ALU_OPS[usize::from(random(rng)) % ALU_OPS.len()], a, b)),
        }
    }
    let loop_top = words.len();
    words.extend([
        ins(2, 1, 1),   // ADDQ #1,r1
        ins(47, 16, 1), // STORE r1,(r16)
        ins(41, 16, 2), // LOAD (r16),r2
        ins(0, 2, 3),   // ADD r2,r3
        ins(6, 1, 12),  // SUBQ #1,r12
    ]);
    let offset = loop_top.wrapping_sub(words.len() + 1) & 31;
    words.extend([ins(53, u16::try_from(offset).unwrap(), 1), NOP]);
    words.extend([ins(53, 31, 0), NOP]); // JR self; NOP
    words
}

#[test]
fn sram_blocks_match_single_step_across_generated_programs() {
    for variant in [Variant::Gpu, Variant::Dsp] {
        for big_inst in [true, false] {
            for bank in [0_u32, 1] {
                let mut rng = 0x51a7_900d_u32
                    ^ u32::from(variant == Variant::Dsp)
                    ^ (u32::from(big_inst) << 4)
                    ^ (bank << 8);
                let words = generated_sram_program(&mut rng);
                let mut single = load_program_with_endian(variant, &words, big_inst);
                if bank == 1 {
                    assert!(single.write_local(variant.control_base(), 1 << 14));
                }
                for reg_bank in 0..=1 {
                    for reg in 0..14_u8 {
                        single.set_register(reg_bank, reg, u32::from(reg) * 0x1020_3041 + 7);
                    }
                    single.set_register(reg_bank, 12, 12);
                    single.set_register(reg_bank, 14, variant.sram_base() + 0x700);
                    single.set_register(reg_bank, 15, variant.sram_base() + 0x740);
                    single.set_register(reg_bank, 16, variant.sram_base() + 0x780);
                    single.set_register(reg_bank, 17, 8);
                }
                assert!(single.write_local(variant.control_base() + 4, 3));
                assert!(single.write_local(variant.control_base() + 8, 0x700));
                let mut batched = Cpu::from_state(single.state()).unwrap();

                let mut single_mem = TrackedMemory::default();
                let mut batched_mem = TrackedMemory::default();
                let mut cache = PlayCache::default();
                let mut until = 0_u64;
                for step in [1_u64, 2, 3, 5, 11, 29, 64, 128, 256] {
                    until += step;
                    batched.play_run(until, &mut cache, &mut batched_mem);
                    while single.now() < until {
                        assert!(matches!(
                            single.play_step(&mut single_mem),
                            PlayStep::Retired { .. }
                        ));
                    }
                    assert_eq!(
                        batched.state(),
                        single.state(),
                        "{variant:?} big_inst={big_inst} bank={bank} until={until}"
                    );
                    assert_eq!(batched_mem.sram_writes, single_mem.sram_writes);
                    assert_eq!(batched_mem.transfers, single_mem.transfers);
                }
            }
        }
    }
}

#[test]
fn sram_block_invalidates_on_self_modifying_store_and_host_write() {
    for variant in [Variant::Gpu, Variant::Dsp] {
        let base = variant.sram_base();
        // Loop modifies its own ADDQ #1,r1 at row 0 to ADDQ #7,r1 via STORE.
        let add1 = ins(2, 1, 1);
        let add7 = ins(2, 7, 1);
        let store = ins(47, 2, 3);
        let words = [add1, store, ins(53, 29, 0), NOP];
        let mut single = cpu(variant, &words);
        single.set_register(0, 2, base);
        single.set_register(0, 3, (u32::from(add7) << 16) | u32::from(store));
        let mut batched = Cpu::from_state(single.state()).unwrap();
        let mut single_mem = TrackedMemory::default();
        let mut batched_mem = TrackedMemory::default();
        let mut cache = PlayCache::default();

        batched.play_run(64, &mut cache, &mut batched_mem);
        while single.now() < 64 {
            assert!(matches!(
                single.play_step(&mut single_mem),
                PlayStep::Retired { .. }
            ));
        }
        assert_eq!(batched.state(), single.state());
        assert_eq!(batched_mem.sram_writes, single_mem.sram_writes);
        // First iteration added 1, subsequent iterations added 7 each.
        assert!(batched.registers(0)[1] > 1 + 7 * 4);

        // Host write replaces ADDQ #7,r1 with ADDQ #3,r1; both play_run's
        // BlockCache row check and play_step_cached must observe the rewrite.
        let rewritten = (u32::from(ins(2, 3, 1)) << 16) | u32::from(store);
        assert!(single.write_local(base, rewritten));
        assert!(batched.write_local(base, rewritten));
        let next_until = batched.now() + 48;
        batched.play_run(next_until, &mut cache, &mut batched_mem);
        while single.now() < next_until {
            assert!(matches!(
                single.play_step(&mut single_mem),
                PlayStep::Retired { .. }
            ));
        }
        assert_eq!(batched.state(), single.state());
        assert_eq!(batched_mem.sram_writes, single_mem.sram_writes);

        // Second host write: ADDQ #5,r1; play_step_cached must also see it.
        let rewritten_step = (u32::from(ins(2, 5, 1)) << 16) | u32::from(store);
        assert!(single.write_local(base, rewritten_step));
        assert!(batched.write_local(base, rewritten_step));
        for _ in 0..8 {
            assert_eq!(
                batched.play_step_cached(&mut cache, &mut batched_mem),
                single.play_step(&mut single_mem)
            );
            assert_eq!(batched.state(), single.state());
        }
    }
}

#[test]
fn sram_block_matches_scalar_across_external_load_overwrite_and_sync_points() {
    // 1. Block hits a quiet DRAM LOAD followed by an adjacent WAW MOVEQ overwrite,
    //    then a local device STORE sync point.
    let base = Variant::Gpu.sram_base();
    let words = [
        ins(2, 5, 4),  // ADDQ #5,r4
        ins(41, 1, 2), // LOAD (r1),r2 (external DRAM $20)
        ins(35, 9, 2), // MOVEQ #9,r2 (overwritten by external load)
        ins(34, 2, 3), // MOVE r2,r3
        ins(47, 5, 3), // STORE r3,(r5) -> local blitter register (sync point)
        NOP,
    ];
    let mut single = cpu(Variant::Gpu, &words);
    single.set_register(0, 1, 0x20);
    single.set_register(0, 5, 0xf0_2238);
    let mut batched = Cpu::from_state(single.state()).unwrap();
    let mut single_mem = TrackedMemory::default();
    single_mem.dram[0x20 / 4] = 0xdead_beef;
    let mut batched_mem = TrackedMemory::default();
    batched_mem.dram[0x20 / 4] = 0xdead_beef;
    let mut cache = PlayCache::default();

    let stop = batched.play_run(200, &mut cache, &mut batched_mem);
    assert_eq!(stop, top_jrisc::PlayStop::LocalDevice);
    assert_eq!(batched.pc(), base + 8);
    while single.pc() != base + 8 {
        assert!(matches!(
            single.play_step(&mut single_mem),
            PlayStep::Retired { .. }
        ));
    }
    assert_eq!(batched.state(), single.state());
    assert_eq!(batched.registers(0)[2], 0xdead_beef);
    assert_eq!(batched.registers(0)[3], 0xdead_beef);

    // 2. Block hitting a control-register store stops with PlayStop::Control.
    let mut ctrl_cpu = cpu(Variant::Dsp, &[ins(2, 1, 1), ins(47, 2, 1), NOP]);
    ctrl_cpu.set_register(0, 2, Variant::Dsp.control_base());
    let stop = ctrl_cpu.play_run(100, &mut cache, &mut batched_mem);
    assert_eq!(stop, top_jrisc::PlayStop::Control);
    assert_eq!(ctrl_cpu.pc(), Variant::Dsp.sram_base() + 2);
    assert_eq!(ctrl_cpu.registers(0)[1], 1);
}
