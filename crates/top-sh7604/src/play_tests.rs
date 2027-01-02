// SPDX-License-Identifier: MPL-2.0
use super::super::drain_latches::{CONFIG, REGS};
use super::{Ram as Lent, stretch::Stretch, *};
use crate::peripheral_tests::fixture_size;
use core::cell::Cell;

#[derive(Default)]
struct TestMemory<const PRO: bool> {
    captures: Cell<u32>,
    words: alloc::vec::Vec<(u32, u64)>,
    backing: u32,
    rv: bool,
    free: bool,
    line: bool,
    /// The word that the other CPU sees at once.
    shared: Option<u32>,
}
type Memory = TestMemory<false>;

/// A turn that starts with no fetch line.
fn no_line() -> FetchLine {
    FetchLine::NONE
}

impl<const PRO: bool> PlayPort for TestMemory<PRO> {
    const OBSERVED: bool = false;
    const PRO_CART: bool = PRO;
    fn instruction(&mut self, _: u32, _: u64) {
        unreachable!()
    }
    fn retired(&mut self, _: u64) {
        unreachable!()
    }
    fn interrupt(&mut self, _: u64) -> u8 {
        0
    }
    fn acknowledge_reset(&mut self) {
        unreachable!()
    }
    fn requests(&self) -> [bool; 2] {
        [false; 2]
    }
    fn release_pwm(&mut self) {}
    fn admit(&mut self, _: Operand, _: u64, _: bool, _: bool, _: bool) -> Admission {
        if PRO && self.rv {
            Admission::InvalidCartridge
        } else {
            Admission::Word(if self.free { 0 } else { 6 })
        }
    }
    fn external_fill_tail(&self, _: u32) -> u8 {
        if self.free { 0 } else { 12 }
    }
    fn shared(&self, address: u32) -> bool {
        self.shared == Some(address)
    }
    fn free_line(&self, _: u32) -> Option<[u32; 4]> {
        self.line
            .then_some([self.backing & 0xffff | self.backing << 16; 4])
    }
    fn effect(&mut self, op: Operand, at: u64, _: bool) -> u32 {
        self.words.push((op.address, at));
        self.backing
    }
    fn sdram(&mut self, op: Operand, _: u64, _: bool) -> u32 {
        if op.kind.is_write() {
            self.backing = op.data;
        }
        self.backing
    }
    fn capture(&self, _: u32) -> [u32; 4] {
        self.captures.set(self.captures.get() + 1);
        [self.backing; 4]
    }
}

fn machine(pc: u32) -> (Sh7604, PlayState) {
    let mut cpu = Sh7604::new(CONFIG, [0; 4], REGS);
    cpu.s.regs.pc = pc;
    cpu.s.cache.play_configure(1);
    (
        cpu,
        PlayState {
            phase: Phase::Issue,
            peer: 4,
            ..PlayState::default()
        },
    )
}

#[test]
fn sdram_snapshot_survives_every_cut_in_the_twelve_clock_tail() {
    for cut in TICK + 1..=13 * TICK {
        let (mut cpu, mut p) = machine(0x0600_0000);
        let mut bus = Memory {
            backing: 0xe02a_0009,
            ..Memory::default()
        }; // MOV #42,R0
        assert_eq!(
            cpu.play_turn(&mut p, &mut bus, &mut no_line(), 0, cut, true),
            cut
        );
        assert!(p.matches_cpu(&cpu.s, cut));
        assert_eq!((p.peer, p.owed, cpu.retired), (3, 12, 0));
        bus.backing = 0xe011_0009;
        let mut at = cut;
        while at < 14 * TICK {
            at = cpu.play_turn(&mut p, &mut bus, &mut no_line(), at, 14 * TICK, true);
        }
        assert_eq!(bus.captures.get(), 1);
        assert_eq!((cpu.s.regs.r[0], cpu.retired, p.peer), (42, 1, 10));
    }
}

#[test]
fn cart_fill_reads_eight_ascending_words_then_charges_one_tail() {
    let (mut cpu, mut p) = machine(0x0200_000a);
    let mut bus = Memory {
        backing: 0x0009,
        ..Memory::default()
    };
    for cut in 1..=61 * TICK {
        cpu.play_turn(&mut p, &mut bus, &mut no_line(), cut - 1, cut, true);
        assert!(p.matches_cpu(&cpu.s, cut));
        assert_eq!(cpu.retired, 0);
    }
    assert_eq!(bus.words.len(), 8);
    for (i, &word) in (0u32..).zip(&bus.words) {
        assert_eq!(word, (0x0200_0000 + i * 2, (7 + 6 * u64::from(i)) * TICK));
    }
    cpu.play_turn(&mut p, &mut bus, &mut no_line(), 61 * TICK, 62 * TICK, true);
    assert_eq!(cpu.retired, 1);
}

#[test]
fn pro_rv_invalid_word_and_bytes_survive_a_cut_during_the_two_clocks() {
    use top_state::{Pod, Put, Stateful};

    #[derive(Default)]
    struct Bytes(alloc::vec::Vec<u8>);
    impl Put for Bytes {
        fn put(&mut self, data: &[u8]) {
            self.0.extend_from_slice(data);
        }
    }

    for (addr, size) in [
        (0x2200_0000, Size::Word),
        (0x2200_0000, Size::Byte),
        (0x2200_0001, Size::Byte),
    ] {
        let (mut cpu, mut p) = machine(0);
        cpu.s.word = if size == Size::Byte { 0x6010 } else { 0x6011 };
        p.begin(read(addr, size), Phase::Execute);
        let mut bus = TestMemory::<true> {
            rv: true,
            ..TestMemory::default()
        };
        assert_eq!(
            cpu.play_turn(&mut p, &mut bus, &mut no_line(), 0, TICK, true),
            TICK
        );
        assert_eq!((cpu.s.now, p.owed, cpu.s.operand), (2 * TICK, 2, 0));
        assert!(p.matches_cpu(&cpu.s, TICK));
        assert!(bus.words.is_empty());

        let mut scalars = cpu.s;
        cpu.save_scalars(&mut scalars);
        let mut bytes = Bytes::default();
        p.put(&mut bytes);
        let (mut restored, mut continuation) = machine(0);
        restored.load_scalars(&scalars);
        continuation.get(&mut bytes.0.as_slice()).unwrap();
        bus.rv = false;
        restored.play_turn(
            &mut continuation,
            &mut bus,
            &mut no_line(),
            TICK,
            2 * TICK + 1,
            true,
        );
        // MOV.B and MOV.W extend the sign of the 0xFF or 0xFFFF that they read.
        assert_eq!((restored.s.regs.r[0], restored.retired), (u32::MAX, 1));
        assert!(
            bus.words.is_empty(),
            "invalid read must skip the normal effect"
        );
    }
}

#[test]
fn a_shared_access_ends_the_turn_between_its_charge_and_its_effect() {
    let load = || {
        let (mut cpu, mut p) = machine(0);
        cpu.s.word = 0x6011; // MOV.W @R1,R0
        p.begin(read(0x2000_4020, Size::Word), Phase::Execute);
        p.peer = 10;
        (cpu, p)
    };
    let bus = |shared: bool| Memory {
        backing: 0x1234,
        shared: shared.then_some(0x4020),
        ..Memory::default()
    };
    // The access costs six clocks, so the turn has four left.
    let (mut cpu, mut p) = load();
    let mut private = bus(false);
    let end = cpu.play_turn(&mut p, &mut private, &mut no_line(), 0, 100 * TICK, true);
    assert!(end > 6 * TICK);
    assert_eq!(private.words[0], (0x4020, 6 * TICK));

    // Same access, seen by both CPUs: the other one runs before the effect.
    let (mut cpu, mut p) = load();
    let mut shared = bus(true);
    let end = cpu.play_turn(&mut p, &mut shared, &mut no_line(), 0, 100 * TICK, true);
    assert_eq!((end, p.peer), (6 * TICK, 10));
    assert!(shared.words.is_empty());
    cpu.play_turn(&mut p, &mut shared, &mut no_line(), end, 7 * TICK, true);
    assert_eq!(shared.words[0], (0x4020, 6 * TICK));
    assert_eq!(cpu.s.regs.r[0], 0x1234);

    // A cut inside or at the end of the charge keeps the offer for the board.
    for is_shared in [false, true] {
        for cut in 1..=6 * TICK {
            let (mut cpu, mut p) = load();
            let mut bus = bus(is_shared);
            let end = cpu.play_turn(&mut p, &mut bus, &mut no_line(), 0, cut, true);
            assert_eq!((end, p.offer_at_cut()), (cut, is_shared));
            assert!(bus.words.is_empty() && p.valid());
        }
    }
}

#[test]
fn tas_bypasses_a_stale_hit_and_finishes_before_the_next_offer() {
    let (mut cpu, mut p) = machine(0x2600_1000);
    cpu.s.regs.r[1] = 0x0600_0000;
    cpu.s.cache.play_fill(cpu.s.regs.r[1], 3);
    cpu.s.word = 0x411b; // TAS.B @R1
    p.phase = Phase::Execute;
    p.peer = 1;
    let mut bus = Memory {
        backing: 4,
        ..Memory::default()
    };
    assert_eq!(
        cpu.play_turn(&mut p, &mut bus, &mut no_line(), 0, 12 * TICK, true),
        TICK
    );
    assert_eq!((cpu.s.regs.sr & 1, bus.backing), (0, 0x84));
    assert_eq!(
        cache::get(&cpu.data, cache::index(3, cpu.s.regs.r[1]), Size::Byte),
        0x84
    );
}

