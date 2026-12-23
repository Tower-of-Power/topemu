// SPDX-License-Identifier: MPL-2.0
//! The event-driven run loop leaves the state and output of single steps.

use alloc::{vec, vec::Vec};

use top_bus::{
    av::{FrameSink, PcmBatch, PixelCode, Span},
    guest::{
        GbaGuestFact, GbaMemoryWatch, GuestAccess, GuestDetail, GuestDiagnostic,
        GuestDiagnosticKind as Kind,
    },
};

use super::{cut, rom_cpu, setup};
use crate::gba::{Gba, GbaCut, GbaExt, GbaFieldExt, GbaStateExt, OWNER, System, board::Machine};

#[derive(Default, PartialEq, Eq)]
struct Output {
    pixels: Vec<(u16, u64, u32)>,
    pcm: Vec<(u64, [i16; 2])>,
}

impl FrameSink for Output {
    fn wants_pixels(&self) -> bool {
        true
    }

    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.pixels
            .extend(codes.iter().map(|code| (span.raster, span.start, code.0)));
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.pcm
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

/// Deterministic program source, independent of the host.
pub(in crate::gba) struct Random(pub(in crate::gba) u32);

impl Random {
    pub(in crate::gba) fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn pick(&mut self, from: &[u32]) -> u32 {
        from[self.next() as usize % from.len()]
    }
}

/// `MOV` and three `ORR`s that load `value` into `rd`.
fn load(words: &mut Vec<u32>, rd: u32, value: u32) {
    words.push(0xe3a0_0000 | rd << 12 | value & 0xff);
    for (byte, rotate) in [(1, 12), (2, 8), (3, 4)] {
        let imm = value >> (8 * byte) & 0xff;
        words.push(0xe380_0000 | rd << 16 | rd << 12 | rotate << 8 | imm);
    }
}

/// DISPCNT, DISPSTAT, BG and OBJ setup, sound, DMA0-3, timers, SIO,
/// IE, IF, WAITCNT and IME.
const IO: &[u32] = &[
    0x00, 0x04, 0x08, 0x0c, 0x10, 0x28, 0x4c, 0x50, 0x60, 0x62, 0x68, 0x72, 0x80, 0x82, 0x84, 0x88,
    0xa0, 0xa4, 0xb8, 0xc4, 0xd0, 0xdc, 0xdc, 0x100, 0x104, 0x108, 0x10c, 0x120, 0x128, 0x132,
    0x134, 0x200, 0x202, 0x204, 0x208,
];

/// Mostly the serial port, its interrupt and a timer.
pub(in crate::gba) const SERIAL_IO: &[u32] = &[
    0x100, 0x120, 0x120, 0x128, 0x128, 0x128, 0x12a, 0x134, 0x200, 0x204, 0x208,
];

/// An endless ARM loop of memory traffic and device writes.
pub(in crate::gba) fn program(seed: u32, io: &[u32]) -> Vec<u16> {
    const RAM: &[u32] = &[
        0x0200_0100,
        0x0300_0100,
        0x0500_0040,
        0x0600_0200,
        0x0601_0100,
        0x0700_0020,
        0x0800_0040,
        0x0a00_0040,
        0x0e00_0004,
        0x0400_0004,
        0x0400_0100,
        0x0400_0200,
    ];
    let mut random = Random(seed);
    let mut words = Vec::new();
    for channel in 0..4 {
        for (register, targets) in [(0xb0, RAM), (0xb4, &RAM[..6])] {
            load(&mut words, 1, random.pick(targets));
            load(&mut words, 0, 0x0400_0000 + register + 12 * channel);
            words.push(0xe580_1000);
        }
    }
    let top = words.len();
    while words.len() < top + 220 {
        match random.next() % 8 {
            0..=2 => {
                let offset = random.pick(io);
                let mut value = random.next();
                if matches!(offset, 0xb8 | 0xc4 | 0xd0 | 0xdc) {
                    // Short transfers, mostly enabled.
                    value = value & 0xfbff_000f | 0x8000_0001;
                }
                load(&mut words, 0, 0x0400_0000 + offset);
                load(&mut words, 1, value);
                // STR, STRH or STRB.
                words.push(match random.next() % 4 {
                    0 => 0xe5c0_1000,
                    1 => 0xe1c0_10b0,
                    _ => 0xe580_1000,
                });
            }
            3 | 4 => {
                load(&mut words, 2, random.pick(RAM));
                words.push(random.pick(&[
                    0xe592_3000,
                    0xe1d2_30b0,
                    0xe5d2_3000,
                    0xe582_3000,
                    0xe1c2_30b0,
                    0xe892_0078,
                    0xe882_0078,
                    0xe102_3093,
                ]));
            }
            5 => words.push(0xe003_0493),
            6 => words.push(0xe083_4495),
            _ => words.push(0xe1a0_4335),
        }
    }
    let back = u32::try_from(top).unwrap();
    let here = u32::try_from(words.len()).unwrap();
    words.push(0xea00_0000 | back.wrapping_sub(here + 2) & 0x00ff_ffff);
    halves(&words)
}

fn state(system: &mut System<Gba>) -> Vec<u8> {
    let mut scratch = system.gba_state_scratch();
    let mut saved = vec![0; system.gba_positional_size()];
    system
        .save_gba_positional(&mut saved, &mut scratch)
        .unwrap();
    saved
}

/// Every edge through the full same-edge order.
fn step_to(system: &mut System<Gba>, to: GbaCut, out: &mut Output) {
    let mut access = system.access(&OWNER);
    let mut pass = access.begin_pass();
    let machine = pass.machine_mut();
    loop {
        let edge = machine.next();
        if edge >= to.edge() {
            break;
        }
        machine.step(edge, out, None);
    }
    pass.commit(to.into());
}

/// Run both forms to the same random cuts, at most `gap` cycles apart.
/// Returns the output of both.
fn compare(
    quiet: &mut System<Gba>,
    single: &mut System<Gba>,
    seed: u32,
    until: u64,
    gap: u32,
) -> Output {
    let mut random = Random(seed);
    let (mut fast, mut slow) = (Output::default(), Output::default());
    let mut cycle = 0;
    while cycle < until {
        cycle += 1 + u64::from(random.next() % gap);
        let to = GbaCut::new(cut(cycle).edge() + u64::from(random.next() % 3));
        while quiet.gba_cut() < to {
            let field = quiet.gba_field();
            quiet.run_gba_field_prefix(field, to, &mut fast).unwrap();
        }
        step_to(single, to, &mut slow);
        assert!(state(quiet) == state(single), "{seed}: {cycle}");
    }
    assert!(fast == slow, "{seed}");
    fast
}

#[test]
fn quiet_stretches_match_single_steps() {
    for seed in 1..=6_u32 {
        let program = program(seed.wrapping_mul(0x9e37_79b9), IO);
        let mounted = || {
            let mut system = rom_cpu(&program, false, seed & 1 != 0);
            // The IRQ vector returns at once: SUBS PC, LR, #4.
            setup(&mut system, |m| {
                m.bios[0x18..0x1c].copy_from_slice(&0xe25e_f004_u32.to_le_bytes());
            });
            system
        };
        let (mut quiet, mut single) = (mounted(), mounted());
        compare(&mut quiet, &mut single, seed, 24_000, 3000);
    }
}

/// An endless Thumb loop of register work, multiplies, IWRAM and literal
/// accesses and short branches, so that the opcode stream saturates, is taken
/// in flight, skipped into and dropped.
fn thumb_program(seed: u32) -> Vec<u16> {
    let mut random = Random(seed);
    // MOV r5, #3; LSL r5, r5, #24.
    let mut code = vec![0x2503, 0x062d];
    while code.len() < 160 {
        let word = random.pick(&[
            0x3301, // ADD r3, #1
            0x43db, // MVN r3, r3
            0x40a3, // LSL r3, r4
            0x435c, // MUL r4, r3
            0x435c, 0x682b, // LDR r3, [r5]
            0x606b, // STR r3, [r5, #4]
            0xcd0c, // LDMIA r5!, {r2, r3}
            0x4b02, // LDR r3, [PC, #8]
            0xe000, // B over the next opcode
            0xe002, // B over three opcodes
        ]);
        code.push((word & 0xffff) as u16);
        if word == 0xcd0c {
            code.push(0x3d08);
        }
    }
    // Room for the longest branch, then B to the third opcode.
    code.extend([0x46c0; 4]);
    let back = 2_i32 - (i32::try_from(code.len()).unwrap() + 2);
    code.push(0xe000 | u16::try_from(back & 0x7ff).unwrap());
    code.extend([0x46c0; 16]);
    code
}

/// Cuts every few cycles land inside the prefetch of each opcode.
#[test]
fn prefetch_bursts_match_single_steps() {
    // Prefetch with each speed of the first window, and without.
    for (nth, waitcnt) in [0x4000, 0x4014, 0x4008, 0x4317, 0x0014]
        .into_iter()
        .enumerate()
    {
        let seed = 0x1905 + u32::try_from(nth).unwrap();
        let mounted = |program: &[u16], thumb| {
            let mut system = rom_cpu(program, thumb, true);
            setup(&mut system, |m| m.board.waitcnt = waitcnt);
            system
        };
        let thumb = thumb_program(seed);
        let arm = program(seed, &[0x204]);
        for (code, is_thumb) in [(&thumb, true), (&arm, false)] {
            let (mut quiet, mut single) = (mounted(code, is_thumb), mounted(code, is_thumb));
            compare(&mut quiet, &mut single, seed, 6_000, 40);
        }
    }
}

/// Keeps the first diagnostic of each kind, as a session does.
struct Collector {
    output: Output,
    batched: bool,
    written: Vec<u8>,
    found: Vec<GuestDiagnostic>,
    ram_facts: u32,
}

impl Collector {
    fn new(batched: bool) -> Self {
        Self {
            output: Output::default(),
            batched,
            written: vec![0; 0x48000 / 8],
            found: Vec::new(),
            ram_facts: 0,
        }
    }

