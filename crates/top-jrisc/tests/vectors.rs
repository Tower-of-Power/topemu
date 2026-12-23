// SPDX-License-Identifier: MPL-2.0
//! Synthetic vectors encoded directly from the opcode tables in lib.rs.
use top_jrisc::{Bus, Cpu, Kind, Op, Request, Tick, Variant, Width, decode};
use top_state::{Pod, Put};

const NOP: u16 = ins(57, 0, 0);
const EXTERNAL: u32 = 0x1000;
/// `JR` to itself. Empty SRAM decodes as `ADD R0,R0`, which changes R0 and flags.
const HALT: u16 = ins(53, 31, 0);

const fn ins(op: u16, a: u16, b: u16) -> u16 {
    (op << 10) | (a << 5) | b
}

#[derive(Clone, Default)]
struct FixtureBus {
    ready: u64,
    program: Option<u32>,
    posted: Vec<(u64, Request)>,
    completed: Vec<(u64, Request)>,
    device: Vec<(u64, Request)>,
}

impl Bus for FixtureBus {
    fn access(&mut self, now: u64, request: Request) -> Option<u64> {
        if self.posted.last().is_none_or(|(_, old)| *old != request) {
            self.posted.push((now, request));
        }
        if now < self.ready {
            return None;
        }
        self.completed.push((now, request));
        Some(match (request.kind, request.width) {
            (Kind::Fetch, _) => u64::from(self.program.unwrap_or(0xe400_e400)),
            (Kind::Read, Width::Phrase) => 0x89ab_cdef_1234_5678,
            (Kind::Read, _) => 0x1234_5678,
            (Kind::Write, _) => 0,
        })
    }

    fn local(&mut self, now: u64, request: Request) -> u64 {
        self.device.push((now, request));
        0x805
    }
}

fn program(variant: Variant, words: &[u16]) -> Cpu {
    let mut cpu = Cpu::new(variant);
    let base = variant.sram_base();
    for (row, pair) in (0..).zip(words.chunks(2)) {
        let value = (u32::from(pair[0]) << 16) | u32::from(*pair.get(1).unwrap_or(&NOP));
        assert!(cpu.write_local(base + 4 * row, value));
    }
    assert!(cpu.write_local(variant.control_base() + 20, 1));
    cpu
}

fn run(cpu: &mut Cpu, bus: &mut FixtureBus, ticks: usize) -> Vec<Tick> {
    (0..ticks).map(|_| cpu.tick(bus, false)).collect()
}

fn run_local(cpu: &mut Cpu, ticks: usize) -> Vec<Tick> {
    run(cpu, &mut FixtureBus::default(), ticks)
}

#[test]
fn stopped_clock_fast_path_keeps_pending_load_and_resumes_after_restore() {
    let mut fast = program(Variant::Gpu, &[ins(41, 0, 1), ins(0, 1, 2), NOP]);
    fast.set_register(0, 0, EXTERNAL);
    let mut plain = Cpu::from_state(fast.state()).unwrap();
    let mut bus = FixtureBus {
        ready: 9,
        ..FixtureBus::default()
    };
    let mut plain_bus = bus.clone();
    let ctrl = Variant::Gpu.control_base() + 20;
    for edge in 0..24 {
        if edge == 4 || edge == 18 {
            let go = u32::from(edge == 18);
            assert!(fast.write_local(ctrl, go));
            assert!(plain.write_local(ctrl, go));
        }
        if edge == 7 || edge == 14 {
            fast = Cpu::from_state(fast.state()).unwrap();
        }
        assert_eq!(
            fast.tick(&mut bus, false),
            plain.tick_debug(&mut plain_bus, false).0
        );
        assert_eq!(fast.state(), plain.state());
    }
    assert_eq!(bus.posted, plain_bus.posted);
    assert_eq!(bus.completed, plain_bus.completed);
    assert_eq!(fast.registers(0)[1], 0x1234_5678);
}

