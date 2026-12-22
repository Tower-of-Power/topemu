// SPDX-License-Identifier: MPL-2.0
//! Differential tests against the ordinary one-clock RISC pipeline.

use std::collections::BTreeSet;

use top_jrisc::{Bus, Cpu, Kind, LocalStop, Request, Tick, Variant, Width};

const NOP: u16 = ins(57, 0, 0);

const fn ins(op: u16, a: u16, b: u16) -> u16 {
    (op << 10) | (a << 5) | b
}

#[derive(Default, Debug, Eq, PartialEq)]
struct TestBus(Vec<(u64, Request)>);

impl Bus for TestBus {
    fn access(&mut self, now: u64, request: Request) -> Option<u64> {
        self.0.push((now, request));
        (now >= 10).then_some(match request.kind {
            Kind::Fetch => u64::from(pair(NOP, NOP, false)),
            Kind::Read | Kind::Write => 0x1234,
        })
    }

    fn local(&mut self, now: u64, request: Request) -> u64 {
        self.0.push((now, request));
        0x4567
    }
}

fn pair(first: u16, second: u16, little: bool) -> u32 {
    let row = (u32::from(first) << 16) | u32::from(second);
    if little { row.rotate_left(16) } else { row }
}

fn program(variant: Variant, words: &[u16], little: bool) -> Cpu {
    let mut cpu = Cpu::new(variant);
    for (row, chunk) in (0..).zip(words.chunks(2)) {
        let address = variant.sram_base() + 4 * row;
        assert!(cpu.write_local(
            address,
            pair(chunk[0], *chunk.get(1).unwrap_or(&NOP), little)
        ));
    }
    if little {
        assert!(cpu.write_local(variant.control_base() + 12, 1));
    }
    assert!(cpu.write_local(variant.control_base() + 20, 1));
    cpu
}

fn assert_same(seed: u32, scalar: &Cpu, batch: &Cpu) {
    if scalar.state() == batch.state() {
        return;
    }
    let at = scalar.now();
    let pc = scalar.pc();
    let scalar_state = scalar.state().continuation();
    let batch_state = batch.state().continuation();
    if scalar_state != batch_state {
        let expected = format!("{scalar_state:#?}");
        let got = format!("{batch_state:#?}");
        let mut field = "continuation";
        for (a, b) in expected.lines().zip(got.lines()) {
            if let Some(name) = a.strip_prefix("    ").filter(|name| !name.starts_with(' ')) {
                field = name.split(':').next().unwrap_or(name);
            }
            assert_eq!(a, b, "seed {seed:#x}, tick {at}, PC {pc:#x}, field {field}");
        }
        panic!("seed {seed:#x}, tick {at}, PC {pc:#x}, continuation length differs");
    }
    let base = scalar.variant().sram_base();
    for offset in (0..scalar.variant().sram_size()).step_by(4) {
        let address = base + offset;
        assert_eq!(
            scalar.read_local(address),
            batch.read_local(address),
            "seed {seed:#x}, tick {at}, PC {pc:#x}, SRAM {address:#x}"
        );
    }
    panic!("seed {seed:#x}, tick {at}, PC {pc:#x}, unused SRAM differs");
}

fn record_write(variant: Variant, tick: &Tick, dirty: &mut BTreeSet<u32>) {
    if let Some(write) = tick.transfer
        && write.kind == Kind::Write
        && write.seq.is_none()
    {
        let offset = write.address.wrapping_sub(variant.sram_base());
        if offset < variant.sram_size() {
            dirty.insert(offset / 4);
            if write.width == Width::Phrase {
                dirty.insert(offset / 4 + 1);
            }
        }
    }
}

fn compare_windows(scalar: &mut Cpu, batch: &mut Cpu, seed: u32, span: u64, end: u64) {
    let mut scalar_bus = TestBus::default();
    let mut batch_bus = TestBus::default();
    let mut saw_write = false;
    while scalar.now() < end {
        let limit = (scalar.now() + span).min(end);
        let run = batch.run_local(limit);
        assert!(run.now >= scalar.now() && run.now <= limit);
        let mut expected = BTreeSet::new();
        while scalar.now() < run.now {
            let tick = scalar.tick(&mut scalar_bus, false);
            record_write(scalar.variant(), &tick, &mut expected);
        }
        assert_eq!(
            run.dirty.rows().collect::<Vec<_>>(),
            expected.iter().copied().collect::<Vec<_>>(),
            "seed {seed:#x}, tick {}, PC {:#x}, dirty SRAM",
            run.now,
            scalar.pc()
        );
        assert_eq!(run.dirty.is_empty(), expected.is_empty());
        saw_write |= !expected.is_empty();
        assert_same(seed, scalar, batch);
        assert_eq!(scalar_bus, batch_bus);
        if run.stop == LocalStop::Deadline {
            assert_eq!(run.now, limit);
        } else {
            assert!(run.now < limit);
            assert_eq!(
                scalar.tick(&mut scalar_bus, false),
                batch.tick(&mut batch_bus, false),
                "seed {seed:#x}, tick {}, stop {:?}",
                run.now,
                run.stop
            );
            assert_same(seed, scalar, batch);
        }
    }
    assert_eq!(scalar_bus, batch_bus);
    assert!(
        saw_write,
        "seed {seed:#x}, span {span} never batched a write"
    );
}