#[test]
fn blocked_dma_zero_holds_off_one_until_the_next_scan() {
    let (mut cpu, _) = machine(0);
    let dma = &mut cpu.s.peripherals.dma;
    for (reg, value) in [
        (0xffff_ff88, 1),
        (0xffff_ff8c, 5), // external request, interrupt enabled
        (0xffff_ff98, 1),
        (0xffff_ff9c, 0x201), // auto request
        (0xffff_ffa0, 70),
        (0xffff_ffb0, 1),
    ] {
        dma.access(reg, true, value).unwrap();
    }
    assert_eq!(dma.play_select(0, [false, true]), None);
    assert_eq!(dma.play_select(0, [true, true]), Some(0));
    assert!(!dma.play_complete(0, 1));
    assert_eq!(dma.irq(), None);
    assert!(dma.play_complete(0, 2));
    assert_eq!(dma.irq(), Some(70));
    assert_eq!(dma.play_select(1, [false, false]), Some(1));
}

#[test]
fn unwired_sci_accepts_back_to_back_bytes() {
    let (mut cpu, _) = machine(0);
    let devices = &mut cpu.s.peripherals;
    devices.play_access(0xffff_fe02, Size::Byte, true, 0x20); // SCR.TE
    for byte in [0x55, 0xaa] {
        devices.play_access(0xffff_fe03, Size::Byte, true, byte);
        let status = devices.play_access(0xffff_fe04, Size::Byte, false, 0);
        devices.play_access(0xffff_fe04, Size::Byte, true, status & !0x80);
        assert_eq!(
            devices.play_access(0xffff_fe04, Size::Byte, false, 0) & 0x80,
            0x80
        );
    }
    assert_eq!(
        devices.play_access(0xffff_fe04, Size::Byte, false, 0) & 4,
        4
    ); // TEND
}

#[test]
fn timer_service_uses_the_updated_mask_and_keyed_clear() {
    let (mut cpu, _) = machine(0);
    let devices = &mut cpu.s.peripherals;
    for (reg, value) in [
        (0xffff_fe60, 0x0300), // FRT priority 3
        (0xffff_fe66, 61),
        (0xffff_fe10, 8), // compare A
        (0xffff_fe14, 0),
        (0xffff_fe15, 1),
        (0xffff_fee2, 0x0090), // interval WDT priority 9
        (0xffff_fee4, 72 << 8),
        (0xffff_fe80, 0xa520),
        (0xffff_fe80, 0x5aff),
    ] {
        devices.play_access(reg, fixture_size(reg - 0xffff_fe00, true), true, value);
    }
    devices.play_step(8);
    assert_eq!(devices.play_irq(0, 0), Some((3, 61, 1)));
    assert_eq!(devices.play_irq(3, 1), Some((9, 72, 3)));
    assert_eq!(devices.play_irq(9, 0), None);
    devices.play_access(0xffff_fe80, Size::Word, true, 0xa520);
    devices.play_access(0xffff_fe11, Size::Byte, true, 0);
    assert_eq!(devices.play_irq(0, 0), None);
}

#[test]
fn no_operand_path_leaves_a_trace_at_the_next_cut() {
    // With CCR off both aliases use the same physical bus. The low alias
    // goes through Phase::Memory, the high one uses the immediate path.
    for word in [
        0x6010, 0x6011, 0x6012, 0x6016, 0x2100, 0x2101, 0x2102, 0x2106,
    ] {
        let run = |alias| {
            let (mut cpu, mut p) = machine(0x0600_1000);
            cpu.s.cache.play_configure(0);
            cpu.s.regs.r[0] = 0x1234_5678;
            cpu.s.regs.r[1] = alias + 0x100;
            cpu.s.word = word;
            p.phase = Phase::Execute;
            let mut bus = Memory {
                backing: 0x8877_6655,
                ..Memory::default()
            };
            assert_eq!(
                cpu.play_turn(&mut p, &mut bus, &mut no_line(), 0, TICK, true),
                TICK
            );
            assert!(p.matches_cpu(&cpu.s, TICK));
            assert!(p.resume == Phase::ResetPc && p.phase == Phase::Fetch);
            assert_eq!((p.value, cpu.s.operand, cpu.s.values), (0, 0, [0; 2]));
            (
                cpu.s.regs.r[0],
                cpu.s.regs.r[1] - alias,
                cpu.retired,
                p.owed,
                bus.backing,
            )
        };
        assert_eq!(run(0x2600_0000), run(0x0600_0000));
    }
}

#[test]
fn sleep_repeats_until_sampled_irq_without_skipping_the_issue_clock() {
    for irq in [false, true] {
        let pc = 0x2600_1000;
        let (mut cpu, mut p) = machine(pc);
        cpu.s.word = 0x001b;
        p.phase = Phase::Execute;
        p.irq = irq;
        let mut bus = Memory::default();
        assert_eq!(
            cpu.play_turn(&mut p, &mut bus, &mut no_line(), 0, TICK, true),
            TICK
        );
        assert_eq!(cpu.s.regs.pc, pc + if irq { 2 } else { 0 });
        assert_eq!((cpu.retired, p.owed, p.peer), (1, 1, 4));
        assert!(p.matches_cpu(&cpu.s, TICK));
    }
}

#[test]
fn a_free_line_leaves_the_state_of_its_eight_free_words() {
    for cut in 1..=40 * TICK {
        let run = |line| {
            let (mut cpu, mut p) = machine(0x0200_0000);
            let mut bus = Memory {
                backing: 0x7001, // ADD #1,R0
                free: true,
                line,
                ..Memory::default()
            };
            let mut at = 0;
            while at < cut {
                at = cpu.play_turn(&mut p, &mut bus, &mut no_line(), at, cut, true);
            }
            (
                bus.words.len(),
                cpu.s.now,
                cpu.retired,
                cpu.s.regs.r,
                cpu.s.regs.pc,
                cpu.s.cache.tags,
                cpu.s.cache.lru,
                cpu.data.bytes().to_vec(),
                (
                    p.phase as u8,
                    p.beat as u8,
                    p.index,
                    p.fill,
                    p.value,
                    p.line,
                ),
                (p.owed, p.peer),
            )
        };
        let (words, lines) = (run(false), run(true));
        assert_eq!(lines.0, 0);
        assert_eq!(
            (words.1, words.2, words.3, words.4, words.5, words.6),
            (lines.1, lines.2, lines.3, lines.4, lines.5, lines.6)
        );
        assert_eq!((words.7, words.8, words.9), (lines.7, lines.8, lines.9));
    }
}

/// SDRAM with contents, so that a refill can deliver other code.
struct Ram(alloc::vec::Vec<u8>);

impl Ram {
    fn words(at: usize, words: &[u16]) -> Self {
        let mut ram = Self(alloc::vec![0; 0x4_0000]);
        for (i, word) in words.iter().enumerate() {
            ram.0[at + 2 * i..][..2].copy_from_slice(&word.to_be_bytes());
        }
        ram
    }
}

impl PlayPort for Ram {
    const OBSERVED: bool = false;
    fn instruction(&mut self, _: u32, _: u64) {}
    fn retired(&mut self, _: u64) {}
    fn interrupt(&mut self, _: u64) -> u8 {
        0
    }
    fn acknowledge_reset(&mut self) {}
    fn requests(&self) -> [bool; 2] {
        [false; 2]
    }
    fn release_pwm(&mut self) {}
    fn admit(&mut self, _: Operand, _: u64, _: bool, _: bool, _: bool) -> Admission {
        Admission::Denied
    }
    fn effect(&mut self, _: Operand, _: u64, _: bool) -> u32 {
        0
    }
    fn sdram(&mut self, op: Operand, _: u64, _: bool) -> u32 {
        let at = (op.address & 0x3_ffff) as usize;
        let lane = &mut self.0[at..at + op.size as usize];
        if op.kind.is_write() {
            lane.copy_from_slice(&op.data.to_be_bytes()[4 - op.size as usize..]);
        }
        lane.iter().fold(0, |v, &b| (v << 8) | u32::from(b))
    }
    fn capture(&self, base: u32) -> [u32; 4] {
        let at = (base & 0x3_ffff) as usize;
        core::array::from_fn(|i| u32::from_be_bytes(self.0[at + 4 * i..][..4].try_into().unwrap()))
    }
}

/// An observed port over plain RAM. `Some(pc)` is an instruction start and
/// `None` an instruction boundary.
struct Watched {
    ram: Ram,
    level: u8,
    log: alloc::vec::Vec<Option<u32>>,
    trace: alloc::vec::Vec<top_bus::observe::Sh2TraceEvent>,
    accepted: alloc::vec::Vec<u64>,
    handlers: alloc::vec::Vec<(u32, u64)>,
}

impl PlayPort for Watched {
    const SH2_TRACE: bool = true;
    fn sh2_trace(&mut self, _: u8, build: impl FnOnce() -> top_bus::observe::Sh2TraceEvent) {
        self.trace.push(build());
    }
    const OBSERVED: bool = true;
    fn instruction(&mut self, pc: u32, _: u64) {
        self.log.push(Some(pc));
    }
    fn retired(&mut self, _: u64) {
        self.log.push(None);
    }
    fn accepted(&mut self, at: u64) {
        self.accepted.push(at);
    }
    fn handler_entry(&mut self, pc: u32, at: u64) {
        self.handlers.push((pc, at));
    }
    fn interrupt(&mut self, _: u64) -> u8 {
        self.level
    }
    fn acknowledge_reset(&mut self) {}
    fn requests(&self) -> [bool; 2] {
        [false; 2]
    }
    fn release_pwm(&mut self) {}
    fn admit(&mut self, _: Operand, _: u64, _: bool, _: bool, _: bool) -> Admission {
        Admission::Denied
    }
    fn effect(&mut self, _: Operand, _: u64, _: bool) -> u32 {
        0
    }
    fn sdram(&mut self, op: Operand, at: u64, dma: bool) -> u32 {
        self.ram.sdram(op, at, dma)
    }
    fn capture(&self, base: u32) -> [u32; 4] {
        self.ram.capture(base)
    }
}

fn watched(words: &[u16]) -> (Sh7604, PlayState, Watched) {
    let (mut cpu, p) = machine(0x0600_0000);
    cpu.s.regs.sr = 0; // Clear the reset interrupt mask.
    cpu.s.regs.vbr = 0x2600_1000;
    cpu.s.regs.r[15] = 0x2600_2000;
    let bus = Watched {
        ram: Ram::words(0, words),
        level: 0,
        log: alloc::vec::Vec::new(),
        trace: alloc::vec::Vec::new(),
        accepted: alloc::vec::Vec::new(),
        handlers: alloc::vec::Vec::new(),
    };
    (cpu, p, bus)
}