#[test]
fn arithmetic_and_logical_vectors() {
    // op, A, source, old destination, start ZNC, expected destination, final ZNC
    let vectors = [
        (0, 1, 1, u32::MAX, 0, 0, 3),
        (1, 1, u32::MAX, 9, 2, 9, 2),
        (2, 0, 0, 1, 7, 33, 0),
        (3, 0, 0, u32::MAX, 5, 31, 5),
        (4, 1, 2, 1, 0, u32::MAX, 6),
        (5, 1, u32::MAX, 9, 2, 9, 2),
        (6, 0, 0, 0, 0, 0xffff_ffe0, 6),
        (7, 1, 0, 1, 4, 0, 4),
        (8, 0, 0, 1, 0, u32::MAX, 6),
        (9, 1, 0xa5, 0x5a, 2, 0, 3),
        (10, 1, 0x80, 0x05, 2, 0x85, 2),
        (11, 1, 0xff, 0xff, 2, 0, 3),
        (12, 0, 0, 0, 2, u32::MAX, 6),
        (13, 5, 0, 1, 6, 1, 7),
        (14, 31, 0, 0, 2, 0x8000_0000, 6),
        (15, 31, 0, 0x8000_0000, 2, 0, 3),
        (16, 1, 0xffff, 0xffff, 2, 0xfffe_0001, 6),
        (17, 1, 0xffff, 2, 2, 0xffff_fffe, 6),
        (22, 0, 0, 0x8000_0000, 1, 0x8000_0000, 6),
        (23, 1, 0x8000_0000, 0x8000_0001, 0, 0, 3),
        (24, 0, 0, 0x8000_0001, 0, 0, 3),
        (25, 0, 0, 0x8000_0001, 0, 0, 3),
        (26, 1, 32, 0x8000_0000, 2, u32::MAX, 4),
        (27, 0, 0, 0x8000_0001, 0, u32::MAX, 6),
        (28, 1, 33, 1, 2, 0x8000_0000, 4),
        (29, 0, 0, 0x8000_0000, 0, 0x8000_0000, 6),
        (30, 1, 7, 7, 2, 7, 1),
        (31, 31, 0, 0, 0, 0, 2),
        (32, 0, 0, 0xffff_ffff, 2, 0, 3),
        (33, 0, 0, 0x10000, 2, 0xffff, 2),
        (55, 1, 0xbf80_0123, 0, 2, 0xff80_0123, 6),
        (56, 1, 0, 0, 2, 0xffff_ffe0, 6),
        (56, 1, 0x8000_0000, 0, 2, 8, 2),
        (62, 0, 0, 0x100_0000, 2, 0xff_ffff, 2),
        (63, 0, 0, 0x0281_405a, 7, 0xaa5a, 7),
        (63, 9, 0, 0xaa5a, 7, 0x0281_405a, 7),
    ];
    for (op, a, source, dest, flags, expected, final_flags) in vectors {
        let mut cpu = program(Variant::Gpu, &[ins(op, a, 2), NOP, NOP, NOP]);
        cpu.set_register(0, 1, source);
        cpu.set_register(0, 2, dest);
        cpu.write_local(Variant::Gpu.control_base(), flags);
        run_local(&mut cpu, 4);
        assert_eq!(
            (cpu.registers(0)[2], cpu.flags()),
            (expected, final_flags),
            "op {op}, A {a}"
        );
    }
}

#[test]
fn dsp_overlays_and_gpu_distinctions() {
    let vectors = [
        (32, 1, 0x100, 0x1ff, 0),
        (33, 0, 0xffff_7fff, 0xffff_8000, 4),
        (42, 0, 0x8000_0000, 0x8000_0000, 4),
        (48, 0, 1, 0x8000_0000, 4),
        (62, 0, 0x8020_0000, 0x8020_0000, 0),
        (63, 1, u32::MAX, 0xff00, 2),
    ];
    for (op, a, dest, expected, flags) in vectors {
        let mut cpu = program(Variant::Dsp, &[ins(op, a, 2), NOP, NOP, NOP]);
        cpu.set_register(0, 2, dest);
        cpu.write_local(Variant::Dsp.control_base() + 24, 0xff00);
        run_local(&mut cpu, 4);
        assert_eq!(
            (cpu.registers(0)[2], cpu.flags()),
            (expected, flags),
            "op {op}"
        );
    }
    assert_eq!(decode(Variant::Gpu, ins(42, 0, 0)).op, Op::Loadp);
    assert_eq!(decode(Variant::Dsp, ins(42, 0, 0)).op, Op::Sat32s);
}

