// SPDX-License-Identifier: MPL-2.0

use crate::snes::WithMachine;
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_state::file::Directory;
use top_time::{DomainId, SnesTimebase, Time};
use top_w65c816::CycleProposal;

use super::{
    Board, BusBeat, DebugObserver, DebugRequest, Snes, SnesDebugExt, SnesExt, SnesInputExt,
    SnesRunExt, SnesStateExt, StopOutcome,
    board::{BusSpeed, PowerOnPolicy},
    cart::Mapper,
    dma::Phase,
    machine::{Machine, speed},
    witness::{BusSource, RasterWrite},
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
        Mapper::ExHiRom => (0x0041_0000, 0x0040_8000, 0x25),
        _ => unreachable!("plain mapper fixture"),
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
        sys.with_machine(|m| m.write(address, 0x71, 0, false));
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
    for foreign in [Time::md(2), Time::jag(2)] {
        assert_eq!(
            sys.run_snes(foreign, DebugRequest::default(), &mut ()),
            StopOutcome::InvalidTarget
        );
    }
    assert_eq!(sys.cut(), Time::snes_master(0));
    let mut slot = sys.slot();
    assert!(
        matches!(sys.run_until(&mut Play, Time::snes_apu(2), &mut slot), RunOutcome::Reached(t) if t == Time::snes_apu(2))
    );
}

#[allow(clippy::too_many_lines)]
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
    sys.with_machine(|m| {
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
    });
}

#[test]
fn wram_port_wrap_open_bus_and_peeks() {
    let mut sys = fixture(LOROM);
    sys.with_machine(|m| {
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
    });
}

#[test]
fn dma_byte_strobes_and_wram_conflict() {
    let mut sys = fixture(LOROM);
    let _ = sys.run_snes(Time::snes_master(1), DebugRequest::default(), &mut ());
    sys.with_machine(|m| {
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
    });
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
    assert_eq!(sys.machine().state.dma.mask, 0);

    sys.with_machine(|m| {
        m.write(0x4300, 0x80, 50, false);
        m.write(0x4304, 0x7e, 50, false);
        m.write(0x4303, 0, 50, false);
        m.write(0x4305, 1, 50, false);
        m.write(0x420b, 1, 50, false);
        m.state.dma.start(49, 8);
    });
    let _ = sys.run_snes(Time::snes_master(100), DebugRequest::default(), &mut ());
    assert_eq!(sys.snes_peek(0x7e_0002), Some(0xff));
    assert_eq!(sys.machine().state.wram_addr, 2);
}

#[test]
fn nmi_irq_and_counter_latch_phase() {
    let mut sys = fixture(LOROM);
    sys.with_machine(|m| {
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
    });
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
    assert_eq!(sys.machine().state.refresh_remaining, 39);
    let _ = sys.run_snes(Time::snes_master(578), DebugRequest::default(), &mut ());
    assert_eq!(sys.machine().state.refresh_remaining, 0);
    assert_eq!(sys.machine().state.dma.phase, Phase::Idle);
    sys.with_machine(|m| m.write(0x420d, 1, 578, false));
    assert!(sys.machine().state.fastrom);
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
    sys.with_machine(|m| m.write(0x4200, 1, 0, false));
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
        raster.setini = u8::from(interlace);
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
    sys.with_machine(|m| {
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
    });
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
        (sys.machine().state.master, sys.machine().state.apu),
        grid.frontiers(end).unwrap()
    );
}