#[test]
fn demand_trace_uses_private_code_after_a_dma_overwrite() {
    use top_bus::observe::Sh2TraceKind;

    // The first demand fills the line. Channel 0 then replaces the second
    // word in SDRAM, before the next instruction consumes the cached ADD.
    let (mut cpu, mut p, mut bus) = watched(&[0x0009, 0x7001, 0x001b]);
    bus.ram.0[0x100..0x102].copy_from_slice(&0x7007_u16.to_be_bytes());
    for (reg, value) in [
        (0xffff_ff80, 0x0600_0100),
        (0xffff_ff84, 0x0600_0002),
        (0xffff_ff88, 1),
        (0xffff_ff8c, 0x601), // auto request, word
        (0xffff_ffb0, 1),
    ] {
        cpu.s.peripherals.dma.access(reg, true, value).unwrap();
    }
    let mut line = FetchLine::NONE;
    let mut at = 0;
    while cpu.retired < 2 && at < 50 * TICK {
        at = cpu.play_turn(&mut p, &mut bus, &mut line, at, at + TICK, true);
    }
    assert_eq!(&bus.ram.0[2..4], &[0x70, 7]);
    assert_eq!(cpu.s.regs.r[0], 1);
    assert_eq!(bus.trace.len(), 2, "no DMA or fill beats");
    assert_eq!(bus.trace[1].pc, 0x0600_0002);
    assert_eq!(
        bus.trace[1].kind,
        Sh2TraceKind::Instruction { word: Some(0x7001) }
    );
}

#[test]
fn demand_trace_separates_fill_hit_and_uncached_operands_in_a_slot() {
    use top_bus::observe::Sh2TraceKind;

    let (mut cpu, mut p, mut bus) = watched(&[
        0x6010, 0x6210, // MOV.B @R1,R0 then MOV.B @R1,R2 (fill, hit)
        0x2300, // MOV.B R0,@R3 (cache-through)
        0xa000, 0x6430, // BRA +0 with MOV.B @R3,R4 in the slot
        0x001b,
    ]);
    cpu.s.regs.r[1] = 0x0600_0105;
    cpu.s.regs.r[3] = 0x2600_0109;
    bus.ram.0[0x105] = 0x5a;
    let mut line = FetchLine::NONE;
    let mut at = 0;
    while cpu.retired < 5 && at < 80 * TICK {
        at = cpu.play_turn(&mut p, &mut bus, &mut line, at, at + TICK, true);
    }
    assert_eq!(cpu.s.regs.r[4], 0x5a);
    assert_eq!(bus.trace.len(), 9);
    let operands: alloc::vec::Vec<_> = bus
        .trace
        .iter()
        .filter_map(|event| {
            let Sh2TraceKind::Operand {
                address,
                size,
                kind,
                data,
            } = event.kind
            else {
                return None;
            };
            assert_eq!((size, data), (Size::Byte, 0x5a));
            Some((event.pc, event.slot_target, kind, address))
        })
        .collect();
    assert_eq!(
        operands,
        [
            (0x0600_0000, None, CycleKind::Read, 0x0600_0105),
            (0x0600_0002, None, CycleKind::Read, 0x0600_0105),
            (0x0600_0004, None, CycleKind::Write, 0x2600_0109),
            (0x0600_0008, Some(0x0600_000a), CycleKind::Read, 0x2600_0109),
        ]
    );
}

// ADR-0013: the boundary after a synchronous exception is the end of its
// entry sequence, so a step over TRAPA stops before the handler starts.
#[test]
fn an_observed_trap_ends_at_the_handler_boundary() {
    let (mut cpu, mut p, mut bus) = watched(&[0xc320, 0x0009]); // TRAPA #32
    cpu.s.regs.sr = 0xf0;
    bus.level = 8; // A masked pin must not turn a trap into an interrupt.
    bus.ram.0[0x100..0x104].copy_from_slice(&[0x70, 0x01, 0x70, 0x01]); // ADD #1,R0
    bus.ram.0[0x1080..0x1084].copy_from_slice(&0x0600_0100_u32.to_be_bytes());
    let mut line = FetchLine::NONE;
    let mut at = 0;
    while bus.log.len() < 4 && at < 400 * TICK {
        at = cpu.play_turn(&mut p, &mut bus, &mut line, at, at + TICK, true);
    }
    assert!(bus.accepted.is_empty() && bus.handlers.is_empty());
    assert_eq!(
        bus.log[..4],
        [Some(0x0600_0000), None, Some(0x0600_0100), None]
    );
}

#[test]
fn observed_irq_survives_a_cut_in_the_vector_fill() {
    let (mut cpu, mut p, mut bus) = watched(&[0x0009]);
    cpu.s.regs.vbr = 0x0600_1000; // Cache miss on vector 68.
    bus.ram.0[0x1110..0x1114].copy_from_slice(&0x0600_0100_u32.to_be_bytes());
    bus.level = 8;
    let mut line = FetchLine::NONE;
    let mut at = cpu.play_turn(&mut p, &mut bus, &mut line, 0, 1, true);
    assert_eq!(bus.accepted, [0]);
    assert!(bus.handlers.is_empty());
    bus.level = 0;
    let end = 12 * TICK + 1;
    while at < end {
        at = cpu.play_turn(&mut p, &mut bus, &mut line, at, end, true);
    }
    assert_eq!(bus.accepted, [0]);
    assert_eq!(bus.handlers, [(0x0600_0100, end - 1)]);
    assert!(bus.log.is_empty());
    assert!(
        bus.trace.is_empty(),
        "interrupt entry has no instruction operands"
    );
    assert_eq!(cpu.s.regs.pc, 0x0600_0100);
}

#[test]
fn observed_timer_interrupt_follows_the_retiring_instruction() {
    let (mut cpu, mut p, mut bus) = watched(&[0x0009]);
    cpu.s.cache.play_configure(0);
    for (reg, value) in [
        (0xffff_fe60, 0x0300),
        (0xffff_fe66, 61),
        (0xffff_fe10, 8),
        (0xffff_fe14, 0),
        (0xffff_fe15, 1),
    ] {
        cpu.s
            .peripherals
            .play_access(reg, fixture_size(reg - 0xffff_fe00, true), true, value);
    }
    cpu.s.peripherals.play_step(8);
    bus.ram.0[0x10f4..0x10f8].copy_from_slice(&0x0600_0100_u32.to_be_bytes());
    cpu.play_turn(&mut p, &mut bus, &mut no_line(), 0, TICK + 1, true);
    assert_eq!(bus.log, [Some(0x0600_0000), None]);
    assert_eq!(bus.accepted, [TICK]);
    assert_eq!(bus.handlers, [(0x0600_0100, TICK)]);
}

// ADR-0013: a pass that stays asleep is not an instruction boundary, so a
// step on a sleeping CPU stays pending until an interrupt is sampled.
#[test]
fn an_observed_sleep_has_no_boundary_until_it_wakes() {
    let (mut cpu, mut p, mut bus) = watched(&[0x001b, 0x0009]); // SLEEP
    cpu.s.regs.sr = 0xf0; // Wake without accepting a vector.
    let mut line = FetchLine::NONE;
    let mut at = 0;
    while at < 40 * TICK {
        at = cpu.play_turn(&mut p, &mut bus, &mut line, at, at + TICK, true);
    }
    assert!(bus.log.len() > 1);
    assert!(bus.log.iter().all(|e| *e == Some(0x0600_0000)));
    bus.level = 1;
    while !bus.log.contains(&None) && at < 400 * TICK {
        at = cpu.play_turn(&mut p, &mut bus, &mut line, at, at + TICK, true);
    }
    assert!(bus.log.contains(&None));
    assert!(bus.accepted.is_empty() && bus.handlers.is_empty());
}

/// One loop in one cache line. Its first word touches the cache, its second
/// changes the code behind the line, and `ADD #1,R0` fills the rest.
#[test]
fn a_repeated_line_fetch_equals_the_way_search_around_every_cache_change() {
    const WAY: u32 = 3; // The first victim after power on.
    let store = 0x2122; // MOV.L R2,@R1
    let load = 0x6312; // MOV.L @R1,R3
    let nop = 0x0009;
    let add_two = 0x7002_7002;
    for (name, first, r1, r2, refills) in [
        ("no access", nop, 0, 0, false),
        ("associative purge", store, 0x4600_0000, 0, true),
        ("address array", store, 0x6000_0000, 0, true),
        ("data array", store, 0xc000_0008 | WAY << 10, add_two, false),
        ("cache control purge", 0x2120, 0xffff_fe92, 0xd1, true), // MOV.B R2,@R1
        ("hit in the same line", load, 0x0600_0008, 0, false),
        ("other line of the set", load, 0x0600_0400, 0, false),
        ("line of another set", load, 0x0600_0410, 0, false),
    ] {
        let run = |cut: u64, keep: bool| {
            let (mut cpu, mut p) = machine(0x0600_0000);
            cpu.s.cache.play_configure(0xc1);
            cpu.s.regs.r[1] = r1;
            cpu.s.regs.r[2] = r2;
            cpu.s.regs.r[4] = 0x2600_000a;
            cpu.s.regs.r[5] = 0x7003; // ADD #3,R0
            let mut bus = Ram::words(
                0,
                &[
                    first, 0x2451, // MOV.W R5,@R4
                    0x7001, 0x7001, 0x7001, 0x7001, 0xaff8, // BRA to the first word
                    0x7001,
                ],
            );
            let mut at = 0;
            let mut line = FetchLine::NONE;
            while at < 600 * TICK {
                let until = (at + cut).min(600 * TICK);
                if !keep {
                    line = FetchLine::NONE;
                }
                at = cpu.play_turn(&mut p, &mut bus, &mut line, at, until, true);
            }
            (
                (cpu.s.now, cpu.retired, cpu.s.regs.r, cpu.s.regs.pc),
                (cpu.s.cache.tags, cpu.s.cache.lru, cpu.s.cache.ccr),
                cpu.data.bytes().to_vec(),
                (p.phase as u8, p.beat as u8, p.owed, p.peer),
            )
        };
        // A cut at every clock without a kept line always searches the ways.
        let search = run(TICK, false);
        let whole = run(600 * TICK, true);
        for (kind, hinted) in [("one turn", &whole), ("kept", &run(TICK, true))] {
            assert_eq!(hinted.0, search.0, "{name}, {kind}: CPU");
            assert_eq!(hinted.1, search.1, "{name}, {kind}: tags and LRU");
            assert_eq!(hinted.2, search.2, "{name}, {kind}: data array");
            assert_eq!(hinted.3, search.3, "{name}, {kind}: continuation");
        }
        assert!(whole.0.1 > 100, "{name}: the loop must run");
        // The changed word arrives only where the access drops the line.
        let base = (WAY as usize) << 10 | 0xa;
        let expected: &[u8] = match name {
            "data array" => &[0x70, 0x02],
            _ if refills => &[0x70, 0x03],
            _ => &[0x70, 0x01],
        };
        let anywhere = (0..4).any(|way| &whole.2[(way << 10 | 0xa)..][..2] == expected);
        assert!(anywhere, "{name}: {:02x?}", &whole.2[base..][..2]);
    }
}