struct Random(u32);

impl Random {
    fn next(&mut self) -> u16 {
        let mut bits = self.0;
        bits ^= bits << 13;
        bits ^= bits >> 17;
        bits ^= bits << 5;
        self.0 = bits;
        let [a, b, _, _] = bits.to_le_bytes();
        u16::from_le_bytes([a, b])
    }
}

fn generated(variant: Variant, seed: u32, little: bool) -> Cpu {
    let mut random = Random(seed);
    // The store at the top rewrites a row that was fetched on the previous
    // edge. Successive trips alternate the patch to exercise cache reuse and
    // stale prefetch during the same window.
    let mut words = vec![ins(47, 17, 18), NOP, ins(35, 1, 1), NOP];
    for _ in 0..96 {
        let a = 1 + random.next() % 12;
        let b = 1 + random.next() % 12;
        let q = random.next() & 31;
        let pattern = random.next() & 31;
        match pattern {
            0 => words.extend([ins(38, 0, b), random.next(), random.next()]),
            1 => words.extend([ins(53, 2, 1 + (q & 1)), ins(3, q, b), ins(30, a, b)]),
            2 => words.extend([ins(21, a, b), ins(0, b, b)]),
            3 => words.extend([ins(36, a, b), ins(37, b, a)]),
            4 => words.extend([ins(18, a, b), ins(20, a, b), ins(19, 0, b)]),
            5 => words.extend([ins(47, 16, b), ins(41, 16, a)]),
            6 => words.extend([ins(45, 16, b), ins(39, 16, a), ins(40, 16, b)]),
            7 => words.extend([ins(49, q, b), ins(43, q, a)]),
            8 => words.extend([ins(61, 20, b), ins(59, 20, a)]),
            9 => words.extend([ins(41, 22, b), ins(1, a, b)]),
            10 if variant == Variant::Gpu => words.extend([ins(48, 16, b), ins(42, 16, a)]),
            11 => words.extend([ins(54, a, b), ins(0, b, a)]),
            12 => words.extend([ins(51, 0, b), ins(31, q, b)]),
            _ => words.push(ins(pattern, a, b)),
        }
    }
    words.extend([ins(52, 19, 0), ins(11, 21, 18)]);
    let mut cpu = program(variant, &words, little);
    let base = variant.sram_base();
    let initial = pair(ins(35, 1, 1), NOP, little);
    let patched = pair(ins(35, 2, 1), NOP, little);
    for bank in 0..=1 {
        for reg in 1..=12 {
            cpu.set_register(bank, reg, u32::from(random.next()));
        }
        for (reg, value) in [
            (14, base + 0x800),
            (15, base + 0x900),
            (16, base + 0xa00),
            (17, base + 4),
            (18, patched),
            (19, base),
            (20, 12),
            (21, initial ^ patched),
            (22, variant.control_base()),
        ] {
            cpu.set_register(bank, reg, value);
        }
    }
    assert!(cpu.write_local(
        variant.control_base(),
        if seed & 1 == 0 { 0 } else { 1 << 14 }
    ));
    assert!(cpu.write_local(variant.control_base() + 4, 3));
    assert!(cpu.write_local(variant.control_base() + 28, (seed >> 1) & 1));
    cpu
}

#[test]
fn generated_programs_match_at_every_window() {
    for variant in [Variant::Gpu, Variant::Dsp] {
        for seed in [1, 7, 0x6358_3bb0, 0x3e19_4406, 0xf000_8001, 0xdeaf_cafe] {
            for span in [1, 3, 10, 23, 71, 100] {
                let mut scalar = generated(variant, seed, seed & 4 != 0);
                let mut batch = Cpu::from_state(scalar.state()).unwrap();
                compare_windows(&mut scalar, &mut batch, seed, span, 1536);
            }
        }
    }
}