fn dma_fixture(board: Board, cpu: bool) -> System<Snes> {
    let mut rom = vec![0; 0x8000];
    // LDA #$08; STA $2126; STP.
    rom[..6].copy_from_slice(&[0xa9, 8, 0x8d, 0x26, 0x21, 0xdb]);
    rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    let mut sys = System::snes_boot(
        board,
        LOROM,
        rom.into_boxed_slice(),
        0,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .unwrap();
    if !cpu {
        sys.with_machine(|m| m.state.startup = u64::MAX);
    }
    sys
}

fn channel_setup(m: &mut Machine, ch: u16, mode: u8, b: u8, table: u32, count: u16) {
    let [low, high, bank, _] = table.to_le_bytes();
    let [count_lo, count_hi] = count.to_le_bytes();
    for (offset, value) in (0..).zip([mode, b, low, high, bank, count_lo, count_hi, 0x7e]) {
        m.write(0x4300 | (u32::from(ch) << 4) | offset, value, 0, false);
    }
}

fn run_to(sys: &mut System<Snes>, edge: u64, trace: &mut impl DebugObserver) {
    let end = Time::snes_master(edge);
    assert_eq!(
        sys.run_snes(end, DebugRequest::default(), trace),
        StopOutcome::Reached(end)
    );
}

fn start_mdma(sys: &mut System<Snes>, edge: u64, mask: u8) {
    run_to(sys, edge + 1, &mut ());
    sys.with_machine(|m| {
        m.write(0x420b, mask, edge, false);
        if m.state.dma.mask != 0 {
            m.state.dma.start(edge, 8);
        }
    });
}

fn raster_writes(trace: &Trace) -> Vec<RasterWrite> {
    trace
        .bus
        .iter()
        .filter_map(|beat| beat.raster_write)
        .collect()
}

#[test]
fn mdma_alignment_priority_and_zero_count() {
    for speed in [6, 8, 12] {
        for phase in 0..8 {
            for count in [1, 2, 4, 16] {
                let mut sys = dma_fixture(Board::default(), false);
                let writes = sys.with_machine(|m| {
                    channel_setup(m, 0, 0x08, 0x26, 0x7e_1000, count);
                    m.write(0x420b, 1, phase, false);
                    m.state.dma.start(phase, speed);
                    let byte_end = 24 + 8 * u64::from(count);
                    let elapsed = byte_end - phase;
                    let end = byte_end + u64::from(speed) - elapsed % u64::from(speed);
                    let mut writes = Vec::new();
                    for now in phase + 1..=end {
                        m.tick_master(now, &mut |beat| writes.extend(beat.raster_write));
                        assert_eq!(m.state.dma.phase == Phase::Idle, now == end);
                    }
                    writes
                });
                assert_eq!(
                    writes.iter().map(|w| w.master).collect::<Vec<_>>(),
                    (1..=u64::from(count))
                        .map(|n| 24 + 8 * n)
                        .collect::<Vec<_>>(),
                );
            }
        }
    }

    let mut sys = dma_fixture(Board::default(), false);
    for channel in 0u16..8 {
        sys.with_machine(|m| {
            let byte = channel.to_le_bytes()[0];
            let address = 0x7e_1000 + u32::from(channel);
            m.write(address, byte, 0, false);
            channel_setup(m, channel, 0, 0x26, address, 1);
        });
    }
    start_mdma(&mut sys, 0, 0xff);
    let mut trace = Trace::default();
    run_to(&mut sys, 160, &mut trace);
    assert_eq!(
        raster_writes(&trace)
            .iter()
            .map(|w| (w.source(), w.value))
            .collect::<Vec<_>>(),
        (0..8)
            .map(|ch| (BusSource::Mdma(ch), ch))
            .collect::<Vec<_>>(),
    );
    sys.with_machine(|m| {
        channel_setup(m, 0, 0x10, 0x80, 0x7e_0000, 0);
        // Keep an A-bus WRAM source but select a different B-bus port.
        m.write(0x4301, 0x81, 159, false);
    });
    start_mdma(&mut sys, 160, 1);
    let mut written = 0_u32;
    for now in 161..600_000 {
        sys.with_machine(|m| m.tick_master(now, &mut |beat| written += u32::from(beat.write)));
    }
    assert_eq!(written, 65_536);
    let ch = sys.snes_dma_channel(0).unwrap();
    assert_eq!(&ch.registers[2..7], &[0, 0, 0x7e, 0, 0]);
    assert!(!ch.mdma_enabled);
}

#[test]
fn mdma_forbidden_a_bus_and_forward_wram_conflict() {
    for address in [0x00_2100, 0x80_420b, 0x00_420c, 0x80_4300, 0x00_5000] {
        let mut sys = dma_fixture(Board::default(), false);
        sys.with_machine(|m| {
            channel_setup(m, 0, 0, 0x26, address, 1);
        });
        start_mdma(&mut sys, 0, 1);
        sys.with_machine(|m| m.state.mdr = 0x51);
        let mut trace = Trace::default();
        run_to(&mut sys, 50, &mut trace);
        assert_eq!(raster_writes(&trace)[0].value, 0x51);
        assert_eq!(
            trace.bus.iter().filter(|beat| !beat.write).count(),
            usize::from(address == 0x00_5000)
        );

        sys.with_machine(|m| {
            channel_setup(m, 0, 0x80, 0x3e, address, 1);
        });
        start_mdma(&mut sys, 50, 1);
        let mut trace = Trace::default();
        run_to(&mut sys, 100, &mut trace);
        if address != 0x00_5000 {
            assert!(trace.bus.iter().all(|beat| !beat.write));
        }
    }

    let mut sys = dma_fixture(Board::default(), false);
    sys.with_machine(|m| {
        m.write(0x7e_0000, 0x26, 0, false);
        m.write(0x7e_0001, 0x83, 0, false);
        m.write(0x2181, 1, 0, false);
        channel_setup(m, 0, 0, 0x80, 0x7e_0000, 1);
    });
    start_mdma(&mut sys, 0, 1);
    let mut trace = Trace::default();
    run_to(&mut sys, 50, &mut trace);
    assert_eq!(trace.bus.len(), 1);
    assert!(!trace.bus[0].write);
    assert_eq!(sys.machine().state.wram_addr, 1);
    assert_eq!(sys.snes_peek(0x7e_0001), Some(0x83));
}

#[test]
fn hdma_direct_and_indirect_modes() {
    let patterns: [&[u8]; 8] = [
        &[0],
        &[0, 1],
        &[0, 0],
        &[0, 0, 1, 1],
        &[0, 1, 2, 3],
        &[0, 1, 0, 1],
        &[0, 0],
        &[0, 0, 1, 1],
    ];
    for (mode, offsets) in (0..8).zip(patterns) {
        for indirect in [false, true] {
            let mut sys = dma_fixture(Board::default(), false);
            sys.with_machine(|m| {
                channel_setup(m, 0, mode | (u8::from(indirect) << 6), 0x26, 0x7e_1000, 0);
                let data = if indirect { 0x7e_1200 } else { 0x7e_1001 };
                m.write(0x7e_1000, 1, 0, false);
                for (i, offset) in (0_u8..).zip(offsets) {
                    m.write(data + u32::from(i), 0x90 | offset, 0, false);
                }
                if indirect {
                    for (address, value) in [(0x7e_1001, 0), (0x7e_1002, 0x12), (0x7e_1004, 0x81)] {
                        m.write(address, value, 0, false);
                    }
                }
                m.write(0x420c, 1, 0, false);
            });
            let mut init = Trace::default();
            run_to(&mut sys, 80, &mut init);
            let clocks: &[u64] = if indirect { &[28, 36, 44] } else { &[28] };
            assert_eq!(
                init.bus.iter().map(|beat| beat.at.edge).collect::<Vec<_>>(),
                clocks
            );
            let mut trace = Trace::default();
            run_to(&mut sys, 1200, &mut trace);
            let actual: Vec<_> = raster_writes(&trace)
                .iter()
                .map(|w| (w.source(), w.register, w.value, w.h_clock, w.dot))
                .collect();
            let expected: Vec<_> = (0_u16..)
                .zip(offsets)
                .map(|(i, offset)| {
                    let h = 1128 + 8 * i;
                    (
                        BusSource::Hdma(0),
                        0x2126 + u16::from(*offset),
                        0x90 | offset,
                        h,
                        h / 4,
                    )
                })
                .collect();
            assert_eq!(actual, expected);
            let ch = sys.snes_dma_channel(0).unwrap();
            assert!(ch.hdma_finished && ch.hdma_enabled);
            if indirect {
                assert_eq!(&ch.registers[5..11], &[0, 0x81, 0x7e, 5, 0x10, 0]);
            }
        }
    }
}

#[test]
fn hdma_aborts_only_its_channel_and_leaves_other_mdma_bytes_ordered() {
    let mut sys = dma_fixture(Board::default(), false);
    sys.with_machine(|m| {
        m.write(0x7e_1000, 1, 0, false);
        m.write(0x7e_1001, 0xa2, 0, false);
        m.write(0x7e_1100, 0x5b, 0, false);
        channel_setup(m, 0, 0, 0x26, 0x7e_1000, 20);
        channel_setup(m, 1, 0, 0x26, 0x7e_1100, 1);
        m.write(0x420c, 1, 0, false);
    });
    start_mdma(&mut sys, 1040, 3);
    let mut trace = Trace::default();
    run_to(&mut sys, 1200, &mut trace);
    assert_eq!(
        raster_writes(&trace)
            .iter()
            .map(|w| (w.source(), w.master))
            .collect::<Vec<_>>(),
        [
            (BusSource::Mdma(0), 1072),
            (BusSource::Mdma(0), 1080),
            (BusSource::Mdma(0), 1088),
            (BusSource::Mdma(0), 1096),
            (BusSource::Mdma(0), 1104),
            (BusSource::Hdma(0), 1120),
            (BusSource::Mdma(1), 1144),
        ],
    );
    assert_eq!(
        &sys.snes_dma_channel(0).unwrap().registers[2..7],
        &[5, 0x10, 0x7e, 15, 0]
    );
    assert_eq!(sys.snes_last_ppu_write(0x2126).unwrap().value, 0x5b);
    assert!(trace.bus.iter().all(|beat| beat.dma_channel.is_some()));
}

#[test]
fn mdma_phase_survives_refresh_on_both_cpu_revisions() {
    for (board, clocks) in [
        (Board::NtscShvc111, [528, 576, 584, 592]),
        (Board::Ntsc3Chip213, [528, 536, 584, 592]),
    ] {
        let mut sys = dma_fixture(board, false);
        sys.with_machine(|m| channel_setup(m, 0, 0, 0x26, 0x7e_1000, 4));
        start_mdma(&mut sys, 500, 1);
        let mut trace = Trace::default();
        run_to(&mut sys, 620, &mut trace);
        assert_eq!(
            raster_writes(&trace)
                .iter()
                .map(|w| w.master)
                .collect::<Vec<_>>(),
            clocks
        );
    }
}

#[test]
fn dma_errata_follow_cpu_stepping_and_bbad() {
    for board in [
        Board::NtscShvc111,
        Board::NtscShvc211,
        Board::Ntsc3Chip213,
        Board::Ntsc1Chip213,
    ] {
        let rev1 = board == Board::NtscShvc111;
        let mut sys = dma_fixture(board, false);
        sys.with_machine(|m| {
            m.write(0x7e_1000, 1, 0, false);
            channel_setup(m, 0, 0, 0x26, 0x7e_1000, 1);
            channel_setup(m, 1, 0, 0x26, 0x7e_1100, 5);
            m.write(0x420c, 1, 0, false);
        });
        assert_eq!(
            sys.snes_peek(0x4210).unwrap() & 0x0f,
            if rev1 { 1 } else { 2 }
        );
        start_mdma(&mut sys, 1040, 2);
        let mut trace = Trace::default();
        run_to(&mut sys, 1200, &mut trace);
        assert_eq!(sys.snes_dma_halted(), rev1);
        assert_eq!(raster_writes(&trace).len(), if rev1 { 5 } else { 6 });

        for workaround in [false, true] {
            let mut sys = dma_fixture(board, false);
            sys.with_machine(|m| {
                m.write(0x7e_1000, 1, 0, false);
                m.write(0x7e_1001, 7, 0, false);
                m.write(0x7e_1002, if workaround { 7 } else { 0 }, 0, false);
                channel_setup(
                    m,
                    0,
                    u8::from(workaround),
                    if workaround { 0xff } else { 0 },
                    0x7e_1000,
                    1,
                );
                channel_setup(m, 1, 0, 0x26, 0x7e_1100, 1);
                m.write(0x420c, 1, 0, false);
            });
            start_mdma(&mut sys, 1200, 2);
            let display = sys.snes_last_ppu_write(0x2100).unwrap();
            assert_eq!((display.source(), display.value), (BusSource::Hdma(0), 7));
            assert_eq!(display.master, if workaround { 1136 } else { 1128 });
            run_to(&mut sys, 1250, &mut ());
            let failed = board == Board::NtscShvc211 && !workaround;
            assert_eq!(sys.snes_peek(0x4315), Some(u8::from(failed)));
            assert_eq!(sys.snes_last_ppu_write(0x2126).is_none(), failed);
        }
    }
}

#[test]
fn hdma_request_uses_pre_strobe_enable_and_stops_at_vblank() {
    for edge in [1103, 1104, 1105] {
        let mut sys = dma_fixture(Board::default(), false);
        sys.with_machine(|m| {
            channel_setup(m, 0, 0, 0x26, 0x7e_1000, 1);
            m.write(0x7e_1000, 0x82, 0, false);
            m.write(0x420c, 1, 0, false);
        });
        run_to(&mut sys, 80, &mut ());
        sys.with_machine(|m| m.write(0x420c, 0, 79, false));
        run_to(&mut sys, edge + 1, &mut ());
        sys.with_machine(|m| m.write(0x420c, 1, edge, false));
        run_to(&mut sys, 1200, &mut ());
        assert_eq!(sys.snes_last_ppu_write(0x2126).is_some(), edge < 1104);
    }

    for display_end in [225, 240] {
        for line in [display_end - 1, display_end] {
            let mut sys = dma_fixture(Board::default(), false);
            sys.with_machine(|m| {
                channel_setup(m, 0, 0, 0x26, 0x7e_1000, 1);
                m.write(0x7e_1000, 2, 0, false);
                m.write(0x420c, 1, 0, false);
            });
            run_to(&mut sys, 80, &mut ());
            sys.with_machine(|m| {
                m.state.raster.display_end = display_end;
                m.state.raster.v = line;
            });
            let mut trace = Trace::default();
            run_to(&mut sys, 1200, &mut trace);
            assert_eq!(raster_writes(&trace).len(), usize::from(line < display_end));
        }
    }
}

#[test]
fn raster_strobes_and_dma_state_survive_all_continuations() {
    for cut in [350, 700, 1126, 2488] {
        let make = || {
            let mut sys = dma_fixture(Board::default(), true);
            sys.with_machine(|m| {
                channel_setup(m, 0, 0, 0x26, 0x7e_1000, 0);
                channel_setup(m, 1, 0, 0x26, 0x7e_1100, 1);
                for (address, value) in [
                    (0x7e_1000, 0x82),
                    (0x7e_1001, 0x12),
                    (0x7e_1002, 0x13),
                    (0x7e_1100, 0x10),
                ] {
                    m.write(address, value, 0, false);
                }
                m.write(0x420c, 1, 0, false);
            });
            start_mdma(&mut sys, 320, 2);
            sys
        };
        let mut sys = make();
        let mut prefix = Trace::default();
        run_to(&mut sys, cut, &mut prefix);
        let mut slot = sys.slot();
        sys.save(&mut slot).unwrap();
        let mut scratch = sys.state_scratch();
        let mut positional = vec![0; sys.snes_positional_len()];
        sys.save_snes_positional(&mut positional, &mut scratch)
            .unwrap();
        let (size, entries) = sys.snes_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; size];
        let len = sys.save_snes_file(&mut file, &mut scratch).unwrap();

        let mut suffix = Trace::default();
        run_to(&mut sys, 2600, &mut suffix);
        let last = sys.snes_last_ppu_write(0x2126);
        for restore in [0, 1, 2] {
            match restore {
                0 => sys.load(&mut slot).unwrap(),
                1 => sys.load_snes_positional(&positional, &mut scratch).unwrap(),
                _ => {
                    let _ = sys
                        .load_snes_file(&file[..len], &mut scratch, &mut Directory::new(entries))
                        .unwrap();
                }
            }
            assert_eq!(sys.cut(), Time::snes_master(cut));
            let mut replay = Trace::default();
            run_to(&mut sys, 2600, &mut replay);
            assert_eq!(replay, suffix);
            assert_eq!(sys.snes_last_ppu_write(0x2126), last);
        }

        let mut uninterrupted = Trace::default();
        run_to(&mut make(), 2600, &mut uninterrupted);
        prefix.bus.extend(suffix.bus);
        assert_eq!(prefix.bus, uninterrupted.bus);
        assert_eq!(
            raster_writes(&prefix)
                .iter()
                .map(|w| (w.source(), w.master, w.v, w.dot, w.value))
                .collect::<Vec<_>>(),
            [
                (BusSource::Mdma(1), 352, 0, 88, 0x10),
                (BusSource::Hdma(0), 1128, 0, 282, 0x12),
                (BusSource::Hdma(0), 2488, 1, 281, 0x13),
            ],
        );
    }

    let mut sys = dma_fixture(Board::default(), true);
    let mut trace = Trace::default();
    run_to(&mut sys, 240, &mut trace);
    let cpu = raster_writes(&trace)[0];
    assert_eq!(
        (cpu.source(), cpu.master, cpu.v, cpu.dot, cpu.value),
        (BusSource::Cpu, 232, 0, 58, 8)
    );
}