/// A board whose interrupt level rises after `edge`, and which requests channel
/// 1 of the DMAC after every `period`. With `TURN`, the CPU is observed, so the
/// turn loop executes everything and no stretch starts.
struct Device<'a, const TURN: bool, const CLOCKS: u16> {
    ram: MemBlock,
    rom: [Rom<'a>; 1],
    /// Whether a stretch may use `ram` and `rom`.
    lend: bool,
    stretches: u32,
    edge: u64,
    level: u8,
    sampled: u64,
    period: u64,
    next_request: u64,
    request: bool,
    dreq: usize,
}

impl<const TURN: bool, const CLOCKS: u16> PlayPort for Device<'_, TURN, CLOCKS> {
    const STRETCH: u16 = CLOCKS;
    const OBSERVED: bool = TURN;
    fn instruction(&mut self, _: u32, _: u64) {}
    fn retired(&mut self, _: u64) {}
    fn interrupt(&mut self, at: u64) -> u8 {
        self.sampled = self.sampled.max(at);
        while self.next_request < at {
            self.request = true;
            self.next_request = self.next_request.saturating_add(self.period);
        }
        if self.edge < at { self.level } else { 0 }
    }
    fn quiet_until(&self) -> u64 {
        let edge = if self.edge < self.sampled {
            u64::MAX
        } else {
            self.edge
        };
        edge.min(self.next_request)
    }
    fn direct(&mut self) -> Direct<'_> {
        self.stretches += 1;
        if !self.lend {
            return Direct {
                ram: None,
                rom: &[],
            };
        }
        Direct {
            ram: Some(Lent {
                base: 0x0600_0000,
                block: &mut self.ram,
                fill: 12,
            }),
            rom: &self.rom,
        }
    }
    fn acknowledge_reset(&mut self) {}
    fn requests(&self) -> [bool; 2] {
        core::array::from_fn(|channel| self.request && channel == self.dreq)
    }
    fn release_pwm(&mut self) {
        self.request &= self.dreq != 1;
    }
    fn admit(&mut self, op: Operand, _: u64, _: bool, _: bool, _: bool) -> Admission {
        if op.address < 0x4000 && !op.kind.is_write() {
            Admission::Word(1)
        } else {
            Admission::Denied
        }
    }
    fn effect(&mut self, op: Operand, _: u64, _: bool) -> u32 {
        let at = op.address as usize;
        let bytes = self.rom[0].bytes.get(at..at + op.size as usize);
        bytes.map_or(0, |bytes| {
            bytes.iter().fold(0, |v, &b| (v << 8) | u32::from(b))
        })
    }
    fn sdram(&mut self, op: Operand, _: u64, dma: bool) -> u32 {
        let at = (op.address & 0x3_ffff) as usize;
        let len = op.size as usize;
        // Channel 0 empties what raised its request, like a FIFO.
        self.request &= !dma || op.kind.is_write() || self.dreq != 0;
        if op.kind.is_write() {
            assert!(self.ram.write(at, &op.data.to_be_bytes()[4 - len..]));
        }
        let bytes = &self.ram.bytes()[at..at + len];
        bytes.iter().fold(0, |v, &b| (v << 8) | u32::from(b))
    }
    fn capture(&self, base: u32) -> [u32; 4] {
        let at = (base & 0x3_ffff) as usize;
        let line = &self.ram.bytes()[at..at + 16];
        core::array::from_fn(|i| u32::from_be_bytes(line[4 * i..][..4].try_into().unwrap()))
    }
}

const QUIET_LOOP: [u16; 16] = [
    0x7001, // loop: ADD #1,R0
    0x6312, //       MOV.L @R1,R3
    0x6415, //       MOV.W @R1+,R4
    0x71fe, //       ADD #-2,R1
    0x4210, //       DT R2
    0x8f01, //       BF/S over
    0x330c, //       ADD R0,R3 (slot)
    0x2132, //       MOV.L R3,@R1 (leaves without lent memory)
    0x5511, // over: MOV.L @(4,R1),R5
    0x231f, //       MULS.W R1,R3
    0x061a, //       STS MACL,R6 (defers the interrupt)
    0xe707, //       MOV #7,R7
    0x4710, //       DT R7
    0x8bfd, //       BF to the DT
    0xaff0, //       BRA loop
    0x3530, //       CMP/EQ R3,R5 (slot)
];

/// A processor and its memory before the first turn.
struct Setup {
    ram: alloc::vec::Vec<u8>,
    boot: alloc::vec::Vec<u8>,
    regs: crate::isa::Registers,
    ccr: u8,
    edge: u64,
    timer: (u8, u16, u8),
    clocks: u64,
    /// On-chip registers to write before the first turn.
    chip: alloc::vec::Vec<(u32, Size, u32)>,
    /// Ticks between two DMA requests of the board.
    period: u64,
    /// The channel of these requests.
    dreq: usize,
}

/// What a guest or a saved state can see after a run, and the last edge at
/// which the board was asked for the interrupt level.
#[derive(PartialEq)]
struct Outcome {
    scalars: alloc::vec::Vec<u8>,
    turn: alloc::vec::Vec<u8>,
    array: alloc::vec::Vec<u8>,
    ram: alloc::vec::Vec<u8>,
    retired: u64,
    sampled: u64,
    request: bool,
}

impl Setup {
    /// The same program for the reset state and for the interrupt handler.
    fn program(words: &[u16], edge: u64, timer: (u8, u16, u8)) -> Self {
        let mut ram = alloc::vec![0; 0x4_0000];
        // Level 8 takes autovector 68: the handler is the same loop elsewhere.
        ram[0x1000 + 4 * 68..][..4].copy_from_slice(&0x0600_2000_u32.to_be_bytes());
        for (i, word) in words.iter().enumerate() {
            for base in [0, 0x2000] {
                ram[base + 2 * i..][..2].copy_from_slice(&word.to_be_bytes());
            }
        }
        let mut regs = REGS;
        regs.r[1] = 0x0600_0400;
        regs.r[2] = 5;
        regs.r[15] = 0x0600_3000;
        regs.vbr = 0x0600_1000;
        regs.pc = 0x0600_0000;
        Self {
            ram,
            boot: alloc::vec::Vec::new(),
            regs,
            ccr: 1,
            edge,
            timer,
            clocks: 1500,
            chip: alloc::vec::Vec::new(),
            period: u64::MAX,
            dreq: 1,
        }
    }

    /// Run in turns of at most `cut`, optionally through a saved state at
    /// every turn. Also returns the number of stretches.
    fn run<const TURN: bool, const CLOCKS: u16>(
        &self,
        cut: u64,
        reload: bool,
        lend: bool,
    ) -> (Outcome, u32) {
        use top_state::{MemClass, MemId, Pod, Put, Stateful};
        #[derive(Default)]
        struct Bytes(alloc::vec::Vec<u8>);
        impl Put for Bytes {
            fn put(&mut self, data: &[u8]) {
                self.0.extend_from_slice(data);
            }
        }

        let (mut cpu, mut p) = machine(0);
        cpu.s.regs = self.regs;
        cpu.s.cache.play_configure(self.ccr);
        let (control, compare, status) = self.timer;
        for (address, value) in [
            (0xffff_fe16, u32::from(control)),
            (0xffff_fe14, u32::from(compare >> 8)),
            (0xffff_fe15, u32::from(compare & 255)),
            (0xffff_fe11, u32::from(status)),
        ] {
            cpu.s
                .peripherals
                .play_access(address, Size::Byte, true, value);
        }
        for &(address, size, value) in &self.chip {
            cpu.s.peripherals.play_access(address, size, true, value);
        }
        let id = MemId {
            path: [0; 4],
            key: 2,
        };
        let mut ram = MemBlock::new(id, MemClass::Volatile, self.ram.len());
        assert!(ram.write(0, &self.ram));
        let mut bus = Device::<TURN, CLOCKS> {
            ram,
            rom: [Rom {
                base: 0,
                bytes: &self.boot,
                word: 1,
                fill: 20,
            }],
            lend,
            stretches: 0,
            edge: self.edge,
            level: 8,
            sampled: 0,
            period: self.period,
            next_request: self.period,
            request: false,
            dreq: self.dreq,
        };
        let end = self.clocks * TICK;
        let mut at = 0;
        let mut retired = 0;
        let mut line = FetchLine::NONE;
        while at < end {
            let until = at.saturating_add(cut).min(end);
            at = cpu.play_turn(&mut p, &mut bus, &mut line, at, until, true);
            if reload {
                retired += cpu.retired;
                let mut saved = cpu.s;
                cpu.save_scalars(&mut saved);
                let data = cpu.data.bytes().to_vec();
                let mut turn = Bytes::default();
                p.put(&mut turn);
                (cpu, p) = machine(0);
                cpu.load_scalars(&saved);
                assert!(cpu.data.write(0, &data));
                p.get(&mut turn.0.as_slice()).unwrap();
                line = FetchLine::NONE;
            }
        }

        let (mut scalars, mut turn) = (Bytes::default(), Bytes::default());
        let mut saved = cpu.s;
        cpu.save_scalars(&mut saved);
        saved.put(&mut scalars);
        p.put(&mut turn);
        let outcome = Outcome {
            scalars: scalars.0,
            turn: turn.0,
            array: cpu.data.bytes().to_vec(),
            ram: bus.ram.bytes().to_vec(),
            retired: retired + cpu.retired,
            sampled: bus.sampled,
            request: bus.request,
        };
        (outcome, bus.stretches)
    }
}