#[test]
fn moves_banks_mac_and_matrix() {
    for variant in [Variant::Gpu, Variant::Dsp] {
        let mut cpu = program(
            variant,
            &[
                ins(38, 0, 1),
                0xfffe,
                0xffff,
                ins(35, 3, 2),
                ins(36, 1, 3),
                ins(37, 3, 4),
                ins(34, 4, 5),
                ins(18, 5, 2),
                ins(20, 5, 2),
                ins(19, 0, 6),
                ins(54, 7, 8),
                ins(51, 0, 9),
                NOP,
            ],
        );
        let ctrl = variant.control_base();
        let base = variant.sram_base();
        cpu.write_local(ctrl + 4, 3);
        cpu.write_local(ctrl + 8, 0x1400);
        cpu.write_local(base + 0x400, 4);
        cpu.write_local(base + 0x404, 5);
        cpu.write_local(base + 0x408, 6);
        cpu.set_register(1, 7, 0xfffe_0002);
        cpu.set_register(1, 8, 3);
        run_local(&mut cpu, 40);
        assert_eq!(cpu.registers(1)[3], 0xffff_fffe);
        assert_eq!(cpu.registers(0)[4], 0xffff_fffe);
        assert_eq!(cpu.registers(0)[6], 0xffff_fff4);
        assert_eq!(cpu.registers(0)[8], 16);
        assert_eq!(cpu.registers(0)[9], base + 22);
        assert_eq!(cpu.read_local(ctrl + 8), Some(0x40c));
        assert_eq!(cpu.accumulator(), -12);
        if variant == Variant::Dsp {
            assert_eq!(cpu.read_local(ctrl + 32), Some(u32::MAX));
        }
    }
}

#[test]
fn local_access_widths_and_index_forms() {
    for variant in [Variant::Gpu, Variant::Dsp] {
        let mut cpu = program(
            variant,
            &[
                ins(39, 1, 3),
                ins(40, 1, 4),
                ins(41, 1, 5),
                ins(43, 1, 6),
                ins(44, 1, 7),
                ins(58, 2, 8),
                ins(59, 2, 9),
                ins(45, 1, 10),
                ins(46, 1, 11),
                ins(47, 1, 12),
                ins(49, 1, 13),
                ins(50, 1, 13),
                ins(60, 2, 13),
                ins(61, 2, 13),
            ],
        );
        let row = variant.sram_base() + 0x100;
        cpu.write_local(row, 0x89ab_cdef);
        cpu.write_local(row + 4, 0xab);
        cpu.write_local(row + 8, 0xcd);
        for (reg, value) in [
            (1, row),
            (2, 8),
            (10, 0x1234_5678),
            (11, 0x8765_4321),
            (12, 0xfeed_beef),
            (13, 0x0bad_cafe),
            (14, row),
            (15, row + 4),
        ] {
            cpu.set_register(0, reg, value);
        }
        let trace = run_local(&mut cpu, 54);
        assert_eq!(
            &cpu.registers(0)[3..10],
            &[0x89ab_cdef, 0x89ab_cdef, 0x89ab_cdef, 0xab, 0xcd, 0xcd, 0]
        );
        let writes: Vec<_> = trace
            .iter()
            .filter_map(|t| t.transfer)
            .filter(|m| m.kind == Kind::Write)
            .collect();
        assert_eq!(
            writes.iter().map(|w| w.data).collect::<Vec<_>>(),
            [
                0x78,
                0x4321,
                0xfeed_beef,
                0x0bad_cafe,
                0x0bad_cafe,
                0x0bad_cafe,
                0x0bad_cafe
            ]
        );
    }
}