#[test]
fn hdma_write_once_reverse_and_two_indirect_terminators() {
    let mut sys = dma_fixture(Board::default(), false);
    sys.with_machine(|m| {
        // Channel 0 finishes while channel 1 is still active, so its
        // terminator consumes both indirect pointer bytes.
        for (offset, value) in (0..).zip([1, 0, 0x12, 0, 0x34, 0x56]) {
            m.write(0x7e_1000 + offset, value, 0, false);
        }
        for (offset, value) in (0..).zip([2, 0, 0x13, 0, 0x78]) {
            m.write(0x7e_1100 + offset, value, 0, false);
        }
        m.write(0x7e_1200, 0x45, 0, false);
        m.write(0x7e_1301, 0xa5, 0, false);
        channel_setup(m, 0, 0x40, 0x26, 0x7e_1000, 0);
        channel_setup(m, 1, 0xc0, 0x3e, 0x7e_1100, 0);
        m.write(0x420c, 3, 0, false);
    });

    let mut first = Trace::default();
    run_to(&mut sys, 1250, &mut first);
    assert_eq!(raster_writes(&first)[0].value, 0x45);
    let write = first
        .bus
        .iter()
        .find(|beat| beat.write && beat.source == BusSource::Hdma(1))
        .unwrap();
    assert_eq!(
        (write.at.edge, write.address, write.data),
        (1136, 0x7e_1300, 1)
    );
    assert_eq!(sys.snes_peek(0x7e_1300), Some(1));
    assert_eq!(
        &sys.snes_dma_channel(0).unwrap().registers[5..11],
        &[0x34, 0x56, 0x7e, 6, 0x10, 0]
    );

    let mut second = Trace::default();
    run_to(&mut sys, 2600, &mut second);
    assert!(second.bus.iter().all(|beat| !beat.write));
    assert_eq!(sys.snes_peek(0x7e_1301), Some(0xa5));
    assert_eq!(
        &sys.snes_dma_channel(1).unwrap().registers[5..11],
        &[0, 0x78, 0x7e, 5, 0x11, 0]
    );
}