fn stop_at(batch: &mut Cpu, edge: u64, reason: LocalStop) {
    let mut scalar = Cpu::from_state(batch.state()).unwrap();
    let mut bus = TestBus::default();
    let run = batch.run_local(edge + 20);
    assert_eq!((run.now, run.stop), (edge, reason));
    while scalar.now() < edge {
        scalar.tick(&mut bus, false);
    }
    assert!(bus.0.is_empty());
    assert_same(0, &scalar, batch);
    let mut batch_bus = TestBus::default();
    assert_eq!(
        scalar.tick(&mut bus, false),
        batch.tick(&mut batch_bus, false)
    );
    assert_eq!(bus, batch_bus);
    assert_same(0, &scalar, batch);
}

#[test]
fn stops_at_gateway_post() {
    let v = Variant::Gpu;
    for op in [41, 47] {
        let mut cpu = program(v, &[ins(op, 1, 2), NOP, NOP, NOP], false);
        cpu.set_register(0, 1, 0x4000);
        stop_at(&mut cpu, 2, LocalStop::Gateway);
    }
    let mut cpu = program(v, &[ins(60, 1, 2), NOP, NOP, NOP], false);
    cpu.set_register(0, 14, 0x4000);
    stop_at(&mut cpu, 4, LocalStop::Gateway);
    let mut cpu = program(v, &[ins(52, 1, 0), NOP], false);
    cpu.set_register(0, 1, 0x4000);
    stop_at(&mut cpu, 5, LocalStop::Gateway);
}

#[test]
fn stops_at_device_and_control_effects() {
    for (variant, device) in [(Variant::Gpu, 0xf0_2200), (Variant::Dsp, 0xf1_d000)] {
        for op in [41, 47] {
            let mut cpu = program(variant, &[ins(op, 1, 2), NOP], false);
            cpu.set_register(0, 1, device);
            stop_at(&mut cpu, 2, LocalStop::Device);
        }
        for offset in [0, 4, 12, 16, 20, 28] {
            let mut cpu = program(variant, &[ins(47, 1, 2), NOP], false);
            cpu.set_register(0, 1, variant.control_base() + offset);
            stop_at(&mut cpu, 2, LocalStop::ControlWrite);
        }
    }
}

#[test]
fn stops_for_irq_single_step_matrix_and_idle() {
    let v = Variant::Gpu;
    stop_at(&mut Cpu::new(v), 0, LocalStop::Stopped);

    let mut cpu = program(v, &[NOP], false);
    assert!(cpu.write_local(v.control_base() + 20, 1 | 8 | 16));
    stop_at(&mut cpu, 0, LocalStop::SingleStep);

    let mut cpu = program(v, &[NOP], false);
    assert!(cpu.write_local(v.control_base() + 20, 1 | 2));
    stop_at(&mut cpu, 0, LocalStop::CpuInterrupt);

    let mut cpu = program(v, &[NOP], false);
    assert!(cpu.write_local(v.control_base(), 1 << 4));
    cpu.set_register(0, 31, v.sram_base() + 0x100);
    cpu.assert_irq(0);
    stop_at(&mut cpu, 0, LocalStop::Interrupt);

    let mut cpu = program(v, &[ins(54, 1, 2), NOP], false);
    stop_at(&mut cpu, 2, LocalStop::Matrix);
}

#[test]
fn a_divider_stall_can_be_cut_at_every_clock() {
    let v = Variant::Dsp;
    for cut in 0..=24 {
        let mut batch = program(v, &[ins(21, 1, 2), ins(0, 2, 3), NOP], false);
        batch.set_register(0, 1, 17);
        batch.set_register(0, 2, 0xfabc_1234);
        let mut scalar = Cpu::from_state(batch.state()).unwrap();
        for end in [cut, 25] {
            let run = batch.run_local(end);
            assert_eq!((run.now, run.stop), (end, LocalStop::Deadline));
            while scalar.now() < end {
                scalar.tick(&mut TestBus::default(), false);
            }
            assert_same(0, &scalar, &batch);
        }
    }
}

#[test]
fn an_indexed_flags_store_holds_refill_until_its_effect() {
    let v = Variant::Gpu;
    let mut cpu = program(v, &[ins(53, 1, 0), ins(49, 1, 2), NOP], false);
    cpu.set_register(0, 14, v.control_base() - 4);
    // Branch issue at 1, indexed delay-slot store at 2, data capture at 3
    // and FLAGS write at 5. The refill count holds on both intervening edges.
    stop_at(&mut cpu, 5, LocalStop::ControlWrite);
}