#[test]
fn branch_slots_taken_untaken_literal_and_nested() {
    let variant = Variant::Gpu;
    let base = variant.sram_base();
    for (branch, target, executed_target) in [
        (ins(52, 1, 0), base + 8, true),
        (ins(53, 3, 0), base + 8, true),
        (ins(52, 1, 2), base + 8, false),
        (ins(53, 3, 3), base + 8, false),
    ] {
        let mut cpu = program(variant, &[branch, ins(35, 7, 2), NOP, NOP, ins(35, 11, 3)]);
        cpu.set_register(0, 1, target);
        let trace = run_local(&mut cpu, 12);
        let pcs: Vec<_> = trace.iter().filter_map(|t| t.issue.map(|i| i.pc)).collect();
        assert_eq!(
            &pcs[..3],
            &[
                base,
                base + 2,
                if executed_target { target } else { base + 4 }
            ]
        );
        assert_eq!(cpu.registers(0)[2], 7);
    }

    let mut cpu = program(
        variant,
        &[ins(52, 1, 0), ins(38, 0, 2), 0x1234, 0xabcd, ins(51, 0, 3)],
    );
    cpu.set_register(0, 1, base + 8);
    run_local(&mut cpu, 16);
    assert_eq!(cpu.registers(0)[2], 0xabcd_1234);
    assert_eq!(cpu.registers(0)[3], base + 8);
    let mut cpu = program(
        variant,
        &[ins(52, 1, 0), ins(52, 2, 0), NOP, NOP, ins(35, 13, 3)],
    );
    cpu.set_register(0, 1, base + 8);
    cpu.set_register(0, 2, base + 0x80);
    run_local(&mut cpu, 12);
    assert_eq!(cpu.registers(0)[3], 13);
}

#[test]
fn scoreboard_alu_ports_banks_and_flag_stalls() {
    let variant = Variant::Gpu;
    let mut cpu = program(variant, &[ins(0, 1, 2), ins(0, 2, 3), ins(1, 4, 5), NOP]);
    cpu.set_register(0, 1, 1);
    cpu.set_register(0, 2, 2);
    let trace = run_local(&mut cpu, 10);
    let issue: Vec<_> = trace
        .iter()
        .filter(|t| t.issue.is_some())
        .map(|t| t.now)
        .collect();
    assert_eq!(&issue[..3], &[1, 3, 6]);
    assert_eq!(cpu.registers(0)[3], 3);

    let mut cpu = program(variant, &[ins(36, 1, 3), ins(35, 8, 3), ins(37, 3, 4)]);
    cpu.set_register(0, 1, 11);
    run_local(&mut cpu, 10);
    assert_eq!(cpu.registers(0)[3], 8);
    assert_eq!(cpu.registers(0)[4], 11);
}

#[test]
fn errata_indexed_store_stale_data_alias_and_external_load_waw() {
    let variant = Variant::Dsp;
    let base = variant.sram_base();
    for alias in [false, true] {
        let a = if alias { 2 } else { 1 };
        let row = base + 0x100 + 4 * u32::from(a);
        let mut cpu = program(variant, &[ins(21, 1, 2), ins(49, a, 2), NOP]);
        cpu.set_register(0, 1, 2);
        cpu.set_register(0, 2, 10);
        cpu.set_register(0, 14, base + 0x100);
        run_local(&mut cpu, 30);
        assert_eq!(cpu.read_local(row), Some(if alias { 5 } else { 10 }));
    }
    let mut cpu = program(variant, &[ins(41, 1, 2), ins(35, 7, 2), NOP]);
    cpu.set_register(0, 1, EXTERNAL);
    let mut bus = FixtureBus {
        ready: 12,
        ..FixtureBus::default()
    };
    run(&mut cpu, &mut bus, 10);
    assert_eq!(cpu.registers(0)[2], 7);
    run(&mut cpu, &mut bus, 8);
    assert_eq!(cpu.registers(0)[2], 0x1234_5678);
    assert_eq!(bus.posted.len(), 1);
    assert_eq!(bus.completed.len(), 1);
}