/// One cut for the whole run.
const WHOLE: u64 = u64::MAX;

#[test]
fn products_and_frequent_exits_match_observed_turns() {
    let products = [
        0x7301, // ADD #1,R3
        0x232f, // MULS.W R2,R3
        0x041a, // STS MACL,R4
        0x332d, // DMULS.L R2,R3
        0x050a, // STS MACH,R5
        0x0327, // MUL.L R2,R3
        0xaff8, // BRA loop
        0x061a, // STS MACL,R6 (slot)
    ];
    let exits = [
        0xd104, // MOV.L pointer,R1
        0xe303, // MOV #3,R3
        0x7301, // loop: ADD #1,R3
        0x2132, // MOV.L R3,@R1
        0x6312, // MOV.L @R1,R3
        0x7301, // ADD #1,R3
        0x2132, // MOV.L R3,@R1
        0x7401, // ADD #1,R4
        0xaff8, // BRA loop
        0x6412, // MOV.L @R1,R4 (slot)
        0x2600, 0x0800, // pointer: cache-through SDRAM
    ];
    let byte_load = [
        0xd102, // MOV.L pointer,R1
        0x6010, // loop: MOV.B @R1,R0 (leaves the run after the slot)
        0x7301, // ADD #1,R3
        0xaffc, // BRA loop
        0x041a, // STS MACL,R4 (slot)
        0x0009, // padding
        0x2600, 0x0800, // pointer: cache-through SDRAM
    ];
    for (name, program) in [
        ("products", &products[..]),
        ("exits", &exits[..]),
        ("byte load", &byte_load[..]),
    ] {
        let edge = 700 * TICK;
        let timer = (0, 0xffff, 0);
        let setup = Setup::program(program, edge, timer);
        let (turn, _) = setup.run::<true, 10>(WHOLE, false, false);
        for cut in 1..=11 {
            for lend in [false, true] {
                let (run, _) = setup.run::<false, 10>(cut * TICK, true, lend);
                assert!(turn == run, "{name}, cut {cut}, lend {lend}");
            }
        }
    }
}

/// A stretch without lent memory: its clocks and the phase to continue.
fn resident(cpu: &mut Sh7604, line: &mut FetchLine, limit: u16) -> (u16, Phase) {
    let none = Direct {
        ram: None,
        rom: &[],
    };
    let Stretch {
        clocks,
        issue,
        phase,
    } = cpu.stretch(none, line, limit, false);
    assert_eq!(issue, clocks - 1, "nothing here waits");
    (clocks, phase)
}

#[test]
fn stretch_exits_count_the_unfinished_issue_and_preserve_the_last_deferral() {
    let (mut cpu, _) = machine(0x0600_03fc);
    let mut line = FetchLine::NONE;
    cpu.s.word = 0x0009;
    cpu.s.operand = 1;
    cpu.s.irq_defer = true;
    let (issued, phase) = resident(&mut cpu, &mut line, 9);
    assert!(phase == Phase::Fetch);
    assert_eq!(
        (issued, cpu.retired, cpu.s.word, cpu.s.operand),
        (1, 0, 9, 1)
    );
    assert!(cpu.s.irq_defer);

    // MULS.W R2,R3 and STS MACL,R4 occupy the last two words of the array.
    cpu.s.cache.play_fill(cpu.s.regs.pc, 3);
    assert!(
        cpu.data
            .write(cache::RAM_LEN - 4, &[0x23, 0x2f, 0x04, 0x1a])
    );
    cpu.s.regs.r[2] = 3;
    cpu.s.regs.r[3] = 7;
    let (issued, phase) = resident(&mut cpu, &mut line, 9);
    assert!(phase == Phase::Fetch);
    assert_eq!((issued, cpu.retired, cpu.s.regs.r[4]), (3, 2, 21));
    assert_eq!((cpu.s.word, cpu.s.operand), (0x041a, 0));
    assert!(cpu.s.irq_defer);

    // An unretired store cannot consume the transfer's deferral. A retired
    // ADD before the same store must clear it.
    cpu.s.cache.play_fill(cpu.s.regs.pc, 0);
    assert!(cpu.data.write(0, &[0x74, 0x01, 0x21, 0x42]));
    for prefix in [false, true] {
        cpu.s.regs.pc = if prefix { 0x0600_0400 } else { 0x0600_0402 };
        cpu.s.operand = 1;
        let (issued, phase) = resident(&mut cpu, &mut line, 9);
        assert!(phase == Phase::Execute);
        assert_eq!(issued, 1 + u16::from(prefix));
        assert_eq!(cpu.retired, 2 + u64::from(prefix));
        assert_eq!((cpu.s.word, cpu.s.operand), (0x2142, 0));
        assert_eq!(cpu.s.irq_defer, !prefix);
    }
}

#[test]
fn stretch_dispatch_preserves_the_exit_latches_for_every_word() {
    // At the last word of the only resident line, even PC-relative loads
    // miss. All other load bases use the cache-through alias.
    let mut before = REGS;
    before.r = [0x2600_0100; 16];
    before.gbr = 0x2600_0200;
    before.sr = 0x301;
    before.pc = 0x0600_000e;
    let (mut cpu, _) = machine(before.pc);
    cpu.s.cache.play_fill(before.pc, 0);
    let mut line = FetchLine::NONE;
    for word in 0..=u16::MAX {
        assert!(cpu.data.write(14, &word.to_be_bytes()));
        let op = decode(word);
        for slot in [None, Some(0x0600_1000)] {
            cpu.s.regs = before;
            cpu.s.slot = slot;
            cpu.s.operand = 1;
            cpu.s.irq_defer = true;
            let retired = cpu.retired;
            let (issued, phase) = resident(&mut cpu, &mut line, 1);
            assert_eq!((issued, cpu.s.word, cpu.s.operand), (1, word, 0));
            let mut expected = before;
            if crate::isa::register_only(op)
                || crate::isa::internal(op)
                || (crate::isa::branch(op) && slot.is_none())
                || matches!(op, crate::decode::Instruction::Mova)
            {
                let action = expected.execute_decoded(op, word, slot, 0, [0; 2], CONFIG.isa);
                let Action::Retire { slot_target, .. } = action else {
                    panic!("unexpected action for {word:04x}");
                };
                assert!(phase == Phase::Issue, "{word:04x}");
                assert_eq!(cpu.retired, retired + 1);
                assert_eq!(cpu.s.slot, slot_target, "{word:04x}");
                assert_eq!(cpu.s.irq_defer, crate::decode::system_transfer(op));
            } else {
                assert!(phase == Phase::Execute, "{word:04x}");
                assert_eq!(cpu.retired, retired);
                assert_eq!(cpu.s.slot, slot, "{word:04x}");
                assert!(cpu.s.irq_defer);
            }
            assert_eq!(cpu.s.regs, expected, "{word:04x}");
        }
    }
}

#[test]
fn a_stretch_exit_separates_the_retired_word_from_the_pending_slot() {
    let pc = 0x0600_0000;
    let (mut cpu, _) = machine(pc);
    cpu.s.cache.play_fill(pc, 0);
    cpu.s.regs.macl = 42;
    cpu.s.regs.sr = 0xf0;
    // BRA to +6, STS MACL,R4 in the slot, then an unheld store.
    let code = [0xa0, 0x01, 0x04, 0x1a, 0x00, 0x09, 0x21, 0x42];
    assert!(cpu.data.write(0, &code));
    let mut line = FetchLine::NONE;
    let (issued, phase) = resident(&mut cpu, &mut line, 3);
    assert!(phase == Phase::Execute);
    assert_eq!((issued, cpu.retired, cpu.s.regs.r[4]), (3, 2, 42));
    assert_eq!(
        (cpu.s.regs.pc, cpu.s.slot, cpu.s.word),
        (pc + 6, None, 0x2142)
    );
    assert!(cpu.s.irq_defer);

    // Conversely, LDC R0,SR in a delay slot must leave the branch's
    // deferral clear, the target pending and the old interrupt mask intact.
    cpu.s.regs.pc = pc;
    assert!(cpu.data.write(2, &[0x40, 0x0e]));
    let (issued, phase) = resident(&mut cpu, &mut line, 3);
    assert!(phase == Phase::Execute);
    assert_eq!((issued, cpu.retired, cpu.s.regs.sr), (2, 3, 0xf0));
    assert_eq!((cpu.s.regs.pc, cpu.s.slot), (pc + 2, Some(pc + 6)));
    assert_eq!(cpu.s.word, 0x400e);
    assert!(!cpu.s.irq_defer);
}

#[test]
fn a_stretch_wraps_the_data_array_like_the_turn_loop() {
    let (mut cpu, _) = machine(0x0600_03ff);
    cpu.s.cache.play_fill(cpu.s.regs.pc, 3);
    assert!(cpu.data.write(cache::RAM_LEN - 1, &[0xe3]));
    assert!(cpu.data.write(0, &[0x2a]));
    let word = cache::get(&cpu.data, cache::RAM_LEN - 1, Size::Word);
    let (issued, phase) = resident(&mut cpu, &mut no_line(), 1);
    assert!(phase == Phase::Issue);
    assert_eq!((issued, cpu.retired, cpu.s.regs.r[3]), (1, 1, 42));
    assert_eq!(u32::from(cpu.s.word), word);
}

