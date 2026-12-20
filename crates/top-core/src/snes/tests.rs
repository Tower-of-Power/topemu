// SPDX-License-Identifier: MPL-2.0

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_state::file::Directory;
use top_time::{DomainId, SnesTimebase, Time};
use top_w65c816::CycleProposal;

use super::{
    Board, BusBeat, DebugObserver, DebugRequest, Snes, StopOutcome,
    board::{BusSpeed, PowerOnPolicy},
    cart::Mapper,
    dma::Phase,
    machine::speed,
};
use crate::{Play, RunOutcome, System};

pub(super) const LOROM: Mapper = Mapper::LoRom {
    lower_rom: false,
    full_sram: false,
};
pub(super) const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

pub(super) fn fixture(map: Mapper) -> System<Snes> {
    let (len, base, mode): (_, _, u8) = match map {
        Mapper::LoRom { .. } => (0x8000, 0, 0x20),
        Mapper::HiRom => (0x10000, 0x8000, 0x21),
        Mapper::ExHiRom => (0x410000, 0x408000, 0x25),
    };
    let mut rom = vec![0; len];
    let mut program = Vec::new();
    // LDA #imm / STA absolute. Match the P0-TOOLS mailbox's layout and
    // publication order. The APU fields are reserved in this CPU-only fixture.
    for (offset, value) in [
        (4, 1),
        (5, mode),
        (6, 0),
        (8, 0x42),
        (1, b'O'),
        (2, b'P'),
        (3, b'S'),
        (0, b'T'),
    ] {
        program.extend_from_slice(&[0xa9, value, 0x8d, offset, 1]);
    }
    program.push(0xdb); // STP.
    rom[base..base + program.len()].copy_from_slice(&program);
    rom[base + 0x7ffc..base + 0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    System::snes_boot(
        Board::default(),
        map,
        rom.into_boxed_slice(),
        0x2000,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .unwrap()
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Trace {
    edges: Vec<Time>,
    bus: Vec<BusBeat>,
    logical: Vec<BusBeat>,
}

impl DebugObserver for Trace {
    fn edge(&mut self, edge: Time) {
        self.edges.push(edge);
    }
    fn bus(&mut self, beat: BusBeat) {
        self.bus.push(beat);
    }
    fn cpu_access(&mut self, beat: BusBeat) -> bool {
        self.logical.push(beat);
        false
    }
}

#[test]
fn plain_maps_boot_to_the_synthetic_mailbox() {
    for map in [LOROM, Mapper::HiRom, Mapper::ExHiRom] {
        let mut sys = fixture(map);
        let mut trace = Trace::default();
        let target = Time::snes_master(2000);
        assert_eq!(
            sys.run_snes(target, DebugRequest::default(), &mut trace),
            StopOutcome::Reached(target)
        );
        assert_eq!(&sys.snes_memory(super::Memory::Wram)[0x100..0x104], b"TOPS");
        assert_eq!(sys.snes_peek(0x7e_0108), Some(0x42));
        let terminal = trace.bus.iter().rfind(|beat| beat.write).unwrap();
        assert_eq!((terminal.address, terminal.data), (0x100, b'T'));
        assert!(trace.logical.iter().all(|beat| !beat.dma));
    }
}

#[test]
fn plain_cart_sram_aliases_and_exhirom_halves() {
    for (map, address, mirror) in [
        (LOROM, 0x70_0123, 0xf0_2123),
        (Mapper::HiRom, 0x20_6123, 0xa1_6123),
        (Mapper::ExHiRom, 0x80_6123, 0x81_6123),
    ] {
        let mut sys = fixture(map);
        sys.machine.sys.write(address, 0x71, 0, false);
        assert_eq!(sys.snes_peek(mirror), Some(0x71));
        assert_ne!(sys.snes_peek(0x7e_0123), Some(0x71));
    }
    let sys = fixture(Mapper::ExHiRom);
    assert_eq!(sys.snes_peek(0x00_8000), Some(0xa9));
    assert_eq!(sys.snes_peek(0x40_8000), Some(0xa9));
    assert_eq!(sys.snes_peek(0x80_8000), Some(0));
    assert_eq!(sys.snes_peek(0xc0_8000), Some(0));
}

#[test]
fn clock_rows_compare_both_directions_and_reject_foreign_targets() {
    for (pal, warm, r, s) in [
        (false, false, 45_056, 39_375),
        (false, true, 125_312, 109_375),
        (true, false, 819_200, 709_379),
        (true, true, 820_224, 709_379),
    ] {
        let grid = SnesTimebase::new(pal, warm);
        let master = Time::snes_master(s);
        let apu = Time::snes_apu(r);
        assert_eq!(grid.compare(master, apu), Some(core::cmp::Ordering::Equal));
        assert_eq!(grid.compare(apu, master), Some(core::cmp::Ordering::Equal));
        assert_eq!(grid.normalize(apu), Some(master));
        assert_eq!(grid.successor(master), Some(Time::snes_apu(r + 1)));
        assert_eq!(grid.compare(master, Time::md(s)), None);
        assert_eq!(grid.successor(SnesTimebase::TERMINAL), None);
    }
    let mut sys = fixture(LOROM);
    assert_eq!(
        sys.run_snes(Time::md(2), DebugRequest::default(), &mut ()),
        StopOutcome::InvalidTarget
    );
    assert_eq!(sys.cut(), Time::snes_master(0));
    let mut slot = sys.slot();
    assert!(
        matches!(sys.run_until(&mut Play, Time::snes_apu(2), &mut slot), RunOutcome::Reached(t) if t == Time::snes_apu(2))
    );
}

#[test]
fn apu_only_and_shared_stops_restore_exact_suffix() {
    for edge in [Time::snes_apu(2), Time::snes_apu(45_056)] {
        let mut sys = fixture(LOROM);
        let grid = Board::default().clocks();
        let cut = grid.normalize(edge).unwrap();
        let mut prefix = Trace::default();
        let req_edges = [edge, Time::snes_master(39_375)];
        let request = DebugRequest {
            edges: &req_edges,
            ..DebugRequest::default()
        };
        let StopOutcome::Stopped(stop) = sys.run_snes(cut, request, &mut prefix) else {
            panic!("expected a pending stop");
        };
        assert_eq!(stop.cut, cut);
        assert!(stop.pending);
        assert_eq!(stop.reasons.apu, Some(edge));
        assert_eq!(
            stop.reasons.master,
            (cut.domain == DomainId::SnesMaster).then_some(cut)
        );
        assert!(
            prefix
                .edges
                .iter()
                .all(|&at| grid.compare(at, cut).unwrap().is_lt())
        );

        let mut slot = sys.slot();
        sys.save(&mut slot).unwrap();
        let mut scratch = sys.state_scratch();
        let (size, entries) = sys.snes_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; size];
        let len = sys.save_snes_file(&mut file, &mut scratch).unwrap();
        let end = grid
            .successor(cut)
            .and_then(|next| grid.successor(next))
            .unwrap();
        let mut direct = Trace::default();
        assert_eq!(
            sys.run_snes(
                end,
                DebugRequest {
                    resume: stop.resume,
                    ..request
                },
                &mut direct
            ),
            StopOutcome::Reached(end)
        );
        assert_eq!(
            sys.run_snes(
                end,
                DebugRequest {
                    resume: stop.resume,
                    ..request
                },
                &mut ()
            ),
            StopOutcome::InvalidResume
        );

        sys.load(&mut slot).unwrap();
        assert_eq!(sys.cut(), cut);
        let mut slot_restored = Trace::default();
        assert_eq!(
            sys.run_snes(end, DebugRequest::default(), &mut slot_restored),
            StopOutcome::Reached(end)
        );
        assert_eq!(slot_restored, direct);

        let mut restored = fixture(LOROM);
        restored
            .load_snes_file(&file[..len], &mut scratch, &mut Directory::new(entries))
            .unwrap();
        assert_eq!(restored.cut(), cut);
        let mut after = Trace::default();
        assert_eq!(
            restored.run_snes(end, DebugRequest::default(), &mut after),
            StopOutcome::Reached(end)
        );
        assert_eq!(direct, after);

        let mut positional = vec![0; sys.snes_positional_len()];
        sys.load(&mut slot).unwrap();
        sys.save_snes_positional(&mut positional, &mut scratch)
            .unwrap();
        restored
            .load_snes_positional(&positional, &mut scratch)
            .unwrap();
        assert_eq!(restored.cut(), cut);
        let mut positional_trace = Trace::default();
        assert_eq!(
            restored.run_snes(end, DebugRequest::default(), &mut positional_trace),
            StopOutcome::Reached(end)
        );
        assert_eq!(direct, positional_trace);

        let mut other = fixture(Mapper::HiRom);
        let initial = other.cut();
        assert!(
            other
                .load_snes_file(
                    &file[..len],
                    &mut other.state_scratch(),
                    &mut Directory::new(entries)
                )
                .is_err()
        );
        assert_eq!(other.cut(), initial);

        let mut straight = fixture(LOROM);
        let mut all = Trace::default();
        let _ = straight.run_snes(end, DebugRequest::default(), &mut all);
        prefix.edges.extend(direct.edges);
        prefix.bus.extend(direct.bus);
        prefix.logical.extend(direct.logical);
        assert_eq!(prefix, all);
    }
}

#[test]
fn master_apu_tie_retains_t_minus_one_t_and_t_plus_one() {
    let mut sys = fixture(LOROM);
    let mut trace = Trace::default();
    let before = Time::snes_master(39_374);
    let tie = Time::snes_master(39_375);
    let after = Time::snes_master(39_376);
    let _ = sys.run_snes(before, DebugRequest::default(), &mut ());
    let _ = sys.run_snes(tie, DebugRequest::default(), &mut trace);
    assert_eq!(trace.edges, [before, Time::snes_apu(45_055)]);
    trace.edges.clear();
    let _ = sys.run_snes(after, DebugRequest::default(), &mut trace);
    assert_eq!(
        trace.edges,
        [Time::snes_apu(45_056), tie, Time::snes_apu(45_057)]
    );
}

#[test]
fn math_advances_one_bit_per_completed_cpu_cycle() {
    let mut sys = fixture(LOROM);
    let m = &mut sys.machine.sys;
    m.write(0x4202, 0x17, 0, false);
    m.write(0x4203, 3, 0, false);
    assert_eq!(m.peek(0x4216), 0);
    assert!(!m.state.math.tick());
    assert_eq!(m.peek(0x4216), 3);
    for _ in 1..7 {
        assert!(!m.state.math.tick());
    }
    assert!(m.state.math.tick());
    assert_eq!(m.peek(0x4216), 0x45);
    assert_eq!(m.peek(0x4214), 3);

    m.write(0x4204, 0x34, 0, false);
    m.write(0x4205, 0x12, 0, false);
    m.write(0x4206, 0, 0, false);
    for _ in 0..15 {
        assert!(!m.state.math.tick());
    }
    assert!(m.state.math.tick());
    assert_eq!(
        [
            m.peek(0x4214),
            m.peek(0x4215),
            m.peek(0x4216),
            m.peek(0x4217)
        ],
        [0xff, 0xff, 0x34, 0x12]
    );
}

#[test]
fn wram_port_wrap_open_bus_and_peeks() {
    let mut sys = fixture(LOROM);
    let m = &mut sys.machine.sys;
    for (address, value) in [
        (0x2181, 0xff),
        (0x2182, 0xff),
        (0x2183, 0xff),
        (0x2180, 0xa5),
        (0x2180, 0x5a),
    ] {
        m.write(address, value, 0, false);
    }
    assert_eq!(m.peek(0x7f_ffff), 0xa5);
    assert_eq!(m.peek(0x80_0000), 0x5a);
    m.write(0x2181, 0, 0, false);
    assert_eq!(m.peek(0x2180), 0x5a);
    assert_eq!(m.peek(0x2180), 0x5a);
    assert_eq!(m.read(0x2180), 0x5a);
    assert_eq!(m.peek(0x2180), 0);
    m.write(0x5000, 0x70, 0, false);
    assert_eq!(m.read(0x4210), 0x72);
    assert_eq!(m.read(0x4017), 0x7c);
    assert_eq!(m.read(0x5000), 0x70);
}

#[test]
fn dma_byte_strobes_and_wram_conflict() {
    let mut sys = fixture(LOROM);
    let _ = sys.run_snes(Time::snes_master(1), DebugRequest::default(), &mut ());
    let m = &mut sys.machine.sys;
    for (address, value) in [
        (0x4300, 0),
        (0x4301, 0x80),
        (0x4302, 0),
        (0x4303, 0x80),
        (0x4304, 0),
        (0x4305, 2),
        (0x4306, 0),
        (0x420b, 1),
    ] {
        m.write(address, value, 0, false);
    }
    m.state.dma.start(0, 8);
    let mut trace = Trace::default();
    let end = Time::snes_master(50);
    assert_eq!(
        sys.run_snes(end, DebugRequest::default(), &mut trace),
        StopOutcome::Reached(end)
    );
    assert_eq!(&sys.snes_memory(super::Memory::Wram)[..2], &[0xa9, 1]);
    assert!(trace.logical.is_empty());
    assert_eq!(
        trace
            .bus
            .iter()
            .map(|beat| beat.at.edge)
            .collect::<Vec<_>>(),
        [28, 32, 36, 40]
    );
    assert_eq!(sys.machine.sys.state.dma.mask, 0);

    let m = &mut sys.machine.sys;
    m.write(0x4300, 0x80, 50, false);
    m.write(0x4304, 0x7e, 50, false);
    m.write(0x4303, 0, 50, false);
    m.write(0x4305, 1, 50, false);
    m.write(0x420b, 1, 50, false);
    m.state.dma.start(49, 8);
    let _ = sys.run_snes(Time::snes_master(100), DebugRequest::default(), &mut ());
    assert_eq!(sys.snes_peek(0x7e_0002), Some(0xff));
    assert_eq!(sys.machine.sys.state.wram_addr, 2);
}

#[test]
fn nmi_irq_and_counter_latch_phase() {
    let mut sys = fixture(LOROM);
    let m = &mut sys.machine.sys;
    m.state.raster.v = 225;
    m.state.raster.h = 1;
    m.write(0x4200, 0x80, 1, false);
    m.state.io.tick(m.state.raster, 1);
    assert_eq!(m.peek(0x4210) & 0x80, 0);
    for edge in 2..=6 {
        m.state.raster.h = u16::try_from(edge).unwrap();
        m.state.io.tick(m.state.raster, edge);
        assert_ne!(m.read(0x4210) & 0x80, 0);
    }
    assert!(m.state.io.nmi_pending);
    assert_eq!(m.peek(0x4210) & 0x80, 0);

    m.state.raster.h = 18;
    m.state.raster.v = 225;
    m.state.io.tick(m.state.raster, 18);
    m.write(0x4207, 1, 18, false);
    m.write(0x4208, 0, 18, false);
    m.write(0x4209, 225, 18, false);
    m.write(0x420a, 0, 18, false);
    m.write(0x4200, 0x30, 18, false);
    m.state.io.tick(m.state.raster, 21);
    assert_eq!(m.peek(0x4211) & 0x80, 0);
    m.state.io.tick(m.state.raster, 22);
    assert_ne!(m.read(0x4211) & 0x80, 0);
    assert!(!m.state.io.irq_pin);
    m.state.io.tick(m.state.raster, 26);
    assert!(m.state.io.irq_pin);
    assert_ne!(m.read(0x4211) & 0x80, 0);
    assert!(!m.state.io.irq_pin);

    m.state.raster.h = 1292;
    m.state.raster.v = 259;
    assert_eq!(m.read(0x2137), m.state.mdr);
    assert_eq!(m.peek(0x213c), 67);
    assert_eq!(m.peek(0x213c), 67);
    assert_eq!(m.read(0x213c), 67);
    assert_eq!(m.read(0x213c) & 1, 1);
    assert_eq!(m.read(0x213d), 3);
    assert_ne!(m.read(0x213f) & 0x40, 0);
    assert_eq!(m.read(0x213f) & 0x40, 0);
    assert_eq!(m.read(0x213c), 67);
    assert_eq!(m.read(0x213d), 3);
}

#[test]
fn fastrom_and_refresh_timing() {
    for (addr, normal, fast) in [
        (0x00_8000, BusSpeed::Slow, BusSpeed::Slow),
        (0x80_8000, BusSpeed::Slow, BusSpeed::Fast),
        (0xc0_0000, BusSpeed::Slow, BusSpeed::Fast),
        (0x7e_0000, BusSpeed::Slow, BusSpeed::Slow),
        (0x00_213f, BusSpeed::Fast, BusSpeed::Fast),
        (0x00_4016, BusSpeed::ExtraSlow, BusSpeed::ExtraSlow),
    ] {
        let pins = CycleProposal {
            addr,
            vpa: true,
            ..CycleProposal::default()
        };
        assert_eq!(speed(pins, false), normal);
        assert_eq!(speed(pins, true), fast);
    }
    let mut sys = fixture(LOROM);
    let _ = sys.run_snes(Time::snes_master(539), DebugRequest::default(), &mut ());
    assert_eq!(sys.machine.sys.state.refresh_remaining, 39);
    let _ = sys.run_snes(Time::snes_master(578), DebugRequest::default(), &mut ());
    assert_eq!(sys.machine.sys.state.refresh_remaining, 0);
    assert_eq!(sys.machine.sys.state.dma.phase, Phase::Idle);
    sys.machine.sys.write(0x420d, 1, 578, false);
    assert!(sys.machine.sys.state.fastrom);
}

#[test]
fn pc_break_step_and_widths_use_the_pending_instruction() {
    let mut sys = fixture(LOROM);
    let req = DebugRequest {
        pcs: &[0x8000],
        ..DebugRequest::default()
    };
    let end = Time::snes_master(1000);
    let StopOutcome::Stopped(hit) = sys.run_snes(end, req, &mut ()) else {
        panic!("opcode fetch must stop");
    };
    assert_eq!(hit.reasons.pc, Some(0x8000));
    let (line, _) = sys.snes_disassemble(0x8000).unwrap();
    assert_eq!(line.byte_len(), 2);
    let StopOutcome::Stopped(step) = sys.run_snes(
        end,
        DebugRequest {
            resume: hit.resume,
            step: true,
            ..req
        },
        &mut (),
    ) else {
        panic!("instruction must retire");
    };
    assert!(!step.pending);
    assert_eq!(sys.snes_registers().a, 1);
    let regs = sys.snes_registers();
    let native = top_w65c816::Registers {
        e: false,
        p: 0x10,
        ..regs
    };
    assert_eq!(
        top_w65c816::disassemble::decode([0xa9, 1, 2, 0], 0, native).byte_len(),
        3
    );
    assert_eq!(
        top_w65c816::disassemble::decode([0xa2, 1, 2, 0], 0, native).byte_len(),
        2
    );
}

#[test]
fn auto_joypad_busy_duration_and_shift_order() {
    let mut sys = fixture(LOROM);
    assert!(sys.snes_pad(0, Some(0x9a50)));
    assert!(sys.snes_pad(1, Some(0x42c0)));
    sys.machine.sys.write(0x4200, 1, 0, false);
    let entry = 1364 * 225;
    let busy = (entry + 130u64).next_multiple_of(256);
    let mut run = |t| {
        let _ = sys.run_snes(Time::snes_master(t), DebugRequest::default(), &mut ());
        sys.snes_peek(0x4212).unwrap() & 1
    };
    assert_eq!(run(busy), 0);
    assert_eq!(run(busy + 1), 1);
    assert_eq!(run(busy + 4224), 1);
    assert_eq!(run(busy + 4225), 0);
    assert_eq!(sys.snes_peek(0x4218), Some(0x50));
    assert_eq!(sys.snes_peek(0x4219), Some(0x9a));
    assert_eq!(sys.snes_peek(0x421a), Some(0xc0));
    assert_eq!(sys.snes_peek(0x421b), Some(0x42));
}

#[test]
fn named_raster_profiles_have_the_expected_exceptional_lines() {
    use super::ppu::Raster;

    let field_len = |board, interlace| {
        let mut raster = Raster::cold();
        raster.write(0x2133, u8::from(interlace));
        let mut fields = [0; 2];
        for duration in &mut fields {
            let field = raster.field;
            while raster.field == field {
                raster.advance(board);
                *duration += 1;
            }
        }
        fields
    };
    assert_eq!(field_len(Board::Ntsc3Chip213, false), [357_368, 357_364]);
    assert_eq!(field_len(Board::Ntsc3Chip213, true), [358_732, 357_368]);
    assert_eq!(field_len(Board::Pal3Chip213, false), [425_568, 425_568]);
    assert_eq!(field_len(Board::Pal3Chip213, true), [426_932, 425_572]);
}

#[test]
fn dma_restore_keeps_the_read_until_the_pending_write() {
    let mut sys = fixture(LOROM);
    let _ = sys.run_snes(Time::snes_master(1), DebugRequest::default(), &mut ());
    let m = &mut sys.machine.sys;
    for (address, value) in [
        (0x4300, 0),
        (0x4301, 0x80),
        (0x4302, 0),
        (0x4303, 0x80),
        (0x4304, 0),
        (0x4305, 1),
        (0x4306, 0),
        (0x420b, 1),
    ] {
        m.write(address, value, 0, false);
    }
    m.state.dma.start(0, 8);
    let mut trace = Trace::default();
    let _ = sys.run_snes(Time::snes_master(32), DebugRequest::default(), &mut trace);
    assert_eq!(trace.bus.len(), 1);
    assert!(!trace.bus[0].write);
    assert_eq!(sys.snes_peek(0x7e_0000), Some(0));
    let mut slot = sys.slot();
    sys.save(&mut slot).unwrap();
    let mut applied = Trace::default();
    let end = Time::snes_master(49);
    let _ = sys.run_snes(end, DebugRequest::default(), &mut applied);
    assert_eq!(applied.bus.len(), 1);
    assert!(applied.bus[0].write);
    assert_eq!(applied.bus[0].data, 0xa9);
    sys.load(&mut slot).unwrap();
    let mut replayed = Trace::default();
    let _ = sys.run_snes(end, DebugRequest::default(), &mut replayed);
    assert_eq!(applied, replayed);
}

#[test]
fn warm_reset_preserves_ram_and_absolute_frontiers() {
    let mut sys = fixture(LOROM);
    let _ = sys.run_snes(Time::snes_master(2000), DebugRequest::default(), &mut ());
    assert_eq!(sys.snes_peek(0x7e_0100), Some(b'T'));
    let master = Time::snes_master(2000);
    let grid = Board::default().clocks();
    let end = grid.successor(master).unwrap();
    assert!(sys.snes_reset_at(master));
    let _ = sys.run_snes(end, DebugRequest::default(), &mut ());
    assert_eq!(sys.cut(), end);
    assert_eq!(sys.snes_beam().v, 0);
    assert_eq!(sys.snes_beam().h, 0);
    assert_eq!(sys.snes_peek(0x7e_0100), Some(b'T'));
    assert_eq!(
        (sys.machine.sys.state.master, sys.machine.sys.state.apu),
        grid.frontiers(end).unwrap()
    );
}