#[test]
fn hdma_init_phase_and_terminated_indirect_pointer() {
    for (board, clocks) in [
        (Board::NtscShvc111, [36, 44]),
        (Board::NtscShvc211, [28, 36]),
    ] {
        let mut sys = dma_fixture(board, false);
        sys.with_machine(|m| {
            channel_setup(m, 0, 0x40, 0x26, 0x7e_1000, 0xffff);
            m.write(0x7e_1001, 0xab, 0, false);
            m.write(0x420c, 1, 0, false);
        });
        let mut trace = Trace::default();
        run_to(&mut sys, 80, &mut trace);
        assert_eq!(
            trace
                .bus
                .iter()
                .map(|beat| beat.at.edge)
                .collect::<Vec<_>>(),
            clocks
        );
        assert_eq!(
            &sys.snes_dma_channel(0).unwrap().registers[5..11],
            &[0, 0xab, 0x7e, 2, 0x10, 0]
        );
    }
}

fn peripheral_report(sys: &mut System<Snes>, port: u32, bits: u8) -> u32 {
    sys.with_machine(|board| {
        board.write(0x4016, 1, 0, false);
        board.write(0x4016, 0, 0, false);
        (0..bits).fold(0, |report, _| {
            (report << 1) | u32::from(board.read(port) & 1)
        })
    })
}

