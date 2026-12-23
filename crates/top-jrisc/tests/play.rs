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