#[test]
fn a_stretch_equals_the_turn_loop_around_a_device_interrupt() {
    // Every edge across more than one pass, on and between clocks.
    for edge in (0..260 * TICK).step_by(TICK as usize / 2 + 1) {
        let setup = Setup::program(&QUIET_LOOP, edge, (0, 0xffff, 0));
        let (turn, _) = setup.run::<true, 10>(WHOLE, false, false);
        for lend in [false, true] {
            let (run, _) = setup.run::<false, 10>(WHOLE, false, lend);
            assert!(turn == run, "edge {edge}, lend {lend}");
        }
        let (turn, _) = setup.run::<true, 200>(WHOLE, false, false);
        let (run, _) = setup.run::<false, 200>(WHOLE, false, true);
        assert!(turn == run, "edge {edge}, long");
    }
}

#[test]
fn a_stretch_equals_the_turn_loop_at_every_cut_and_reload() {
    // The turn limit moves the cut through every position of a stretch.
    let setup = Setup::program(&QUIET_LOOP, 700 * TICK, (0, 0xffff, 0));
    let (turn, _) = setup.run::<true, 10>(WHOLE, false, false);
    let (long, _) = setup.run::<true, 200>(WHOLE, false, false);
    for cut in 1..=25 {
        for reload in [false, true] {
            for lend in [false, true] {
                let (run, _) = setup.run::<false, 10>(cut * TICK, reload, lend);
                assert!(turn == run, "cut {cut}, reload {reload}, lend {lend}");
            }
            let (run, _) = setup.run::<false, 200>(cut * TICK, reload, true);
            assert!(long == run, "cut {cut}, reload {reload}, long");
        }
    }
}

#[test]
fn a_stretch_steps_the_free_running_timer_like_the_turn_loop() {
    // Compare A clears the counter: two ticks in one step would lose one.
    for control in 0..=3 {
        for compare in [0, 1, 2, 7, 0xffff] {
            for status in [0, 1] {
                let timer = (control, compare, status);
                let setup = Setup::program(&QUIET_LOOP, u64::MAX, timer);
                let (turn, _) = setup.run::<true, 200>(WHOLE, false, false);
                let (run, _) = setup.run::<false, 200>(WHOLE, false, true);
                assert!(turn == run, "{timer:?}");
            }
        }
    }
}

/// A loop over every kind of access that a stretch may make. Its first pass
/// fills lines, and R9 walks through memory so that every pass fills more.
const MEMORY_LOOP: [u16; 32] = [
    0xc702, // loop: MOVA constants,R0 (at +12)
    0x640d, //       EXTU.W R0,R4 (boot ROM at 12, cached)
    0x054f, //       MAC.L @R4+,@R5+ (both pointers move)
    0x464f, //       MAC.W @R4+,@R6+
    0xa004, //       BRA over
    0x2f46, //       MOV.L R4,@-R15 (slot)
    0x0102, 0x0304, 0x0506, 0x0708, // constants
    0x67f6, // over: MOV.L @R15+,R7
    0x4f22, //       STS.L PR,@-R15
    0x4f26, //       LDS.L @R15+,PR
    0x4f13, //       STC.L GBR,@-R15
    0x4f17, //       LDC.L @R15+,GBR
    0xe004, //       MOV #4,R0
    0xcf11, //       OR.B #17,@(R0,GBR)
    0xce03, //       XOR.B #3,@(R0,GBR)
    0xcc02, //       TST.B #2,@(R0,GBR)
    0x0829, //       MOVT R8
    0x6992, //       MOV.L @R9,R9 (next line of the walk)
    0x2182, //       MOV.L R8,@R1 (through the cache, which holds the line)
    0x6212, //       MOV.L @R1,R2
    0x2a81, //       MOV.W R8,@R10 (around the cache, which keeps the old)
    0x6311, //       MOV.W @R1,R3
    0x6bb2, //       MOV.L @R11,R11 (boot ROM)
    0x6c81, //       MOV.W @R8,R12 (boot ROM, cached and maybe odd)
    0xe500, //       MOV #0,R5
    0x655c, //       EXTU.B R5,R5
    0xe610, //       MOV #16,R6
    0xafe0, //       BRA loop
    0x7d01, //       ADD #1,R13 (slot)
];

fn memory_loop() -> Setup {
    let mut setup = Setup::program(&MEMORY_LOOP, 900 * TICK, (0, 9, 1));
    setup.regs.gbr = 0x0600_0500;
    setup.regs.r[9] = 0x0600_4000;
    setup.regs.r[10] = 0x2600_0400;
    setup.regs.r[11] = 0x2000_0020;
    // A chain of pointers, one to a line.
    for line in 0..0x400_u32 {
        let at = 0x4000 + 16 * line as usize;
        let next = 0x0600_4000 + 16 * ((line + 1) & 0x3ff);
        setup.ram[at..at + 4].copy_from_slice(&next.to_be_bytes());
    }
    setup.boot = (0..=255).collect();
    setup.boot[0x20..0x24].copy_from_slice(&0x2000_0020_u32.to_be_bytes());
    setup
}

#[test]
fn a_stretch_over_lent_memory_equals_the_turn_loop_at_every_cut() {
    let setup = memory_loop();
    let (short, _) = setup.run::<true, 10>(WHOLE, false, false);
    let (long, _) = setup.run::<true, 200>(WHOLE, false, false);
    assert!(long.retired > 500, "the loop runs: {}", long.retired);
    // The limit moves through every wait of a fill and every issue.
    for cut in (1..=45).chain([199, 200, 201, WHOLE / TICK]) {
        for reload in [false, true] {
            let (run, _) = setup.run::<false, 10>(cut * TICK, reload, true);
            assert!(short == run, "cut {cut}, reload {reload}, short");
            let (run, _) = setup.run::<false, 200>(cut * TICK, reload, true);
            assert!(long == run, "cut {cut}, reload {reload}, long");
        }
    }
}

#[test]
fn code_and_data_in_lent_memory_need_no_turn_loop() {
    let (_, lent) = memory_loop().run::<false, 200>(WHOLE, false, true);
    assert!(lent < 60, "{lent} stretches");

    // A wait in boot ROM around the cache: two words and two issues a pass.
    let mut setup = Setup::program(&[], u64::MAX, (0, 0xffff, 0));
    setup.regs.pc = 0x2000_0000;
    setup.ccr = 0;
    setup.boot = alloc::vec![0xaf, 0xfe, 0x00, 0x09]; // BRA to itself, NOP
    let (turn, _) = setup.run::<true, 200>(WHOLE, false, false);
    let (run, stretches) = setup.run::<false, 200>(WHOLE, false, true);
    assert!(turn == run);
    assert!(run.retired > 740, "{}", run.retired);
    assert!(stretches < 20, "{stretches} stretches");
}

/// A loop that polls the board leaves every stretch after a few instructions, so
/// the turn loop has to keep it. Code after the loop gets its stretches back.
#[test]
fn a_polling_loop_starts_few_stretches() {
    // MOV.W @R1,R0; TST R0,R0; BT to the first; NOP.
    let mut setup = Setup::program(&[0x6011, 0x2008, 0x89fc, 0x0009], u64::MAX, (0, 9, 1));
    setup.regs.r[1] = 0x2600_0400;
    setup.ram[0x400..0x402].fill(0);
    let (turn, _) = setup.run::<true, 200>(WHOLE, false, false);
    for cut in [1, 7, WHOLE / TICK] {
        // Nothing is lent, so the read has to leave.
        let (run, stretches) = setup.run::<false, 200>(cut * TICK, false, false);
        assert!(turn == run, "cut {cut}");
        let passes = run.retired / 3;
        assert!(passes > 150, "{passes} passes");
        assert!(u64::from(stretches) < passes / 4, "{stretches} in {passes}");
    }

    let mut short = super::Short::new();
    let pc = 0x0600_0000;
    for refusals in [0, 1, 3, 7, 15, 31, 63, 63] {
        short.ran(pc, 2, true);
        assert!((0..refusals).all(|_| short.keeps(pc)), "{refusals}");
        assert!(!short.keeps(pc), "a stretch is tried again");
        // The limit ended this one, so it says nothing about the code.
        short.ran(pc, 1, false);
        assert!(!short.keeps(pc));
    }
    // One that was worth it starts the count again.
    short.ran(pc, 3, true);
    short.ran(pc, 2, true);
    assert!(!short.keeps(pc));
}