    fn has(&self, kind: Kind) -> bool {
        self.found.iter().any(|found| found.kind == kind)
    }

    fn report(&mut self, diagnostic: GuestDiagnostic) {
        if !self.has(diagnostic.kind) {
            self.found.push(diagnostic);
        }
    }
}

impl FrameSink for Collector {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.output.span(span, codes);
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.output.pcm(batch);
    }

    fn wants_gba_guest_facts(&self) -> bool {
        true
    }

    fn gba_memory_watch(&mut self) -> Option<GbaMemoryWatch<'_>> {
        self.batched.then(|| GbaMemoryWatch {
            misaligned_word: !self.has(Kind::GbaMisalignedWord),
            protected_bios: !self.has(Kind::GbaProtectedBiosRead),
            written: Some(&mut self.written),
        })
    }

    fn gba_guest_fact(&mut self, fact: GbaGuestFact) {
        match fact {
            GbaGuestFact::Diagnostic(diagnostic) => self.report(diagnostic),
            GbaGuestFact::Wram { offset, diagnostic } => {
                self.ram_facts += 1;
                let GuestDetail::Gba { width, dma, .. } = diagnostic.detail else {
                    unreachable!()
                };
                for byte in offset..offset + usize::from(width) {
                    let mask = 1 << (byte & 7);
                    if diagnostic.access == GuestAccess::Write {
                        self.written[byte / 8] |= mask;
                    } else if diagnostic.access == GuestAccess::Read
                        && dma.is_none()
                        && self.written[byte / 8] & mask == 0
                    {
                        self.report(diagnostic);
                    }
                }
            }
            GbaGuestFact::TimerPoll { .. } => {}
        }
    }
}

