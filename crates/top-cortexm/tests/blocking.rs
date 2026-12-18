// SPDX-License-Identifier: MPL-2.0
//! Restartable `Blocked`: a bus that blocks any one access of an instruction must leave the
//! registers, flags, IT state and cycle counter as they were, and a retry must complete exactly
//! as an unblocked run does (header, "Memory system" note 3).

mod common;

use common::{CODE, Mem, RAM, boot};
use top_cortexm::{Cpu, Profile, Stop};

fn image(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// Blocks call number `k` of the instruction at the current PC and checks the rules.
fn check_block(cpu: &Cpu, mem: &Mem, k: usize, reference: &(Cpu, Mem, Result<u32, Stop>)) {
    let mut c = cpu.clone();
    let mut m = mem.clone();
    m.calls = 0;
    m.block_at = Some(k);
    let before = *c.state();
    assert_eq!(
        c.step(&mut m),
        Err(Stop::Blocked),
        "call {k} at pc {:#x}",
        before.r[15]
    );
    assert_eq!(
        *c.state(),
        before,
        "a blocked step changed the state (call {k})"
    );
    assert_eq!(c.cycles(), before.cycles);
    let again = c.step(&mut m);
    assert_eq!(again, reference.2, "retry result (call {k})");
    assert_eq!(c.state(), reference.0.state(), "retry state (call {k})");
    assert!(m.ram == reference.1.ram, "retry memory (call {k})");
}

/// Blocks every access of every instruction of a program, once at a time.
fn block_everywhere(image: &[u8]) {
    let (mut cpu, mut mem) = boot(image, Profile::M4);
    loop {
        mem.log.clear();
        let mut rcpu = cpu.clone();
        let mut rmem = mem.clone();
        rmem.calls = 0;
        let result = rcpu.step(&mut rmem);
        let reference = (rcpu, rmem, result);
        for k in 0..reference.1.calls {
            check_block(&cpu, &mem, k, &reference);
        }
        let done = reference.2.is_err();
        (cpu, mem) = (reference.0, reference.1);
        if done {
            assert_eq!(reference.2, Err(Stop::Bkpt(0)));
            return;
        }
    }
}

macro_rules! everywhere {
    ($test:ident, $name:literal) => {
        #[test]
        fn $test() {
            block_everywhere(include_bytes!(concat!(
                "../../../testroms/a2600/elf/core/",
                $name,
                ".thumb"
            )));
        }
    };
}

everywhere!(every_access_of_t0_alu, "t0_alu");
everywhere!(every_access_of_t0_mem, "t0_mem");
everywhere!(every_access_of_t0_branch, "t0_branch");
everywhere!(every_access_of_t0_sys, "t0_sys");
everywhere!(every_access_of_t1_dp, "t1_dp");
everywhere!(every_access_of_t1_mem, "t1_mem");
everywhere!(every_access_of_t1_it, "t1_it");
everywhere!(every_access_of_t1_timing, "t1_timing");

/// One instruction at `CODE` followed by `BKPT`, with the setup applied to both runs.
fn single(words: &[u16], setup: impl Fn(&mut Cpu, &mut Mem)) -> (Cpu, Mem) {
    let mut bytes = image(words);
    bytes.extend_from_slice(&image(&[0xBE00]));
    let (mut cpu, mut mem) = boot(&bytes, Profile::M4);
    setup(&mut cpu, &mut mem);
    (cpu, mem)
}

fn block_and_retry(cpu: &Cpu, mem: &Mem, k: usize) -> (Cpu, Mem) {
    let mut c = cpu.clone();
    let mut m = mem.clone();
    m.calls = 0;
    m.block_at = Some(k);
    let before = *c.state();
    assert_eq!(c.step(&mut m), Err(Stop::Blocked));
    assert_eq!(*c.state(), before);
    c.step(&mut m).expect("the retry completes");
    (c, m)
}

#[test]
fn ldm_blocked_on_its_second_read() {
    // ldm r4!, {r0, r1, r2, r3}
    let (cpu, mem) = single(&[0xCC0F], |cpu, mem| {
        cpu.set_register(4, RAM + 0x400);
        for i in 0..4 {
            mem.put_word(RAM + 0x400 + 4 * i, 11 + i);
        }
    });
    // Calls: 0 is the fetch, 1 the first read, 2 the second read.
    let (c, _) = block_and_retry(&cpu, &mem, 2);
    assert_eq!(&c.registers()[0..4], &[11, 12, 13, 14]);
    assert_eq!(c.registers()[4], RAM + 0x410);
    assert_eq!(c.cycles(), 5);
}

#[test]
fn pop_with_pc_blocked_on_its_second_read() {
    // pop {r0, r1, pc}, bkpt, bkpt #1
    let (cpu, mem) = single(&[0xBD03, 0xBE01], |cpu, mem| {
        cpu.set_register(13, RAM + 0x800);
        mem.put_word(RAM + 0x800, 10);
        mem.put_word(RAM + 0x804, 20);
        mem.put_word(RAM + 0x808, (CODE + 2) | 1);
    });
    let (c, _) = block_and_retry(&cpu, &mem, 2);
    assert_eq!(&c.registers()[0..2], &[10, 20]);
    assert_eq!(c.registers()[13], RAM + 0x80C);
    assert_eq!(c.registers()[15], CODE + 2);
    assert_eq!(c.cycles(), 1 + 3 + 3);
}

#[test]
fn ldrd_blocked_on_its_second_read() {
    // ldrd r2, r3, [r4]
    let (cpu, mem) = single(&[0xE9D4, 0x2300], |cpu, mem| {
        cpu.set_register(4, RAM + 0x400);
        mem.put_word(RAM + 0x400, 0xAAAA_0001);
        mem.put_word(RAM + 0x404, 0xBBBB_0002);
    });
    // Calls: two fetches, then the two reads.
    let (c, _) = block_and_retry(&cpu, &mem, 3);
    assert_eq!(&c.registers()[2..4], &[0xAAAA_0001, 0xBBBB_0002]);
    assert_eq!(c.cycles(), 3);
}

#[test]
fn bl_blocked_on_its_second_halfword() {
    // bl .+0xe, five padding halfwords, bkpt at +0xe: the BL reaches it with LR set.
    let (cpu, mem) = single(&[0xF000, 0xF805, 0, 0, 0, 0, 0], |_, _| {});
    let (c, _) = block_and_retry(&cpu, &mem, 1);
    assert_eq!(c.registers()[14], (CODE + 4) | 1);
    assert_eq!(c.registers()[15], CODE + 0xE);
    assert_eq!(c.cycles(), 4);
}

#[test]
fn stm_and_push_blocked_midway_complete_to_the_same_memory() {
    // stm r4!, {r0, r1, r2}
    let (cpu, mem) = single(&[0xC407], |cpu, _| {
        cpu.set_register(4, RAM + 0x400);
        cpu.set_register(0, 1);
        cpu.set_register(1, 2);
        cpu.set_register(2, 3);
    });
    let (c, m) = block_and_retry(&cpu, &mem, 2);
    assert_eq!(
        [
            m.word(RAM + 0x400),
            m.word(RAM + 0x404),
            m.word(RAM + 0x408)
        ],
        [1, 2, 3]
    );
    assert_eq!(c.registers()[4], RAM + 0x40C);
    // push {r0, r1, r2, r3}
    let (cpu, mem) = single(&[0xB40F], |cpu, _| {
        for (r, value) in (0..4).zip(100..) {
            cpu.set_register(r, value);
        }
    });
    let (c, m) = block_and_retry(&cpu, &mem, 3);
    assert_eq!(c.registers()[13], common::SP0 - 16);
    assert_eq!(m.word(common::SP0 - 16), 100);
    assert_eq!(m.word(common::SP0 - 4), 103);
}

#[test]
fn a_blocked_fetch_retires_nothing() {
    let (mut cpu, mut mem) = single(&[0x2001], |_, _| {});
    mem.block_at = Some(0);
    let before = *cpu.state();
    assert_eq!(cpu.step(&mut mem), Err(Stop::Blocked));
    assert_eq!(*cpu.state(), before);
    assert_eq!(cpu.step(&mut mem), Ok(1));
    assert_eq!(cpu.registers()[0], 1);
}