#[test]
fn a_local_load_waits_for_an_older_external_load_into_its_register() {
    for variant in [Variant::Gpu, Variant::Dsp] {
        let row = variant.sram_base() + 0x100;
        let mut cpu = program(variant, &[ins(41, 1, 2), ins(41, 3, 2), ins(35, 5, 4), NOP]);
        assert!(cpu.write_local(row, 0xcafe));
        cpu.set_register(0, 1, EXTERNAL);
        cpu.set_register(0, 3, row);
        let mut bus = FixtureBus {
            ready: 12,
            ..FixtureBus::default()
        };
        run(&mut cpu, &mut bus, 11);
        assert_eq!(cpu.registers(0)[4], 0, "the local load overtook");
        run(&mut cpu, &mut bus, 20);
        assert_eq!(cpu.registers(0)[2], 0xcafe);
        assert_eq!(cpu.registers(0)[4], 5);
    }
}

#[test]
fn every_store_drains_older_external_loads() {
    // LOAD (R1),R0, STORE R0,(R14+4), MOVEI #$F031C6,R0
    for store in [ins(49, 1, 0), ins(47, 3, 0), ins(60, 4, 0)] {
        let variant = Variant::Gpu;
        let words = [
            ins(41, 1, 0),
            store,
            ins(38, 0, 0),
            0x31c6,
            0x00f0,
            HALT,
            NOP,
        ];
        let row = variant.sram_base() + 0x104;
        let mut cpu = program(variant, &words);
        cpu.set_register(0, 0, 0xdead);
        cpu.set_register(0, 1, EXTERNAL);
        cpu.set_register(0, 3, row);
        cpu.set_register(0, 4, 4);
        cpu.set_register(0, 14, row - 4);
        let mut bus = FixtureBus {
            ready: 12,
            ..FixtureBus::default()
        };
        run(&mut cpu, &mut bus, 40);
        assert_eq!(cpu.read_local(row), Some(0x1234_5678));
        assert_eq!(cpu.registers(0)[0], 0x00f0_31c6);
    }
}

#[test]
fn flags_transfers_follow_the_preceding_alu_result() {
    for variant in [Variant::Gpu, Variant::Dsp] {
        // ADD R2,R2 sets the carry, LOAD (R7),R6 reads it back.
        let mut cpu = program(variant, &[ins(0, 2, 2), ins(41, 7, 6), HALT, NOP]);
        cpu.set_register(0, 2, 0x8000_0001);
        cpu.set_register(0, 7, variant.control_base());
        run_local(&mut cpu, 20);
        assert_eq!(cpu.registers(0)[6] & 7, 2);
        assert_eq!(cpu.registers(0)[2], 2);

        // STORE R6,(R7) directly after the ADD is the newer write.
        let mut cpu = program(variant, &[ins(0, 2, 2), ins(47, 7, 6), HALT, NOP]);
        cpu.set_register(0, 2, 0x8000_0001);
        cpu.set_register(0, 6, 5);
        cpu.set_register(0, 7, variant.control_base());
        run_local(&mut cpu, 20);
        assert_eq!(cpu.flags() & 7, 5);
    }
}

#[test]
fn own_device_registers_use_the_local_bus_and_keep_program_order() {
    for (variant, address) in [(Variant::Gpu, 0xf0_2238), (Variant::Dsp, 0xf1_a14c)] {
        // LOAD (R1),R2, MOVEI #$4018,R2, STORE R2,(R1), LOAD (R1),R5
        let words = [
            ins(41, 1, 2),
            ins(38, 0, 2),
            0x4018,
            0,
            ins(47, 1, 2),
            ins(41, 1, 5),
            NOP,
        ];
        let mut cpu = program(variant, &words);
        cpu.set_register(0, 1, address);
        let mut bus = FixtureBus {
            ready: u64::MAX,
            ..FixtureBus::default()
        };
        run(&mut cpu, &mut bus, 20);
        assert!(bus.posted.is_empty(), "the gateway stayed idle");
        let seen: Vec<_> = bus
            .device
            .iter()
            .map(|(_, r)| (r.kind, r.address, r.data))
            .collect();
        assert_eq!(
            seen,
            [
                (Kind::Read, address, 0),
                (Kind::Write, address, 0x4018),
                (Kind::Read, address, 0),
            ]
        );
        assert_eq!(cpu.registers(0)[2], 0x4018);
        assert_eq!(cpu.registers(0)[5], 0x805);
    }
}