#[test]
fn host_sram_writes_can_replace_a_cached_instruction() {
    let v = Variant::Gpu;
    let base = v.sram_base();
    for write_word in [false, true] {
        let mut batch = program(v, &[ins(35, 1, 3), NOP], false);
        assert_eq!(batch.run_local(3).stop, LocalStop::Deadline);
        assert_eq!(batch.registers(0)[3], 1);
        let mut scalar = Cpu::from_state(batch.state()).unwrap();
        for cpu in [&mut scalar, &mut batch] {
            if write_word {
                assert!(cpu.host_write_word(base, ins(35, 9, 3)));
                assert!(cpu.host_write_word(base + 2, NOP));
            } else {
                assert!(cpu.write_local(base + 0x8000, pair(ins(35, 9, 3), NOP, false)));
            }
            assert!(cpu.write_local(v.control_base() + 16, base));
        }
        let limit = batch.now() + 3;
        assert_eq!(batch.run_local(limit).stop, LocalStop::Deadline);
        while scalar.now() < limit {
            scalar.tick(&mut TestBus::default(), false);
        }
        assert_same(0, &scalar, &batch);
        assert_eq!(batch.registers(0)[3], 9);
    }
}

#[test]
fn reversible_window_restores_first_value_and_prefetch() {
    let v = Variant::Gpu;
    let base = v.sram_base();
    let mut batch = program(
        v,
        &[ins(47, 1, 2), ins(47, 1, 3), ins(52, 4, 0), NOP],
        false,
    );
    batch.set_register(0, 1, base + 4);
    batch.set_register(0, 2, pair(ins(52, 4, 0), ins(35, 7, 5), false));
    batch.set_register(0, 3, pair(ins(52, 4, 0), ins(35, 9, 5), false));
    batch.set_register(0, 4, base);
    let scalar = Cpu::from_state(batch.state()).unwrap();
    let mut undo = top_jrisc::LocalUndo::default();
    let run = batch.run_local_reversible(120, &mut undo);
    assert_eq!(run.dirty.rows().collect::<Vec<_>>(), [1]);
    assert_ne!(scalar.state(), batch.state());
    batch.undo_local(&mut undo);
    assert_same(0, &scalar, &batch);

    let mut scalar = scalar;
    compare_windows(&mut scalar, &mut batch, 0, 13, 75);
}

#[test]
fn a_posted_operand_allows_independent_issue_then_parks() {
    for v in [Variant::Gpu, Variant::Dsp] {
        let mut batch = program(
            v,
            &[
                ins(41, 1, 2),
                ins(35, 7, 7),
                ins(35, 8, 8),
                ins(0, 2, 3),
                NOP,
            ],
            false,
        );
        batch.set_register(0, 1, 0x4000);
        let mut scalar = Cpu::from_state(batch.state()).unwrap();
        let mut plain_bus = TestBus::default();
        let mut batch_bus = TestBus::default();
        for _ in 0..3 {
            assert_eq!(
                scalar.tick(&mut plain_bus, false),
                batch.tick(&mut batch_bus, false)
            );
        }
        let run = batch.run_local(10);
        assert_eq!(run.stop, LocalStop::WaitingGateway);
        assert_eq!(batch.registers(0)[8], 8);
        assert_eq!(batch.registers(0)[3], 0);
        batch.advance_gateway_wait_clocks(10 - batch.now());
        while scalar.now() < batch.now() {
            scalar.tick(&mut plain_bus, false);
        }
        assert_same(0, &scalar, &batch);
        assert_eq!(
            scalar.tick(&mut plain_bus, false),
            batch.tick(&mut batch_bus, false)
        );
        assert_same(0, &scalar, &batch);
    }
}

#[test]
fn an_external_prefetch_can_wait_through_multiple_clocks() {
    for v in [Variant::Gpu, Variant::Dsp] {
        let mut batch = program(v, &[ins(52, 1, 0), NOP], false);
        batch.set_register(0, 1, 0x4000);
        let mut scalar = Cpu::from_state(batch.state()).unwrap();
        let mut plain_bus = TestBus::default();
        let mut batch_bus = TestBus::default();
        for _ in 0..6 {
            scalar.tick(&mut plain_bus, false);
            batch.tick(&mut batch_bus, false);
        }
        let wait = batch.run_local_fenced(10);
        assert_eq!(wait.stop, LocalStop::WaitingGateway);
        batch.advance_gateway_wait_clocks(10 - batch.now());
        while scalar.now() < batch.now() {
            scalar.tick(&mut plain_bus, false);
        }
        assert_same(0, &scalar, &batch);
        assert_eq!(
            scalar.tick(&mut plain_bus, false),
            batch.tick(&mut batch_bus, false)
        );
        assert_same(0, &scalar, &batch);
    }
}