/// Any program must give the same result, also one with wild pointers,
/// exceptions, misaligned operands and code that overwrites itself.
#[test]
#[allow(clippy::too_many_lines)]
fn a_stretch_equals_the_turn_loop_on_arbitrary_programs() {
    use crate::decode::Instruction as I;

    // One word of each form is as likely as of any other.
    let mut forms = alloc::vec![alloc::vec::Vec::new(); 256];
    for word in 0..=u16::MAX {
        let op = decode(word);
        if !matches!(op, I::Illegal | I::Sleep) {
            forms[op as usize].push(word);
        }
    }
    forms.retain(|words| !words.is_empty());

    let mut seed = 0x2545_f491_u32;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % below
    };
    let mut stretches = 0;
    for program in 0..600 {
        let mut code = |len: usize| -> alloc::vec::Vec<u8> {
            (0..len)
                .flat_map(|_| {
                    let words = &forms[random(forms.len())];
                    let word = words[random(words.len())];
                    // Short branches, so that most of them find code again.
                    match decode(word) {
                        I::Bra | I::Bsr => word & 0xf03f,
                        I::Bt | I::Bf | I::Bts | I::Bfs => word & 0xff1f,
                        _ => word,
                    }
                    .to_be_bytes()
                })
                .collect()
        };
        let mut ram = code(0x800);
        let boot = code(0x100);
        ram.resize(0x4_0000, 0);
        for vector in 0..256 {
            let handler = 0x0600_0000 + 2 * random(0x780) as u32;
            ram[0x1000 + 4 * vector..][..4].copy_from_slice(&handler.to_be_bytes());
        }
        let mut pointer = |reach: usize| {
            let base = [0x0600_0000, 0x0600_0400, 0x2600_0000, 0, 0x2000_0000];
            let offset = random(reach) & if random(8) == 0 { !0 } else { !3 };
            base[random(base.len())] + offset as u32
        };
        let mut regs = REGS;
        for register in &mut regs.r {
            *register = pointer(0x900);
        }
        regs.r[0] = pointer(0x40) & 0x3f;
        regs.r[15] = 0x0600_3000;
        regs.pr = pointer(0x1e0) & !1;
        regs.gbr = pointer(0x900);
        regs.vbr = 0x0600_1000;
        regs.pc = pointer(0x1e0) & !1;
        regs.sr = [0, 0xf1, 0x300][random(3)];
        let setup = Setup {
            ram,
            boot,
            regs,
            ccr: [1, 1, 1, 0, 3, 5, 9][random(7)],
            edge: random(600) as u64 * TICK,
            timer: (random(4) as u8, random(20) as u16, random(2) as u8),
            clocks: 400,
            chip: match program {
                0..400 => alloc::vec::Vec::new(),
                _ => alloc::vec![
                    (DMAOR, Size::Long, random(4).min(1) as u32),
                    (SAR1, Size::Long, 0x2600_0000 + 4 * random(0x200) as u32),
                    (SAR1 + 4, Size::Long, 0x2600_3000),
                    (SAR1 + 8, Size::Long, 1 + random(20) as u32),
                    (SAR1 + 12, Size::Long, 0x5005 | (random(4) << 10) as u32),
                    (VCRDMA1, Size::Long, random(128) as u32),
                    (IPRA, Size::Word, random(0x10000) as u32),
                    (IPRB, Size::Word, random(0x10000) as u32),
                    (TIER, Size::Byte, [0, 2, 4, 8][random(4)]),
                    (WTCSR, Size::Word, [0xa500, 0xa520][random(2)]),
                ],
            },
            period: [7, 50, 90, 400][random(4)] * TICK + random(7) as u64,
            dreq: 1,
        };
        let (long, _) = setup.run::<true, 200>(WHOLE, false, false);
        let (run, count) = setup.run::<false, 200>(WHOLE, false, true);
        assert!(long == run, "program {program}");
        stretches += count;
        let cut = 1 + random(40) as u64;
        let (run, _) = setup.run::<false, 200>(cut * TICK, true, true);
        assert!(long == run, "program {program}, cut {cut}");
        let (short, _) = setup.run::<true, 10>(WHOLE, false, false);
        let (run, _) = setup.run::<false, 10>(cut * TICK, false, true);
        assert!(short == run, "program {program}, cut {cut}, short");
    }
    assert!(stretches > 400, "{stretches}");
}

const SAR0: u32 = 0xffff_ff80;
const SAR1: u32 = 0xffff_ff90;
const VCRDMA1: u32 = 0xffff_ffa8;
const DMAOR: u32 = 0xffff_ffb0;
const IPRA: u32 = 0xffff_fee2;
const IPRB: u32 = 0xffff_fe60;
const TIER: u32 = 0xffff_fe10;
const WTCSR: u32 = 0xffff_fe80;

/// A DMAC or an on-chip source that is on and has nothing to do must not keep
/// the CPU in the turn loop. Once it has something to do, the turn loop must
/// find it after the same instruction.
#[test]
#[allow(clippy::too_many_lines)]
fn a_stretch_equals_the_turn_loop_with_the_dmac_and_the_sources_on() {
    let on = (DMAOR, Size::Long, 1);
    // Words from SDRAM to SDRAM, both through the cache-through area.
    let channel = |base: u32, count: u32, control: u32| {
        [
            (base, Size::Long, 0x2600_5000),
            (base + 4, Size::Long, 0x2600_6000),
            (base + 8, Size::Long, count),
            (base + 12, Size::Long, 0x5401 | control),
        ]
    };
    let words = |parts: &[&[(u32, Size, u32)]]| parts.concat();
    // Name, registers, period of the requests, whether nothing can follow from
    // the setting, and the words that the DMAC has to move.
    let cases = [
        ("the DMAC alone", words(&[&[on]]), 97, true, 0..1),
        (
            "no request",
            words(&[&[on], &channel(SAR1, 9, 0)]),
            u64::MAX,
            true,
            0..1,
        ),
        (
            "requests",
            words(&[&[on], &channel(SAR1, 9, 0)]),
            97,
            false,
            9..10,
        ),
        (
            "requests and the end interrupt",
            words(&[
                &[on, (VCRDMA1, Size::Long, 68), (IPRA, Size::Word, 0x0500)],
                &channel(SAR1, 9, 4),
            ]),
            61,
            false,
            9..10,
        ),
        (
            "requests behind a waiting channel 0",
            words(&[&[on], &channel(SAR0, 9, 0), &channel(SAR1, 9, 0)]),
            97,
            false,
            0..1,
        ),
        (
            "a transfer without requests",
            words(&[&[on], &channel(SAR0, 9, 0x200)]),
            u64::MAX,
            false,
            9..10,
        ),
        (
            "priorities without a source",
            alloc::vec![(IPRA, Size::Word, 0x5550), (IPRB, Size::Word, 0x5500)],
            97,
            true,
            0..1,
        ),
        (
            "the free-running timer",
            alloc::vec![
                (IPRB, Size::Word, 0x0500),
                (0xffff_fe66, Size::Word, 0x4444),
                (TIER, Size::Byte, 8),
            ],
            97,
            false,
            0..1,
        ),
        (
            "the watchdog",
            alloc::vec![
                (IPRA, Size::Word, 0x0050),
                (0xffff_fee4, Size::Word, 0x4400),
                (WTCSR, Size::Word, 0xa520),
            ],
            97,
            false,
            0..1,
        ),
    ];
    for (name, chip, period, quiet, moved) in cases {
        let mut setup = Setup::program(&QUIET_LOOP, 1100 * TICK, (0, 90, 1));
        setup.regs.sr = 0;
        setup.ram[0x5000..0x5012].fill(0x5a);
        let (_, plain) = setup.run::<false, 200>(WHOLE, false, true);
        setup.chip = chip;
        let clocks = if period == u64::MAX { 1 } else { TICK };
        // The request falls on every clock of a stretch, and between clocks.
        for late in 0..=12 {
            setup.period = period
                .saturating_mul(clocks)
                .saturating_add(late * TICK / 2);
            let (turn, _) = setup.run::<true, 200>(WHOLE, false, false);
            let count = turn.ram[0x6000..0x6040].iter().filter(|&&b| b == 0x5a);
            assert!(moved.contains(&(count.count() / 2)), "{name}: words");
            let (run, stretches) = setup.run::<false, 200>(WHOLE, false, true);
            assert!(turn == run, "{name}, late {late}");
            if quiet && period == u64::MAX {
                assert_eq!(stretches, plain, "{name}: stretches");
            }
            assert!(!quiet || stretches >= plain, "{name}: {stretches}");
            let (short, _) = setup.run::<true, 10>(WHOLE, false, false);
            for cut in [1, 2, 3, 7, 11, 40] {
                let (run, _) = setup.run::<false, 200>(cut * TICK, true, true);
                assert!(turn == run, "{name}, late {late}, cut {cut}");
                let (run, _) = setup.run::<false, 10>(cut * TICK, false, true);
                assert!(short == run, "{name}, late {late}, cut {cut}, short");
            }
        }
    }
}

#[test]
fn a_sleep_in_a_stretch_equals_the_turn_loop() {
    // ADD #1,R0; SLEEP; ADD #1,R3; BRA to the first; a slot.
    let code = |slot: u16| [0x7001, 0x001b, 0x7301, 0xaffb, slot];
    // Cached SDRAM, SDRAM around the cache, cached ROM, and ROM around it.
    for (pc, ccr) in [
        (0x0600_0000, 1),
        (0x2600_0000, 1),
        (0, 1),
        (0, 0),
        (0x2000_0000, 1),
    ] {
        for slot in [0x7401, 0x001b] {
            for sr in [0, 0xf0] {
                for edge in
                    (0..7)
                        .map(|i| (397 + i) * TICK - TICK / 2)
                        .chain([0, 600 * TICK, u64::MAX])
                {
                    let mut setup = Setup::program(&code(slot), edge, (0, 9, 1));
                    setup.boot = setup.ram[..0x100].to_vec();
                    setup.ccr = ccr;
                    setup.regs.pc = pc;
                    setup.regs.sr = sr;
                    setup.clocks = 800;
                    let what = alloc::format!("{pc:x}, {ccr}, {slot:x}, {sr:x}, {edge}");
                    let (turn, _) = setup.run::<true, 200>(WHOLE, false, false);
                    let (run, stretches) = setup.run::<false, 200>(WHOLE, false, true);
                    assert!(turn == run, "{what}");
                    assert!(run.retired > 300, "{what}: {} passes", run.retired);
                    if edge == u64::MAX {
                        assert!(stretches < 20, "{what}: {stretches} stretches");
                    }
                    let (short, _) = setup.run::<true, 10>(WHOLE, false, false);
                    for cut in [1, 2, 3, 5, 8, 19, 64] {
                        let (run, _) = setup.run::<false, 200>(cut * TICK, true, true);
                        assert!(turn == run, "{what}, cut {cut}");
                        let (run, _) = setup.run::<false, 10>(cut * TICK, false, true);
                        assert!(short == run, "{what}, cut {cut}, short");
                    }
                }
            }
        }
    }
}

/// Words from SDRAM to SDRAM, both through the cache-through area.
fn transfer(base: u32, count: u32, control: u32) -> [(u32, Size, u32); 4] {
    [
        (base, Size::Long, 0x2600_5000),
        (base + 4, Size::Long, 0x2600_6000),
        (base + 8, Size::Long, count),
        (base + 12, Size::Long, 0x5400 | control),
    ]
}