#[test]
fn divider_raw_remainder_fixed_zero_and_dependent_divides() {
    for (d, divisor, mode, quotient, remain) in [
        (10, 3, 0, 3, 1),
        (5, 3, 0, 1, 2),
        (8, 3, 0, 2, u32::MAX),
        (10, 0, 0, u32::MAX, 10),
        (3, 2, 1, 0x18000, 0xffff_fffe),
        (3, 0, 1, u32::MAX, 0x30000),
    ] {
        let variant = Variant::Gpu;
        let mut cpu = program(variant, &[ins(21, 1, 2), ins(21, 3, 2), NOP]);
        cpu.set_register(0, 1, divisor);
        cpu.set_register(0, 2, d);
        cpu.set_register(0, 3, 1);
        cpu.write_local(variant.control_base() + 28, mode);
        run_local(&mut cpu, 19);
        assert_eq!((cpu.registers(0)[2], cpu.remainder()), (quotient, remain));
    }
    let mut cpu = program(Variant::Dsp, &[ins(21, 1, 2), ins(21, 1, 2), NOP]);
    cpu.set_register(0, 1, 2);
    cpu.set_register(0, 2, 20);
    run_local(&mut cpu, 40);
    assert_eq!(cpu.registers(0)[2], 5);
}

#[test]
fn gpu_phrase_hidata_and_dsp_gateway_fallback() {
    let mut gpu = program(Variant::Gpu, &[ins(42, 1, 2), ins(41, 1, 3), ins(48, 1, 2)]);
    gpu.set_register(0, 1, EXTERNAL + 4);
    let mut bus = FixtureBus::default();
    run(&mut gpu, &mut bus, 16);
    let requests: Vec<_> = bus
        .completed
        .iter()
        .map(|(_, r)| (r.kind, r.width, r.address, r.data))
        .collect();
    assert_eq!(
        requests,
        [
            (Kind::Read, Width::Phrase, EXTERNAL + 4, 0),
            (Kind::Read, Width::Long, EXTERNAL + 4, 0),
            (Kind::Write, Width::Phrase, EXTERNAL, 0x89ab_cdef_1234_5678),
        ]
    );
    assert_eq!(
        gpu.read_local(Variant::Gpu.control_base() + 24),
        Some(0x89ab_cdef)
    );

    let row = Variant::Gpu.sram_base() + 0x200;
    let mut gpu = program(Variant::Gpu, &[ins(42, 1, 2), ins(48, 3, 2)]);
    gpu.set_register(0, 1, row + 4);
    gpu.set_register(0, 3, row + 12);
    gpu.write_local(row, 0x1122_3344);
    gpu.write_local(row + 4, 0x5566_7788);
    run_local(&mut gpu, 12);
    assert_eq!(gpu.read_local(row + 8), Some(0x1122_3344));
    assert_eq!(gpu.read_local(row + 12), Some(0x5566_7788));

    let mut dsp = program(Variant::Dsp, &[ins(40, 1, 2), ins(46, 1, 2)]);
    dsp.write_local(Variant::Dsp.control_base(), 0x8000);
    dsp.set_register(0, 1, EXTERNAL + 1);
    let mut bus = FixtureBus::default();
    run(&mut dsp, &mut bus, 12);
    assert_eq!(bus.completed.len(), 2);
    for (_, request) in &bus.completed {
        assert_eq!(request.address, EXTERNAL);
        assert!(request.dma);
    }
    assert_eq!(bus.completed[1].1.data, 0x5678);
}

