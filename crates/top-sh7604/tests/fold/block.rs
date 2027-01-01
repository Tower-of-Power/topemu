// SPDX-License-Identifier: MPL-2.0
//! The cached block interpreter against the phase loop.
//!
//! One core runs with blocks, the other with every fast path off. Both stop
//! at the same random times and step counts, and their whole state, cache and
//! bus must be equal at each of those cuts.
use super::*;

/// The phase counters have no block form.
const AVAILABLE: bool = !cfg!(feature = "phase-measurement");
/// The instruction that the self-modifying programs write: ADD #1,R0. The
/// program adds to it, so each store leaves another legal ADD.
const PATCH: u32 = 0x7001;

/// As in the other random tests, the environment can ask for more.
fn seeds(default: u32) -> u32 {
    std::env::var("SH2_FUZZ_SEEDS").map_or(default, |value| {
        value.parse().expect("SH2_FUZZ_SEEDS count")
    })
}

fn block_copy(cpu: &Sh7604, mask: Option<FetchMask>) -> Sh7604 {
    let mut copy = copy_masked(cpu, mask);
    assert_eq!(copy.set_blocks(true), AVAILABLE);
    copy
}

#[derive(Default)]
struct Totals {
    retired: u64,
    interrupts: u32,
    #[cfg(feature = "fold-coverage")]
    count: top_sh7604::FoldCoverage,
}
impl Totals {
    fn add(&mut self, cpu: &mut Sh7604, before: u64) {
        self.retired += cpu.retired() - before;
        self.interrupts += u32::from(cpu.last_interrupt().is_some());
        #[cfg(feature = "fold-coverage")]
        {
            let count = cpu.take_fold_coverage();
            let total = &mut self.count;
            total.blocks_built += count.blocks_built;
            total.block_chains += count.block_chains;
            total.block_instructions += count.block_instructions;
            total.block_budget += count.block_budget;
            total.block_target_exits += count.block_target_exits;
            total.block_guard_exits += count.block_guard_exits;
            total.block_unsupported += count.block_unsupported;
        }
    }
    /// Blocks ran, and every reason to leave one came up.
    #[cfg(feature = "fold-coverage")]
    fn check(&self, share: u64) {
        let count = &self.count;
        println!(
            "{} retired, {} in blocks; {count:?}",
            self.retired, count.block_instructions
        );
        assert!(count.blocks_built > 0);
        assert!(count.block_chains > 0);
        assert!(count.block_budget > 0);
        assert!(count.block_target_exits > 0);
        assert!(count.block_guard_exits > 0);
        assert!(count.block_unsupported > 0);
        assert!(count.block_instructions * 100 >= self.retired * share);
    }
    #[cfg(not(feature = "fold-coverage"))]
    fn check(&self, _: u64) {
        assert!(self.retired > 0);
    }
}

/// Run both cores through the same cuts. `x` chooses the cuts and the pins.
fn compare(
    start: &Sh7604,
    bus: &Ram,
    mask: Option<FetchMask>,
    mut x: u32,
    cuts: u32,
    context: &str,
    totals: &mut Totals,
) {
    let mut cpu = block_copy(start, mask);
    let mut copy = general_copy(start, mask);
    let (mut bus, mut peer) = (bus.clone(), bus.clone());
    let mut irl = INPUTS.irl;
    let mut nmi = INPUTS.nmi;
    let pins = lcg(&mut x);
    for cut in 0..cuts {
        if cut % 8 == 7 {
            copy = general_copy(&copy, mask);
            if pins & 1 != 0 {
                cpu = block_copy(&cpu, mask);
            }
        }
        let level = if pins & 2 == 0 || cut % 4 != 1 {
            15
        } else {
            (lcg(&mut x) & 15) as u8
        };
        // The edge may lie ahead, inside the span that the cores are given.
        if level != irl.level {
            irl = top_bus::Received {
                level,
                since: cpu.now() + u64::from(lcg(&mut x) % 300),
                edge_id: cut.into(),
            };
        }
        let high = pins & 4 == 0 || cut % 9 != 0;
        if nmi.level != u8::from(high) {
            nmi.level = u8::from(high);
            nmi.since = cpu.now();
            nmi.edge_id += u64::from(high == cpu.nmi_rising());
        }
        let inputs = Inputs { nmi, irl, ..INPUTS };
        let r = lcg(&mut x);
        let ticks = u64::from(r >> 4);
        let limit = Limit {
            until: match r & 3 {
                0 => u64::MAX,
                1 => cpu.now() + 7 * (ticks % 24) + ticks % 7,
                _ => cpu.now() + 7 * (ticks % 400) + ticks % 7,
            },
            steps: 1 + lcg(&mut x) % if r & 0xc == 0 { 24 } else { 700 },
        };
        // A reloaded core counts from zero.
        let (before, peer_before) = (cpu.retired(), copy.retired());
        let stop = cpu.run(&mut bus, &inputs, limit);
        let place = || format!("{context} cut {cut} {limit:?}");
        assert_eq!(stop, copy.run(&mut peer, &inputs, limit), "{}", place());
        assert_eq!(cpu.now(), copy.now(), "{}", place());
        assert_eq!(cpu.state().regs.pc, copy.state().regs.pc, "{}", place());
        assert_eq!(cpu.state().regs.r, copy.state().regs.r, "{}", place());
        assert_eq!(hash(&cpu), hash(&copy), "{}", place());
        assert_eq!(cpu.cache_data(), copy.cache_data(), "{}", place());
        let retired = (cpu.retired() - before, copy.retired() - peer_before);
        assert_eq!(retired.0, retired.1, "{}", place());
        assert_eq!(bus.bytes, peer.bytes, "{}", place());
        assert_eq!(bus.cycles, peer.cycles, "{}", place());
        assert_eq!(bus.pending, peer.pending, "{}", place());
        totals.add(&mut cpu, before);
    }
}