impl Setup {
    /// Compare every schedule of stretches with the turn loop. Returns what
    /// the turn loop leaves in memory.
    fn same_at_every_cut(&self, what: &str) -> alloc::vec::Vec<u8> {
        let (turn, _) = self.run::<true, 200>(WHOLE, false, false);
        let (run, stretches) = self.run::<false, 200>(WHOLE, false, true);
        assert!(turn == run, "{what}");
        assert!(stretches > 0, "{what}: no stretch");
        let (short, _) = self.run::<true, 10>(WHOLE, false, false);
        for cut in [1, 2, 3, 7, 11, 40] {
            let (run, _) = self.run::<false, 200>(cut * TICK, true, true);
            assert!(turn == run, "{what}, cut {cut}");
            let (run, _) = self.run::<false, 10>(cut * TICK, true, true);
            assert!(short == run, "{what}, cut {cut}, short");
        }
        turn.ram
    }
}

/// Where the transfers of these tests go, and the first interrupt frame.
const MOVED: core::ops::Range<usize> = 0x6000..0x6040;
const FRAME: core::ops::Range<usize> = 0x2ff8..0x3000;

/// The program itself gives the DMAC or a source something to do, and takes it
/// away again, between two stretches.
#[test]
#[allow(clippy::too_many_lines)]
fn a_register_write_between_two_stretches_gives_the_chip_work() {
    let on = (DMAOR, Size::Long, 1);
    // Name, registers, the register that the program writes, its value, what
    // each pass changes in it, the channel of the board requests, and where
    // the work leaves a trace.
    let cases = [
        (
            "CHCR0 without requests",
            [&[on][..], &transfer(SAR0, 90, 0x200)].concat(),
            (SAR0 + 12, Size::Long, 0x5601),
            1,
            1,
            MOVED,
        ),
        (
            "CHCR0 with a request",
            [&[on][..], &transfer(SAR0, 90, 0)].concat(),
            (SAR0 + 12, Size::Long, 0x5401),
            1,
            0,
            MOVED,
        ),
        (
            "CHCR1 with a request",
            [&[on][..], &transfer(SAR1, 90, 0)].concat(),
            (SAR1 + 12, Size::Long, 0x5401),
            1,
            1,
            MOVED,
        ),
        (
            "DMAOR with a request for channel 0",
            transfer(SAR0, 90, 1).to_vec(),
            on,
            1,
            0,
            MOVED,
        ),
        (
            "DMAOR with a request for channel 1",
            transfer(SAR1, 90, 1).to_vec(),
            on,
            1,
            1,
            MOVED,
        ),
        (
            "the priority of a raised timer flag",
            alloc::vec![(0xffff_fe66, Size::Word, 0x4444), (TIER, Size::Byte, 8)],
            (IPRB, Size::Word, 0x0500),
            0x0500,
            1,
            FRAME,
        ),
        (
            "the enable of a raised timer flag",
            alloc::vec![
                (0xffff_fe66, Size::Word, 0x4444),
                (IPRB, Size::Word, 0x0500)
            ],
            (TIER, Size::Byte, 8),
            8,
            1,
            FRAME,
        ),
    ];
    for (name, chip, (address, size, value), change, dreq, trace) in cases {
        let store = match size {
            Size::Byte => 0x2890,
            Size::Word => 0x2891,
            Size::Long => 0x2892,
        };
        let code = [
            0x7001, // loop: ADD #1,R0
            0x7301, //       ADD #1,R3
            0x4210, //       DT R2
            0x8bfb, //       BF loop
            store,  //       MOV R9,@R8
            0x29aa, //       XOR R10,R9
            0xe209, //       MOV #9,R2
            0xaff7, //       BRA loop
            0x7401, //       ADD #1,R4 (slot)
        ];
        for first in 1..=8 {
            let mut setup = Setup::program(&code, u64::MAX, (0, 2, 0));
            setup.ram[0x5000..0x5100].fill(0x5a);
            setup.regs.sr = 0;
            setup.regs.r[2] = first;
            setup.regs.r[8] = address;
            setup.regs.r[9] = value;
            setup.regs.r[10] = change;
            setup.chip.clone_from(&chip);
            setup.period = 61 * TICK + u64::from(first) * TICK / 2;
            setup.dreq = dreq;
            let ram = setup.same_at_every_cut(&alloc::format!("{name}, {first}"));
            assert!(ram[trace.clone()].iter().any(|&b| b != 0), "{name}: idle");
        }
    }
}

/// A source of the chip rises while the CPU sleeps, or in a stretch that is
/// allowed because the source is masked until the program unmasks it.
#[test]
fn a_source_of_the_chip_rises_in_a_sleep_or_behind_the_mask() {
    let end = |vector: u32, base: u32| {
        [
            &[
                (DMAOR, Size::Long, 1),
                (vector, Size::Long, 68),
                (IPRA, Size::Word, 0x0500),
            ][..],
            &transfer(base, 3, 5),
        ]
        .concat()
    };
    let cases = [
        (
            "the free-running timer",
            alloc::vec![
                (IPRB, Size::Word, 0x0500),
                (0xffff_fe66, Size::Word, 0x4444),
                (TIER, Size::Byte, 8),
            ],
            1,
        ),
        (
            "the watchdog",
            alloc::vec![
                (IPRA, Size::Word, 0x0050),
                (0xffff_fee4, Size::Word, 0x4400),
                (WTCSR, Size::Word, 0xa520),
            ],
            1,
        ),
        ("the end of channel 0", end(VCRDMA1 - 8, SAR0), 0),
        ("the end of channel 1", end(VCRDMA1, SAR1), 1),
    ];
    // ADD #1,R0; SLEEP; ADD #1,R3; BRA to the first; NOP.
    let asleep = [0x7001, 0x001b, 0x7301, 0xaffb, 0x0009];
    let masked = [
        0x7001, // loop: ADD #1,R0
        0x7301, //       ADD #1,R3
        0x4210, //       DT R2
        0x8bfb, //       BF loop
        0x470e, //       LDC R7,SR (unmask)
        0x7401, //       ADD #1,R4
        0x7401, //       ADD #1,R4
        0x460e, //       LDC R6,SR (mask)
        0xe209, //       MOV #9,R2
        0xaff5, //       BRA loop
        0x7501, //       ADD #1,R5 (slot)
    ];
    for (name, chip, dreq) in cases {
        for (code, sr) in [(&asleep[..], 0), (&masked[..], 0xf0)] {
            for lead in 0..8 {
                // Leading ADDs move the source through the program.
                let code = [&alloc::vec![0x7001; lead][..], code].concat();
                let mut setup = Setup::program(&code, u64::MAX, (0, 40, 1));
                setup.regs.sr = sr;
                setup.regs.r[6] = 0xf0;
                setup.regs.r[7] = 0;
                setup.chip.clone_from(&chip);
                setup.period = 97 * TICK;
                setup.dreq = dreq;
                let what = alloc::format!("{name}, mask {sr:x}, {lead}");
                let ram = setup.same_at_every_cut(&what);
                assert!(ram[FRAME].iter().any(|&b| b != 0), "{what}: no entry");
            }
        }
    }
}

#[test]
fn play_faults_before_strobing_a_misaligned_or_wrong_width_register() {
    for (word, address) in [
        (0x2121, 0xffff_ff0b), // mov.w r2,@r1
        (0x6211, 0xffff_ff0b), // mov.w @r1,r2
        (0x2121, 0xffff_fee1), // odd INTC word
        (0x2122, 0xffff_ff0a), // unaligned long
        (0x2122, 0xffff_fee0), // long on the FE page
        (0x2120, 0xffff_ff08), // byte on the FF page
    ] {
        let (mut cpu, mut p, mut bus) = watched(&[word, 0x001b]);
        cpu.s.regs.r[1] = address;
        cpu.s.regs.r[2] = 3;
        bus.ram.0[0x1024..0x1028].copy_from_slice(&0x0600_0100_u32.to_be_bytes());
        bus.ram.0[0x100..0x102].copy_from_slice(&0x001b_u16.to_be_bytes());
        let mut line = FetchLine::NONE;
        let mut at = 0;
        while bus.log.len() < 3 && at < 100 * TICK {
            at = cpu.play_turn(&mut p, &mut bus, &mut line, at, at + TICK, true);
        }
        assert_eq!(bus.log.get(2), Some(&Some(0x0600_0100)), "{address:x}");
        assert_eq!(&bus.ram.0[0x1ff8..0x1ffc], &0x0600_0002_u32.to_be_bytes());
        assert_eq!(cpu.s.regs.r[2], 3);
        assert!(!cpu.s.peripherals.external_vectors());
        assert_eq!(
            cpu.s
                .peripherals
                .play_access(0xffff_ff0a, Size::Word, false, 0),
            0
        );
    }
}

#[test]
fn play_reads_modifies_and_writes_one_intc_lane() {
    // Program the edge select by word and set the vector mode through the
    // low byte. Reading the word must still find the high byte intact.
    let (mut cpu, mut p, mut bus) = watched(&[
        0x2121, // mov.w r2,@r1
        0x6030, // mov.b @r3,r0
        0xcb01, // or #1,r0
        0x2300, // mov.b r0,@r3
        0x6411, // mov.w @r1,r4
        0x6510, // mov.b @r1,r5
        0x001b,
    ]);
    cpu.s.regs.r[1] = 0xffff_fee0;
    cpu.s.regs.r[2] = 0x0100;
    cpu.s.regs.r[3] = 0xffff_fee1;
    let mut line = FetchLine::NONE;
    let mut at = 0;
    while cpu.retired < 6 && at < 100 * TICK {
        at = cpu.play_turn(&mut p, &mut bus, &mut line, at, at + TICK, true);
    }
    assert_eq!(cpu.s.regs.r[4], 0x0101);
    assert_eq!(cpu.s.regs.r[5], 1);
    assert!(cpu.s.peripherals.external_vectors());
    assert!(cpu.s.peripherals.nmi_rising());
}