#[test]
fn irq_priority_bank_stack_control_and_host_latches() {
    let variant = Variant::Dsp;
    let mut cpu = Cpu::new(variant);
    let ctrl = variant.control_base();
    let base = variant.sram_base();
    cpu.set_register(0, 31, base + 0x104);
    cpu.assert_irq(2);
    cpu.assert_irq(5);
    cpu.write_local(ctrl, 0x1_4040);
    cpu.write_local(base + 0x50, u32::from(NOP) << 16);
    cpu.write_local(ctrl + 20, 3);
    assert!(cpu.take_cpu_irq());
    let trace = run_local(&mut cpu, 7);
    assert_eq!(trace[0].interrupt, Some(5));
    assert_eq!(cpu.active_bank(), 0);
    assert_eq!(cpu.registers(0)[30], base + 0x50);
    assert_eq!(cpu.registers(0)[31], base + 0x100);
    assert_eq!(cpu.read_local(base + 0x100), Some(base - 2));
    assert_eq!(cpu.read_local(ctrl + 20).unwrap() & 0x1_0100, 0x1_0100);
    cpu.write_local(ctrl, 0x2_0800);
    assert_eq!(cpu.read_local(ctrl + 20).unwrap() & 0x1_0100, 0);

    let row = base + 0x100;
    cpu.host_write_word(row, 0x1234);
    cpu.host_write_word(row + 2, 0x5678);
    assert_eq!(cpu.host_read_word(row), Some(0x1234));
    cpu.write_local(row, 0xabcd_0000);
    assert_eq!(cpu.host_read_word(row + 2), Some(0x5678));
    cpu.host_write_word(row + 2, 0xef01);
    cpu.host_write_word(row, 0x4321);
    assert_eq!(cpu.read_local(row), Some(0x1234_ef01));
    assert!(cpu.write_local(ctrl + 20, 0));
    assert!(!cpu.running());
}

