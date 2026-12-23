// SPDX-License-Identifier: MPL-2.0

use crate::snes::WithMachine;
use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_state::{MemClass, Stateful, file::Directory};
use top_time::Time;

use crate::System;
use crate::snes::{
    Board, BusBeat, DebugObserver, DebugRequest, Snes, SnesDebugExt, SnesExt, SnesRunExt,
    SnesStateExt, StopOutcome,
    board::PowerOnPolicy,
    cart::{GsuRevision, Mapper},
};

fn fixture(revision: GsuRevision, battery: bool) -> System<Snes> {
    let mut rom = vec![0xdb; 0x8000];
    let code = [
        0xfe, 0x1e, 0x81, 0xa0, 3, 0x4e, 0x4c, 0x4c, 0x3d, 0x4c, 0xa1, 0x11, 0x31, 0x90, 0xef, 0, 1,
    ];
    rom[0x100..0x100 + code.len()].copy_from_slice(&code);
    rom[0x7ffc..0x7ffe].copy_from_slice(&[0x00, 0x80]);
    System::snes_boot(
        Board::Ntsc3Chip213,
        Mapper::SuperFx { revision, battery },
        rom.into_boxed_slice(),
        0x8000,
        PowerOnPolicy::Zeroed,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn run(sys: &mut System<Snes>, edge: u64, obs: &mut dyn DebugObserver) {
    let at = Time::snes_master(edge);
    assert_eq!(
        sys.run_snes(at, DebugRequest::default(), obs),
        StopOutcome::Reached(at)
    );
}

fn write(sys: &mut System<Snes>, address: u32, value: u8) {
    let now = sys.machine().state.master;
    sys.with_machine(|m| m.write(address, value, now, false));
}

fn start(sys: &mut System<Snes>) {
    for (reg, byte) in [(0x303a, 0x18), (0x301e, 0), (0x301f, 0x81)] {
        write(sys, reg, byte);
    }
}

#[test]
fn revision_maps_conflicts_irq_and_warm_reset() {
    for revision in [
        GsuRevision::MarioChip1,
        GsuRevision::Gsu1,
        GsuRevision::Gsu1A,
        GsuRevision::Gsu2,
        GsuRevision::Gsu2Sp1,
    ] {
        let mut sys = fixture(revision, false);
        assert_eq!(
            sys.snes_peek(0x303b),
            Some(if revision == GsuRevision::MarioChip1 {
                1
            } else {
                4
            })
        );
        assert!(sys.snes_sram().iter().all(|&b| b == 0));
        assert!(sys.snes_gsu_cache().unwrap().iter().all(|&b| b == 0));
        assert_eq!(sys.snes_gsu().unwrap().registers(), [0; 16]);
        assert_eq!(sys.snes_gsu().unwrap().status(), 0);
        let mut blocks = Vec::new();
        sys.machine()
            .blocks(|b| blocks.push((b.id().key, b.class())));
        assert!(blocks.contains(&(14, MemClass::Volatile)));
        assert!(blocks.contains(&(2, MemClass::Volatile)));
        write(&mut sys, 0x70_0123, 0x55);
        write(&mut sys, 0x7e_0000, 0xaa);
        let mirror = sys.snes_peek(0x00_6123);
        assert_eq!(mirror == Some(0x55), revision != GsuRevision::MarioChip1);
        run(&mut sys, 245, &mut ());
        start(&mut sys);
        assert_eq!(sys.snes_peek(0x3034), Some(0));
        let vectors = [4, 1, 0, 1, 0, 1, 8, 1, 0, 1, 12, 1];
        for (addr, byte) in (0xffe4..).zip(vectors) {
            assert_eq!(sys.snes_peek(addr), Some(byte));
        }
        assert_eq!(sys.snes_peek(0x70_0123), Some(0));
        write(&mut sys, 0x70_0123, 0xaa);
        assert_eq!(sys.snes_sram()[0x123], 0x55);
        write(&mut sys, 0x303a, 0x08);
        run(&mut sys, 270, &mut ());
        assert_eq!(sys.snes_gsu().unwrap().retired(), 0);
        write(&mut sys, 0x303a, 0x18);
        run(&mut sys, 800, &mut ());
        let gsu = sys.snes_gsu().unwrap();
        assert!(!gsu.running() && gsu.irq());
        assert_eq!(gsu.registers()[15], 0x8111);
        assert_ne!(sys.snes_peek(0x3031).unwrap() & 0x80, 0);
        assert_ne!(sys.with_machine(|m| m.read(0x3031)) & 0x80, 0);
        assert!(!sys.snes_gsu().unwrap().irq());
        assert!(sys.snes_reset_at(Time::snes_master(801)));
        run(&mut sys, 803, &mut ());
        assert_eq!(sys.snes_gsu().unwrap().registers(), [0; 16]);
        assert_eq!(sys.snes_sram()[0x123], 0x55);
        assert!(sys.snes_gsu_cache().unwrap().iter().all(|&b| b == 0));
    }
    let mut masked = fixture(GsuRevision::Gsu2, true);
    assert_eq!(masked.machine().cart.sram.class(), MemClass::Durable);
    run(&mut masked, 245, &mut ());
    write(&mut masked, 0x3037, 0x80);
    start(&mut masked);
    run(&mut masked, 800, &mut ());
    assert!(!masked.snes_gsu().unwrap().irq());
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Trace(Vec<BusBeat>);

impl DebugObserver for Trace {
    fn bus(&mut self, beat: BusBeat) {
        self.0.push(beat);
    }
}

#[test]
fn irregular_snaps_preserve_shared_ram_and_pending_pipeline() {
    let make = || {
        let mut sys = fixture(GsuRevision::Gsu2, false);
        run(&mut sys, 245, &mut ());
        start(&mut sys);
        sys
    };
    for edge in [246, 317, 344, 367, 398, 428, 547] {
        let mut sys = make();
        let mut prefix = Trace::default();
        run(&mut sys, edge, &mut prefix);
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
        run(&mut sys, 800, &mut suffix);
        let state = *sys.snes_gsu().unwrap();
        assert!(state.irq());
        let ram = sys.snes_sram().to_vec();
        let cache = sys.snes_gsu_cache().unwrap().to_vec();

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
            assert_eq!(sys.cut(), Time::snes_master(edge));
            let mut replay = Trace::default();
            run(&mut sys, 800, &mut replay);
            assert_eq!(replay, suffix);
            assert_eq!(sys.snes_gsu(), Some(&state));
            assert_eq!(sys.snes_sram(), ram);
            assert_eq!(sys.snes_gsu_cache().unwrap(), cache);
        }

        let mut uninterrupted = Trace::default();
        run(&mut make(), 800, &mut uninterrupted);
        prefix.0.extend(suffix.0);
        assert_eq!(prefix, uninterrupted);

        let mut wrong = fixture(GsuRevision::Gsu1A, false);
        assert!(
            wrong
                .load_snes_positional(&positional, &mut scratch)
                .is_err()
        );
        assert_eq!(wrong.cut(), Time::snes_master(0));
    }
}

#[test]
fn pc_breakpoint_keeps_prefetch_boundary_resumable() {
    struct Break;
    impl DebugObserver for Break {
        fn gsu_execute(&self, pc: u32) -> bool {
            pc == 0x8100
        }
    }
    let mut sys = fixture(GsuRevision::Gsu2, false);
    run(&mut sys, 245, &mut ());
    start(&mut sys);
    let end = Time::snes_master(800);
    let StopOutcome::Stopped(stop) = sys.run_snes(end, DebugRequest::default(), &mut Break) else {
        panic!("Super FX breakpoint must stop before the opcode");
    };
    assert_eq!(stop.reasons.gsu_pc, Some(0x8100));
    assert_eq!(
        sys.snes_gsu_disassemble(0x8100).unwrap().2,
        "IWT R14,#$811E"
    );
    assert_eq!(
        sys.run_snes(
            end,
            DebugRequest {
                resume: stop.resume,
                ..DebugRequest::default()
            },
            &mut Break
        ),
        StopOutcome::Reached(end)
    );
    assert!(sys.snes_gsu().unwrap().irq());
}