/// Mostly clean RAM traffic, with a few accesses that raise a fact.
fn suspicious(random: &mut Random) -> Vec<u16> {
    let mut words = Vec::new();
    for _ in 0..160 {
        let bank = random.pick(&[0x0200_0000, 0x0300_0000]);
        let address = bank | random.next() & 0x1c;
        match random.next() % 40 {
            // LDR from unaligned RAM and ROM, and from the BIOS.
            0 => load(&mut words, 2, address | 1 + random.next() % 3),
            1 => load(&mut words, 2, 0x0800_0042),
            2 => load(&mut words, 2, 0x20),
            _ => load(&mut words, 2, address),
        }
        // STR, STRH, STRB, STM, SWP, LDR, LDRH, LDRB and LDM.
        words.push(random.pick(&[
            0xe582_3000,
            0xe582_3000,
            0xe1c2_30b0,
            0xe5c2_3000,
            0xe882_0018,
            0xe102_3093,
            0xe592_3000,
            0xe1d2_30b0,
            0xe5d2_3000,
            0xe892_0018,
        ]));
    }
    halves(&words)
}

/// An endless ARM loop over random picks from `body`, with R8 at the image,
/// R9 at IWRAM, R10 at the I/O registers and R12 at the BIOS. R7 folds in
/// what lands in R3. The image ends at the closing branch.
fn picked_program(seed: u32, body: &[u32]) -> Vec<u16> {
    let mut random = Random(seed);
    let mut words = Vec::new();
    for (register, value) in [
        (8, 0x0800_0000),
        (9, 0x0300_0100),
        (10, 0x0400_0000),
        (12, 0),
    ] {
        load(&mut words, register, value);
    }
    let top = words.len();
    while words.len() < top + 100 {
        words.push(random.pick(body));
        // ADD r7, r3, r7, ROR #3
        words.push(0xe083_71e7);
    }
    words.push(branch(words.len(), top));
    halves(&words)
}