/// A program that stays inside the cache: two fifths register forms, loads
/// that mostly hit, a few stores, and branches with legal slots back to its
/// first word. R0 to R6 are data, R7 is the patch, R8 to R11 point into the
/// RAM and R12 to R14 belong to the timer handler.
#[allow(clippy::many_single_char_names)]
fn hot_program(x: &mut u32, patches: bool) -> [u16; 128] {
    const REGISTER: [u16; 32] = [
        0x300c, 0x3008, 0x2009, 0x200b, 0x200a, 0x2008, 0x6007, 0x6003, 0x3000, 0x3002, 0x3003,
        0x3006, 0x3007, 0x4011, 0x4015, 0x4010, 0x4000, 0x4001, 0x4021, 0x4004, 0x4005, 0x4024,
        0x4025, 0x4008, 0x4018, 0x600c, 0x600f, 0x6009, 0x600b, 0x600a, 0x300e, 0x0029,
    ];
    let mut slot = false;
    std::array::from_fn(|i| {
        let r = lcg(x);
        let n = ((r >> 4) % 7) as u16;
        let m = ((r >> 7) % 7) as u16;
        let p = [8, 11][(r >> 10) as usize & 1];
        let pick = (r >> 12) as usize;
        let imm = ((r >> 16) & 255) as u16;
        let in_slot = std::mem::take(&mut slot);
        let register = {
            let word = REGISTER[pick % 32];
            let rm = if word >> 12 == 4 || word == 0x0029 {
                0
            } else {
                m << 4
            };
            word | (n << 8) | rm
        };
        if i == 126 {
            return 0xaf80; // BRA to the first word
        }
        if i == 125 || i == 127 {
            return 0x0009;
        }
        match r % 100 {
            35..=44 => [0x7000, 0xe000][pick % 2] | (n << 8) | imm,
            45..=47 => [0x0009, 0x0008, 0x0018][pick % 3],
            48..=61 => [0x6002, 0x6001, 0x6000][pick % 3] | (n << 8) | (p << 4),
            62 => 0x6006 | (n << 8) | (p << 4),
            63..=66 => 0x5000 | (n << 8) | (p << 4) | (imm & 3),
            // Near the end the displacement would reach the handlers.
            67..=69 if i < 100 => [0xd000, 0x9000][pick % 2] | (n << 8) | (imm & 7),
            70..=71 => [0xc600, 0xc500, 0xc400][pick % 3] | (imm & 3),
            72..=74 => 0x2002 | ([8, 9][pick % 2] << 8) | (m << 4),
            75..=76 if patches => 0x2a71, // MOV.W R7,@R10
            77 if patches => 0x7701,
            78..=93 if !in_slot && (8..=117).contains(&i) => {
                let disp = if imm & 0xc0 == 0 {
                    0xf6 + (imm & 7)
                } else {
                    imm & 7
                };
                let word = [0x8900, 0x8b00, 0x8d00, 0x8f00][pick % 4];
                slot = word >= 0x8d00;
                word | disp
            }
            94..=97 if !in_slot && i <= 117 => {
                slot = true;
                0xa000 | (imm & 7)
            }
            _ => register,
        }
    })
}