#[test]
fn mouse_sign_magnitude_retains_direction_and_cycles_measured_curves() {
    use super::{SnesMouseInput, SnesPeripheral};

    let mut sys = fixture(LOROM);
    assert!(sys.snes_set_peripheral(0, SnesPeripheral::Mouse));
    assert!(sys.snes_mouse(
        0,
        SnesMouseInput {
            dx: -4,
            dy: -7,
            buttons: 3
        }
    ));
    assert_eq!(peripheral_report(&mut sys, 0x4016, 32), 0x00c1_8784);
    assert_eq!(sys.with_machine(|m| m.read(0x4016)) & 1, 1);
    // A second latch consumes no additional motion, but both axes stay negative.
    assert_eq!(peripheral_report(&mut sys, 0x4016, 32), 0x00c1_8080);

    for (dx, dy, expected) in [
        (4, -7, 0x0011_9508),
        (-4, 7, 0x0021_1c8c),
        (i32::MIN, 300, 0x0001_7fff),
    ] {
        assert!(sys.snes_mouse(0, SnesMouseInput { dx, dy, buttons: 0 }));
        let report = sys.with_machine(|board| {
            board.write(0x4016, 1, 0, false);
            assert_eq!(board.peek(0x4016) & 1, 0);
            assert_eq!(board.read(0x4016) & 1, 0);
            board.write(0x4016, 0, 0, false);
            (0..32).fold(0, |report, _| {
                (report << 1) | u32::from(board.read(0x4016) & 1)
            })
        });
        assert_eq!(report, expected);
    }
}