fn branch(from: usize, to: usize) -> u32 {
    let (from, to) = (u32::try_from(from).unwrap(), u32::try_from(to).unwrap());
    0xea00_0000 | to.wrapping_sub(from + 2) & 0x00ff_ffff
}

fn halves(words: &[u32]) -> Vec<u16> {
    words
        .iter()
        .flat_map(|word| [(word & 0xffff) as u16, (word >> 16) as u16])
        .collect()
}

/// Run one program with and without batches under a collector. Returns the
/// kinds of the facts both found.
fn compare_facts(
    code: &[u16],
    prefetch: bool,
    seed: u32,
    prepare: impl Fn(&mut Machine),
) -> Vec<Kind> {
    let run = |batched| {
        let mut system = rom_cpu(code, false, prefetch);
        setup(&mut system, &prepare);
        let mut out = Collector::new(batched);
        while system.gba_cut() < cut(24_000) {
            let field = system.gba_field();
            system
                .run_gba_field_prefix(field, cut(24_000), &mut out)
                .unwrap();
        }
        (state(&mut system), out)
    };
    let ((batched, fast), (stepped, slow)) = (run(true), run(false));
    assert!(batched == stepped, "{seed}");
    assert!(fast.output == slow.output, "{seed}");
    assert_eq!(fast.found, slow.found, "{seed}");
    assert!(fast.written == slow.written, "{seed}");
    assert!(fast.ram_facts < slow.ram_facts, "{seed}");
    fast.found.iter().map(|found| found.kind).collect()
}

#[test]
fn batched_accesses_report_the_same_guest_facts() {
    let mut kinds = Vec::new();
    for seed in 1..=24_u32 {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9));
        let mut code = suspicious(&mut random);
        code.extend(program(random.next(), IO));
        kinds.extend(compare_facts(&code, seed & 1 != 0, seed, |m| {
            m.bios[0x18..0x1c].copy_from_slice(&0xe25e_f004_u32.to_le_bytes());
        }));
    }
    for kind in [
        Kind::GbaMisalignedWord,
        Kind::GbaUninitialisedRam,
        Kind::GbaProtectedBiosRead,
    ] {
        assert!(kinds.contains(&kind), "{kind:?}");
    }
}

/// Compare both forms of one program with prefetch on and off, at short and
/// at long distances between cuts.
fn compare_program(code: &[u16], seed: u32, prepare: impl Fn(&mut Machine)) {
    for (waitcnt, until, gap) in [(0x4317, 8_000, 40), (0, 8_000, 90), (0x4014, 24_000, 3000)] {
        let mounted = || {
            let mut system = rom_cpu(code, false, true);
            setup(&mut system, |m| {
                m.board.waitcnt = waitcnt;
                prepare(m);
            });
            system
        };
        compare(&mut mounted(), &mut mounted(), seed, until, gap);
    }
}

/// Reads of the image by the program counter and by a base, sequential,
/// unaligned and in parts, among accesses that leave prefetch running.
const ROM_READS: &[u32] = &[
    0xe59f_3010, // LDR r3, [PC, #16]
    0xe598_3040, // LDR r3, [r8, #0x40]
    0xe598_3041, // LDR r3, [r8, #0x41]
    0xe5d8_3043, // LDRB r3, [r8, #0x43]
    0xe1d8_34b6, // LDRH r3, [r8, #0x46]
    0xe898_0078, // LDMIA r8, {r3-r6}
    0xe108_3098, // SWP r3, r8, [r8]
    0xe599_3000, // LDR r3, [r9]
    0xe589_7004, // STR r7, [r9, #4]
    0xe003_0793, // MUL r3, r3, r7
];