/// A hot program behind a prelude that starts the free-running timer. Its
/// compare interrupt then arrives for ever, so the interrupt horizon is finite.
#[allow(clippy::too_many_lines)]
fn hot_machine(seed: u32, patches: bool, mask: Option<FetchMask>) -> (Sh7604, Ram, u32) {
    let mut x = seed.wrapping_mul(0x9e37_79b9);
    let words = hot_program(&mut x, patches);
    let mut bus = Ram::program(&words, seed & 2 == 0);
    let mut put = |at: usize, words: &[u16]| {
        for (i, word) in words.iter().enumerate() {
            bus.bytes[at + 2 * i..at + 2 * i + 2].copy_from_slice(&word.to_be_bytes());
        }
    };
    // Illegal instructions: step the return address over them.
    put(0x180, &[0x60f2, 0x7002, 0x2f02, 0x002b, 0x0009]);
    // The timer: read FTCSR, clear the compare flag, return.
    put(0x190, &[0x6ce0, 0x2ed0, 0x002b, 0x0009]);
    let compare = 0xe010 + (lcg(&mut x) & 63) as u16;
    let timer = if seed & 1 == 0 { 0xe005 } else { 0xe000 }; // IPRB priority
    put(
        0x1a0,
        &[
            0xe000, 0x8024, compare, 0x8025, // OCRA
            0xe001, 0x8021, // FTCSR.CCLRA
            timer, 0x8030, // IPRB
            0xe008, 0x8020, // TIER.OCIAE
            0x412b, 0x0009, // JMP @R1
        ],
    );
    for vector in 0..72 {
        let handler: u16 = if vector == 4 { 0x180 } else { 0x190 };
        put(0x200 + 4 * vector, &[0, handler]);
    }
    put(0, &[0, 0x1a0]);
    for byte in &mut bus.bytes[0x340..0x3e0] {
        *byte = lcg(&mut x).to_le_bytes()[0];
    }
    if let Some(mask) = mask {
        encipher(&mut bus, mask, 0x80..0x200);
    }
    let mut cpu = chip(true);
    cpu.set_fetch_mask(mask);
    step(&mut cpu, &mut bus, 2);
    let mut s = *cpu.state();
    for reg in &mut s.regs.r[..7] {
        *reg = lcg(&mut x) << 8 | lcg(&mut x) & 255;
    }
    s.regs.r[1] = 0x80;
    s.regs.r[2] = 0xffff_fe10;
    s.regs.r[3] = 0xffff_fe60;
    s.regs.r[7] = PATCH;
    let code = 0x80 + 2 * (lcg(&mut x) % 118);
    let way = (lcg(&mut x) & 3) << 10;
    s.regs.r[8] = 0x340 + (lcg(&mut x) & 0x1c);
    // Loads through this alias of the code compete for the sets of its lines.
    s.regs.r[11] = [0x360, 0x480][(lcg(&mut x) & 1) as usize] + (lcg(&mut x) & 0x1c);
    s.regs.r[9] = match lcg(&mut x) % 4 {
        0 => 0x2000_0380,
        1 => 0xc000_0340,
        2 if patches => 0x4000_0000 | code & !3, // purge the patched line
        _ => 0x3a0,
    };
    s.regs.r[10] = match lcg(&mut x) % 3 {
        0 => code,
        1 => 0x2000_0000 | code,
        _ => 0xc000_0000 | way | code,
    };
    s.regs.r[13] = 1;
    s.regs.r[14] = 0xffff_fe11;
    s.regs.r[15] = 0x400;
    s.regs.sr = lcg(&mut x) & 1;
    s.regs.gbr = 0x3a0;
    s.regs.vbr = 0x200;
    s.regs.pr = 0x80;
    cpu.load_scalars(&s);
    (cpu, bus, x)
}

fn compare_hot_programs(patches: bool, mask: Option<FetchMask>, share: u64) {
    let mut totals = Totals::default();
    for seed in 1..=seeds(48) {
        let (cpu, bus, x) = hot_machine(seed, patches, mask);
        compare(
            &cpu,
            &bus,
            mask,
            x,
            48,
            &format!("seed {seed}"),
            &mut totals,
        );
    }
    assert!(totals.interrupts > 0);
    totals.check(share);
}

#[test]
fn blocks_match_on_hot_programs() {
    compare_hot_programs(false, None, 20);
}
#[test]
fn masked_blocks_match_on_hot_programs() {
    compare_hot_programs(false, Some(PLACE_MASK), 20);
}
#[test]
fn blocks_match_on_programs_that_patch_themselves() {
    compare_hot_programs(true, None, 5);
}