#[test]
fn flags_return_slot_and_external_single_step_fallbacks() {
    let variant = Variant::Gpu;
    let base = variant.sram_base();
    let ctrl = variant.control_base();
    let mut cpu = program(
        variant,
        &[
            ins(47, 1, 2),
            ins(52, 3, 0),
            ins(34, 4, 5),
            NOP,
            ins(34, 4, 6),
        ],
    );
    cpu.set_register(0, 1, ctrl);
    cpu.set_register(0, 2, 0x4000);
    cpu.set_register(0, 3, base + 8);
    cpu.set_register(1, 3, base + 0x40);
    cpu.set_register(1, 4, 33);
    run_local(&mut cpu, 13);
    assert_eq!(&cpu.registers(1)[5..7], &[33, 33]);

    let mut cpu = program(
        variant,
        &[ins(52, 3, 0), ins(47, 1, 2), NOP, NOP, ins(34, 4, 5)],
    );
    cpu.set_register(0, 1, ctrl);
    cpu.set_register(0, 2, 0x4000);
    cpu.set_register(0, 3, base + 8);
    cpu.set_register(1, 4, 42);
    run_local(&mut cpu, 14);
    assert_eq!(cpu.registers(1)[5], 42);

    let mut cpu = Cpu::new(variant);
    cpu.write_local(ctrl + 16, EXTERNAL);
    cpu.write_local(ctrl + 20, 25);
    let mut bus = FixtureBus {
        program: Some((u32::from(ins(38, 0, 4)) << 16) | 0x1234),
        ..FixtureBus::default()
    };
    run(&mut cpu, &mut bus, 12);
    assert_eq!(cpu.registers(0)[4], 0x9804_1234);
    assert_eq!(cpu.pc(), EXTERNAL + 6);
    assert!(!cpu.running());

    let mut cpu = Cpu::new(variant);
    cpu.set_register(0, 1, base);
    cpu.write_local(base, (u32::from(ins(35, 9, 2)) << 16) | u32::from(NOP));
    cpu.write_local(ctrl + 16, EXTERNAL);
    cpu.write_local(ctrl + 20, 1);
    let mut bus = FixtureBus {
        program: Some((u32::from(ins(52, 1, 0)) << 16) | u32::from(NOP)),
        ..FixtureBus::default()
    };
    run(&mut cpu, &mut bus, 12);
    assert_eq!(cpu.registers(0)[2], 9);
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn continuation_lockstep_at_every_cut() {
    let mut dense = program(
        Variant::Gpu,
        &[
            ins(41, 1, 4),
            ins(21, 2, 3),
            ins(38, 0, 5),
            0x5678,
            0x1234,
            ins(0, 4, 3),
            ins(53, 2, 0),
            ins(35, 3, 6),
            NOP,
            ins(51, 0, 7),
        ],
    );
    dense.set_register(0, 1, EXTERNAL);
    dense.set_register(0, 2, 3);
    dense.set_register(0, 3, 47);
    let mut dense_bus = FixtureBus {
        ready: 14,
        ..FixtureBus::default()
    };
    let mut sliced_bus = dense_bus.clone();
    let mut sliced = Cpu::from_state(dense.state()).unwrap();
    for now in 0..45 {
        let mut bytes = Bytes::default();
        sliced.state().put(&mut bytes);
        let mut input = bytes.0.as_slice();
        let mut restored = *Cpu::new(Variant::Gpu).state();
        restored.get(&mut input).unwrap();
        assert!(input.is_empty());
        sliced = Cpu::from_state(&restored).unwrap();
        let host_busy = now % 5 == 3;
        assert_eq!(
            dense.tick(&mut dense_bus, host_busy),
            sliced.tick(&mut sliced_bus, host_busy)
        );
        assert_eq!(dense.state(), sliced.state());
        assert_eq!(dense_bus.completed, sliced_bus.completed);
    }
    assert_eq!(dense.registers(0)[3], 0x1234_5687);
}

#[test]
fn gpu_dma_request_and_jerry_host_contention_at_effect_edge() {
    // Tom #24 request priority is visible on the bus token. The OP owns
    // the header fetch and line-buffer corruption itself.
    let mut gpu = program(Variant::Gpu, &[ins(41, 1, 2), NOP]);
    gpu.write_local(Variant::Gpu.control_base(), 0x8000);
    gpu.set_register(0, 1, EXTERNAL);
    let mut bus = FixtureBus {
        ready: 8,
        ..FixtureBus::default()
    };
    run(&mut gpu, &mut bus, 7);
    assert_eq!(bus.posted.len(), 1);
    assert!(bus.posted[0].1.dma);
    assert!(bus.completed.is_empty());
    assert_eq!(gpu.registers(0)[2], 0);
    run(&mut gpu, &mut bus, 5);
    assert_eq!(gpu.registers(0)[2], 0x1234_5678);

    // Jerry #2: the board supplies its host MMIO effect edge. The core
    // reserves that tick for the host and delays local operand service.
    // Zeroed SRAM decodes as ADD R0,R0, whose writebacks would take the
    // register port ahead of the delayed load, so pad with NOPs.
    let mut dsp = program(
        Variant::Dsp,
        &[ins(41, 1, 2), NOP, NOP, NOP, NOP, NOP, NOP, NOP],
    );
    let row = Variant::Dsp.sram_base() + 0x100;
    dsp.set_register(0, 1, row);
    dsp.write_local(row, 42);
    let mut bus = FixtureBus::default();
    run(&mut dsp, &mut bus, 2);
    assert_eq!(dsp.host_read_word(row), Some(0));
    assert!(dsp.tick(&mut bus, true).transfer.is_none());
    assert_eq!(dsp.host_read_word(row + 2), Some(42));
    assert_eq!(dsp.tick(&mut bus, true).transfer, None);
    assert_eq!(dsp.tick(&mut bus, false).transfer.unwrap().data, 42);
    assert_eq!(
        dsp.tick(&mut bus, false).commit.unwrap().register,
        Some((0, 2, 42))
    );
}