#[test]
fn rom_reads_match_single_steps() {
    for seed in [0x1905, 0x2718] {
        compare_program(&picked_program(seed, ROM_READS), seed, |_| {});
    }
}

/// A supervisor call into a BIOS that reads itself, the image and RAM, and
/// reads of the protected BIOS from outside.
#[test]
fn bios_calls_match_single_steps() {
    const INSIDE: &[u32] = &[
        0xe59f_3010, // LDR r3, [PC, #16]
        0xe5df_3005, // LDRB r3, [PC, #5]
        0xe1df_30b6, // LDRH r3, [PC, #6]
        0xe59f_3011, // LDR r3, [PC, #17]
        0xe89c_0078, // LDMIA r12, {r3-r6}
        0xe598_3040, // LDR r3, [r8, #0x40]
        0xe1d8_34b6, // LDRH r3, [r8, #0x46]
        0xe599_3000, // LDR r3, [r9]
        0xe003_0793, // MUL r3, r3, r7
        0xe083_71e7, // ADD r7, r3, r7, ROR #3
    ];
    // SWI 0, LDR r3, [r12], then ROM and RAM reads.
    let outside = [&[0xef00_0000, 0xef00_0000, 0xe59c_3000], ROM_READS].concat();
    for seed in [0x1905, 0x3141] {
        let mut random = Random(seed);
        let mut handler: Vec<u32> = (0..24).map(|_| random.pick(INSIDE)).collect();
        handler.push(0xe1b0_f00e); // MOVS PC, LR
        // What the pipeline leaves in the latch, unlike the word at 0.
        handler.extend([0x1234_5678, 0x9abc_def0]);
        compare_program(&picked_program(seed, &outside), seed, |m| {
            m.bios[..4].copy_from_slice(&0xa5a5_5a5a_u32.to_le_bytes());
            m.bios[0x08..0x0c].copy_from_slice(&branch(2, 0x40).to_le_bytes());
            for (word, bytes) in handler.iter().zip(m.bios[0x100..].chunks_exact_mut(4)) {
                bytes.copy_from_slice(&word.to_le_bytes());
            }
        });
    }
}

/// Code that runs off the image: the address pattern from `0801E000` up is
/// opcodes whose condition never holds.
#[test]
fn fetches_past_the_image_match_single_steps() {
    let mut words = Vec::new();
    load(&mut words, 0, 0x0801_e000);
    words.push(0xe12f_ff10); // BX r0
    compare_program(&halves(&words), 0x1905, |_| {});
}

/// Polls of I/O registers of every kind while lines, blanks and matches pass.
#[test]
fn io_reads_match_single_steps() {
    let mut body = vec![
        0xe3a0_4c00 | 1, // MOV r4, #0x100
        0xe3a0_4c00 | 2, // MOV r4, #0x200
        0xe3a0_4c00 | 5, // MOV r4, #0x500
        0xe1ca_40b4,     // STRH r4, [r10, #4]
        0xe1ca_40b8,     // STRH r4, [r10, #8]
        0xe003_0793,     // MUL r3, r3, r7
        0xe599_3000,     // LDR r3, [r9]
        0xe59a_3005,     // LDR r3, [r10, #5]
    ];
    for offset in [
        0x00, 0x04, 0x04, 0x04, 0x06, 0x08, 0x10, 0x48, 0x50, 0x84, 0xb8, 0xba, 0xde, 0x100, 0x102,
        0x128, 0x130, 0x134, 0x200, 0x202, 0x204, 0x208, 0x300, 0x400, 0x800,
    ] {
        let split = (offset & 0xf0) << 4 | offset & 0xf;
        // LDR, LDRB and, where its offset reaches, LDRH.
        body.extend([0xe59a_3000 | offset & !3, 0xe5da_3000 | offset]);
        if offset < 0x100 {
            body.push(0xe1da_30b0 | split);
        }
    }
    for seed in [0x1905, 0x1618, 0x2718] {
        compare_program(&picked_program(seed, &body), seed, |_| {});
    }
}