#[test]
fn blocks_match_on_legal_programs() {
    for mask in [None, Some(PLACE_MASK)] {
        let mut totals = Totals::default();
        // Cached programs under the branch rule that blocks support.
        for seed in (2..=seeds(96)).step_by(2).filter(|seed| seed % 3 != 0) {
            let (mut cpu, mut bus, x) = legal_machine(seed);
            if let Some(mask) = mask {
                encipher(&mut bus, mask, 0x80..0x200);
                cpu.set_fetch_mask(Some(mask));
            }
            let context = format!("seed {seed}");
            compare(&cpu, &bus, mask, x, 32, &context, &mut totals);
        }
        totals.check(0);
    }
}

/// A loop that rewrites one of its own instructions in every pass.
fn patching_loop(place: u32, through: u32) -> (Sh7604, Ram) {
    let mut words = [0x0009_u16; 32];
    words[0] = 0x7701; // ADD #1,R7
    words[1] = 0x2a71; // MOV.W R7,@R10
    words[2] = 0x2960; // MOV.B R6,@R9
    for (i, word) in words.iter_mut().enumerate().take(24).skip(3) {
        *word = if i % 2 == 0 { 0x7201 } else { 0x323c };
    }
    words[place as usize] = 0x7101; // ADD #1,R1
    words[24] = 0xafe6; // BRA to the first word
    let mut bus = Ram::program(&words, false);
    let mut cpu = chip(true);
    step(&mut cpu, &mut bus, 2);
    let mut s = *cpu.state();
    let code = 0x80 + 2 * place;
    s.regs.r[6] = 1;
    s.regs.r[7] = 0x7100;
    s.regs.r[9] = 0x3a0;
    s.regs.r[10] = code;
    match through {
        0 => {}
        1 => s.regs.r[10] |= 0x2000_0000, // the cache keeps the old one
        2 => {
            // As before, but the loop purges the whole cache after it.
            s.regs.r[10] |= 0x2000_0000;
            s.regs.r[6] = 0x11;
            s.regs.r[9] = 0xffff_fe92;
        }
        _ => s.regs.r[10] |= 0xc000_0000 | (through - 3) << 10, // a way's data
    }
    s.regs.r[15] = 0x400;
    cpu.load_scalars(&s);
    (cpu, bus)
}

#[test]
fn a_block_follows_each_kind_of_store_into_its_bytes() {
    let mut totals = Totals::default();
    for through in 0..7 {
        let mut changed = 0;
        for place in 3..24 {
            let (cpu, bus) = patching_loop(place, through);
            let context = format!("place {place} through {through}");
            let seed = place * 7 + through;
            compare(&cpu, &bus, None, seed, 24, &context, &mut totals);
            // The loop must see its own writes, or this compares nothing.
            let (mut fast, mut ram) = (block_copy(&cpu, None), bus.clone());
            step(&mut fast, &mut ram, 8192);
            changed += u32::from(fast.state().regs.r[1] > 1024);
        }
        match through {
            0 | 2 => assert_eq!(changed, 21, "through {through}"),
            1 => assert_eq!(changed, 0, "through {through}"),
            _ => {}
        }
    }
    #[cfg(feature = "fold-coverage")]
    assert!(totals.count.blocks_built > 1000, "{:?}", totals.count);
    assert!(totals.retired > 0);
}

#[test]
fn blocks_start_off_and_refuse_the_other_branch_rule() {
    let mut cpu = chip(true);
    assert!(!cpu.blocks_enabled());
    assert_eq!(cpu.set_blocks(true), AVAILABLE);
    assert_eq!(cpu.blocks_enabled(), AVAILABLE);
    assert!(!cpu.set_blocks(false));
    assert!(!cpu.blocks_enabled());
    let config = Config {
        no_branch_overrun: true,
        ..CONFIG
    };
    let mut cpu = chip_with(config, true);
    assert!(!cpu.set_blocks(true));
    assert!(!cpu.blocks_enabled());
}

/// Without [`Sh7604::set_fast_paths`] the phase loop runs every instruction.
#[test]
fn blocks_need_the_fast_paths() {
    let (cpu, mut bus, _) = hot_machine(1, false, None);
    let mut cpu = block_copy(&cpu, None);
    cpu.set_fast_paths(false);
    step(&mut cpu, &mut bus, 4096);
    assert!(cpu.retired() > 100);
    #[cfg(feature = "fold-coverage")]
    assert_eq!(cpu.take_fold_coverage().block_chains, 0);
}