fn run_to_gun_dot(sys: &mut System<Snes>, edge: u64) {
    let time = Time::snes_master(edge);
    assert_eq!(
        sys.run_snes(time, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(time)
    );
}

fn assert_gun_counters(sys: &mut System<Snes>, h: u8, v: u8) {
    sys.with_machine(|board| {
        assert_ne!(board.read(0x213f) & 0x40, 0);
        assert_eq!(board.read(0x213c), h);
        assert_eq!(board.read(0x213c) & 1, 0);
        assert_eq!(board.read(0x213d), v);
        assert_eq!(board.read(0x213d) & 1, 0);
        assert_eq!(board.read(0x213f) & 0x40, 0);
    });
}

#[test]
fn scope_latches_only_at_calibrated_dot_and_reports_button_edges() {
    use super::{SnesGunInput, SnesPeripheral};
    let mut sys = fixture(LOROM);
    assert!(sys.snes_set_peripheral(1, SnesPeripheral::SuperScope));
    assert!(sys.snes_gun(
        false,
        SnesGunInput {
            aim: Some([34, 15]),
            buttons: 0b1011
        }
    ));
    let target = 12 * 1364 + 44 * 4;
    run_to_gun_dot(&mut sys, target);
    assert_eq!(sys.with_machine(|m| m.read(0x213f)) & 0x40, 0);
    run_to_gun_dot(&mut sys, target + 1);
    assert_gun_counters(&mut sys, 44, 12);
    assert_eq!(peripheral_report(&mut sys, 0x4017, 16), 0xd0ff);
    assert_eq!(peripheral_report(&mut sys, 0x4017, 16), 0x40ff);
    assert!(sys.snes_gun(
        false,
        SnesGunInput {
            aim: None,
            buttons: 0b0111
        }
    ));
    assert_eq!(peripheral_report(&mut sys, 0x4017, 16), 0xe2ff);
    assert_eq!(peripheral_report(&mut sys, 0x4017, 16), 0xe2ff);
    assert_eq!(sys.with_machine(|m| m.read(0x4017)) & 3, 1);
}

/// The CPU of the fixture stops, so the fast path skips whole lines around the
/// latch.
#[test]
fn play_fast_latches_a_light_gun_like_the_reference() {
    use super::{SnesAvStage, SnesGunInput, SnesPeripheral};
    for (kind, aim) in [
        (SnesPeripheral::SuperScope, [34, 15]),
        (SnesPeripheral::Justifier, [20, 12]),
    ] {
        let boot = || {
            let mut sys = fixture(LOROM);
            assert!(sys.snes_set_peripheral(1, kind));
            let input = SnesGunInput {
                aim: Some(aim),
                buttons: 1,
            };
            assert!(sys.snes_gun(false, input));
            sys
        };
        super::assert_play_matches_reference(boot, None);

        let mut sys = boot();
        let cut = Time::snes_master(20 * 1364);
        assert_eq!(
            SnesAvStage::new().run_to(&mut sys, cut, DebugRequest::default(), &mut ()),
            StopOutcome::Reached(cut)
        );
        assert_gun_counters(&mut sys, 44, 12);
    }
}

#[test]
fn justifiers_alternate_gun_at_out0_falling_edge_and_obey_wrio() {
    use super::{SnesGunInput, SnesPeripheral};
    const FIELD: u64 = 357_368;
    let blue = SnesGunInput {
        aim: Some([32, 10]),
        buttons: 1,
    };
    let pink = SnesGunInput {
        aim: Some([64, 20]),
        buttons: 2,
    };
    for kind in [SnesPeripheral::Justifier, SnesPeripheral::DualJustifier] {
        let dual = kind == SnesPeripheral::DualJustifier;
        let mut sys = fixture(LOROM);
        assert!(sys.snes_set_peripheral(1, kind));
        assert!(sys.snes_gun(false, blue));
        assert_eq!(sys.snes_gun(true, pink), dual);

        run_to_gun_dot(&mut sys, 10 * 1364 + 56 * 4 + 1);
        assert_gun_counters(&mut sys, 56, 10);
        // Advance into VBlank before toggling active gun so Pink does not latch in Field 0.
        run_to_gun_dot(&mut sys, 230 * 1364);
        let flags = if dual { 0x98 } else { 0x88 };
        assert_eq!(peripheral_report(&mut sys, 0x4017, 32), 0x000e_5500 | flags);
        assert_eq!(sys.with_machine(|m| m.read(0x4017)) & 3, 1);

        run_to_gun_dot(&mut sys, FIELD + 20 * 1364 + 88 * 4);
        assert_eq!(sys.with_machine(|m| m.read(0x213f)) & 0x40, 0);
        run_to_gun_dot(&mut sys, FIELD + 20 * 1364 + 88 * 4 + 1);
        if dual {
            assert_gun_counters(&mut sys, 88, 20);
        } else {
            assert_eq!(sys.with_machine(|m| m.read(0x213f)) & 0x40, 0);
        }
        assert_eq!(
            peripheral_report(&mut sys, 0x4017, 32),
            0x000e_5500 | (flags & !8)
        );

        // WRIO falling edge latches immediately, then disarms the sensor.
        sys.with_machine(|m| m.write(0x4201, 0, 0, false));
        assert_ne!(sys.with_machine(|m| m.read(0x213f)) & 0x40, 0);
        run_to_gun_dot(&mut sys, 2 * FIELD - 4 + 10 * 1364 + 56 * 4 + 1);
        sys.with_machine(|m| m.write(0x4201, 0x80, 0, false));
        assert_gun_counters(&mut sys, 88, 20);
    }
}