/// Copies between RAM and the image in both widths and every direction, over
/// block and image ends, onto their own source and into video memory, while
/// another channel preempts them at each blank.
#[test]
fn dma_bursts_match_single_steps() {
    const SOURCES: &[u32] = &[
        0x0200_0100,
        0x0200_0102,
        0x0300_0200,
        0x0800_0020,
        0x0801_ffe0,
        0x0a00_0011,
        0x0000_0040,
        0x0600_0100,
    ];
    const DESTS: &[u32] = &[
        0x0200_1000,
        0x0200_0104,
        0x0300_1002,
        0x0300_1000,
        0x0600_0200,
        0x0800_0000,
    ];
    for seed in [0x1905, 0x1618, 0x2718, 0x3141] {
        let mut random = Random(seed);
        let mut words = Vec::new();
        load(&mut words, 10, 0x0400_0000);
        load(&mut words, 9, 0x0300_0100);
        let start = |words: &mut Vec<u32>, base: u32, values: [u32; 3]| {
            for (register, value) in (base..).step_by(4).zip(values) {
                load(words, 1, value);
                // STR r1, [r10, #register]
                words.push(0xe58a_1000 | register);
            }
        };
        // Three words from RAM to RAM at each HBlank.
        start(&mut words, 0xb0, [0x0300_0040, 0x0200_2000, 0xa600_0003]);
        let top = words.len();
        for _ in 0..12 {
            let control = 0x8000_0000 | (random.next() & 0x45e0_0000);
            let count = 1 + random.next() % 90;
            let (source, dest) = (random.pick(SOURCES), random.pick(DESTS));
            let base = random.pick(&[0xbc, 0xc8, 0xd4]);
            start(&mut words, base, [source, dest, control | count]);
            // LDR r3, [r9]; MUL r3, r3, r1; ADD r7, r3, r7, ROR #3
            words.extend([0xe599_3000, 0xe003_0193, 0xe083_71e7]);
        }
        words.push(branch(words.len(), top));
        let fill: Vec<u8> = (0..0x300).map(|_| random.next().to_le_bytes()[2]).collect();
        let prepare = |m: &mut Machine| {
            assert!(m.ewram.write(0, &fill));
            assert!(m.iwram.write(0, &fill));
        };
        compare_program(&halves(&words), seed, prepare);
        compare_facts(&halves(&words), true, seed, prepare);
    }
}

/// A square wave and a FIFO fed by DMA, while the PWM rate changes and the
/// sound registers are read, so that windows and latches of every period fall
/// inside CPU batches, waits and I/O accesses.
#[test]
fn sound_edges_match_single_steps() {
    let mut words = Vec::new();
    load(&mut words, 10, 0x0400_0000);
    load(&mut words, 9, 0x0300_0100);
    for (register, value) in [
        (0x84, 0x80),
        (0x80, 0x0b06_ff77),
        (0x68, 0xf080),
        (0x6c, 0x8700),
        (0xbc, 0x0800_0000),
        (0xc0, 0x0400_00a0),
        (0xc4, 0xb640_0000),
        (0x100, 0x0080_ff40),
    ] {
        load(&mut words, 1, value);
        // STR r1, [r10, #register]
        words.push(0xe58a_1000 | register);
    }
    let top = words.len();
    let mut random = Random(0x1905);
    while words.len() < top + 200 {
        words.push(random.pick(&[
            0xe3a0_4c02, // MOV r4, #0x200
            0xe3a0_4c42, // MOV r4, #0x4200
            0xe3a0_4c82, // MOV r4, #0x8200
            0xe3a0_4cc2, // MOV r4, #0xc200
            0xe599_3000, // LDR r3, [r9]
            0xe599_3000,
            0xe589_7004, // STR r7, [r9, #4]
            0xe003_0793, // MUL r3, r3, r7
            0xe003_0793,
            0xe1da_38b4, // LDRH r3, [r10, #0x84]
        ]));
        // ADD r7, r3, r7, ROR #3
        words.push(0xe083_71e7);
        if words.len().is_multiple_of(40) {
            words.push(0xe1ca_48b8); // STRH r4, [r10, #0x88]
        }
    }
    words.push(branch(words.len(), top));
    let code = halves(&words);
    for (seed, until, gap) in [(1, 12_000, 40), (2, 24_000, 400), (3, 48_000, 6000)] {
        let mounted = || rom_cpu(&code, false, true);
        let out = compare(&mut mounted(), &mut mounted(), seed, until, gap);
        let mut levels: Vec<_> = out.pcm.iter().map(|(_, frame)| *frame).collect();
        levels.dedup();
        assert!(levels.len() > 8, "{seed}: {}", levels.len());
    }
}
