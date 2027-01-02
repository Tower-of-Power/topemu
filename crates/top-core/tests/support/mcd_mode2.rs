// SPDX-License-Identifier: MPL-2.0
//! `crates/top-core/src/mcd/mod.rs` T1/T2/T3/T5/T8. Authored bytes only; confidence follows that spec.
extern crate std;

use super::mode1_tests::{
    Audio, Picture, Trace, mode1_config, move_b, move_b_imm, move_l, move_l_imm, move_w,
    move_w_imm, rom_with_code, wram_u16, wram_u32,
};
use super::*;
use crate::{Inspect, Play, RunOutcome};
use alloc::{vec, vec::Vec};

fn firmware(code: &[u8], high: u16, board: Board) -> CdBios {
    let mut bytes = rom_with_code(code);
    bytes.resize(CD_BIOS_LEN, 0);
    bytes[0x70..0x74].copy_from_slice(&[high.to_be_bytes(), 0xfd0cu16.to_be_bytes()].concat());
    CdBios::new(
        bytes.into_boxed_slice(),
        cd_region_from_board(board).unwrap(),
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap()
}

fn build(bios: CdBios, board: Board, phase: u64, strict: bool, id: u64) -> System<MdCd> {
    System::power_on_mode2(
        Mode2Config {
            board,
            options: MdOptions::default(),
            bios,
            phase,
            drive_phase: 0,
            strict,
            word: WordRamProfile::default(),
        },
        Box::default(),
        NonZeroU64::new(id).unwrap(),
    )
    .unwrap()
}

fn run(s: &mut System<MdCd>, end: u64) {
    assert_eq!(
        s.run_until(&mut Play, Time::md(end), &mut s.slot()),
        RunOutcome::Reached(Time::md(end))
    );
}

fn tmss_board(pal: bool) -> Board {
    Board {
        reverse_priority: pal,
        pal,
        version: 1,
        tmss: true,
        boot_tmss: true,
        ..Board::EARLY_NTSC
    }
}

fn handshake(board: Board) -> CdBios {
    let mut main = Vec::new();
    // Record the cold state before BIOS initialization, unlock the TMSS VDP.
    move_w(&mut main, 0xa1_2000, 0xff_0010);
    move_w(&mut main, 0xa1_2002, 0xff_0012);
    move_b(&mut main, 0xa1_0001, 0xff_0014);
    move_l_imm(&mut main, u32::from_be_bytes(*b"SEGA"), 0xa1_4000);
    // /CART must keep the overlay unmapped even after a boot-select write.
    move_b_imm(&mut main, 0, 0xa1_4101);
    move_l(&mut main, 0x100, 0xff_0018);
    move_w(&mut main, 0xc0_0004, 0xff_001c); // VDP must be unlocked
    // If warm reset returned here, skip CD initialization and report the latch.
    main.extend_from_slice(&[0x4a, 0x79, 0x00, 0xff, 0x00, 0x02]); // TST.W $FF0002
    let branch = main.len();
    main.extend_from_slice(&[0x66, 0x00, 0, 0]); // BNE.W warm
    move_b_imm(&mut main, 2, 0xa1_2001);
    main.extend_from_slice(&[0x08, 0x39, 0x00, 0x01, 0x00, 0xa1, 0x20, 0x01, 0x67, 0xf6]);
    move_l_imm(&mut main, 0x0007_fff0, 0x02_0000);
    move_l_imm(&mut main, 0x80, 0x02_0004);
    move_l_imm(&mut main, 0x180, 0x02_0068); // Sub IRQ2 autovector
    move_w_imm(&mut main, 0x4e73, 0x02_0180); // RTE
    let mut sub = Vec::new();
    move_w_imm(&mut sub, 4, 0xff_8032); // enable IRQ2
    sub.extend_from_slice(&[0x46, 0xfc, 0x20, 0x00]); // MOVE #$2000,SR
    sub.extend_from_slice(&[0x0c, 0x39, 0x00, 0xa5, 0x00, 0xff, 0x80, 0x0e, 0x66, 0xf6]);
    sub.extend_from_slice(&[0x30, 0x39, 0x00, 0xff, 0x80, 0x10, 0x06, 0x40, 0x01, 0x11]);
    sub.extend_from_slice(&[0x33, 0xc0, 0x00, 0xff, 0x80, 0x20]); // status0 = cmd0 + $111
    move_b_imm(&mut sub, 0x5a, 0xff_800f);
    // Mailbox loop: D1 increments, status1 follows. Preserved across MD reset.
    sub.extend_from_slice(&[0x52, 0x41, 0x33, 0xc1, 0x00, 0xff, 0x80, 0x22, 0x60, 0xf6]);
    for (i, bytes) in sub.chunks_exact(2).enumerate() {
        move_w_imm(
            &mut main,
            u16::from_be_bytes([bytes[0], bytes[1]]),
            0x02_0080 + u32::try_from(i).unwrap() * 2,
        );
    }
    move_w_imm(&mut main, 0xabcd, 0xa1_2006);
    move_b_imm(&mut main, 1, 0xa1_2001); // release SRES and bus request
    move_w_imm(&mut main, 0x1234, 0xa1_2010);
    move_b_imm(&mut main, 0xa5, 0xa1_200e);
    main.extend_from_slice(&[0x0c, 0x39, 0x00, 0x5a, 0x00, 0xa1, 0x20, 0x0f, 0x66, 0xf6]);
    move_w(&mut main, 0xa1_2020, 0xff_0000);
    move_b_imm(&mut main, 1, 0xa1_2000); // assert IFL2
    main.extend_from_slice(&[0x08, 0x39, 0x00, 0x00, 0x00, 0xa1, 0x20, 0x00, 0x66, 0xf6]);
    move_w_imm(&mut main, 0xcafe, 0xff_0002);
    main.extend_from_slice(&[0x60, 0xfe]);
    let warm = main.len();
    let displacement = i16::try_from(warm - branch - 2).unwrap();
    main[branch + 2..branch + 4].copy_from_slice(&displacement.to_be_bytes());
    move_w(&mut main, 0x72, 0xff_0004);
    move_w_imm(&mut main, 0xbeef, 0xff_0006);
    main.extend_from_slice(&[0x60, 0xfe]);
    firmware(&main, 0xffff, board)
}

#[test]
fn t1_authored_disc_boot_upload_mailbox_and_ifl2() {
    for pal in [false, true] {
        let board = tmss_board(pal);
        let bios = handshake(board);
        let mut s = build(bios.clone(), board, 0, false, 1);
        run(&mut s, 100_000);
        assert_eq!(s.cd_expansion_base(), 0);
        assert_eq!(s.cd_profile(), Some(CD_BOOT_NONSTRICT_PROFILE));
        assert_eq!(wram_u16(&s, 0x10), 2);
        assert_eq!(wram_u16(&s, 0x12), 1);
        assert_eq!(s.work_ram()[0x14], if pal { 0xc1 } else { 0x81 });
        assert_eq!(wram_u32(&s, 0x18), u32::from_be_bytes(*b"SEGA"));
        assert_eq!(wram_u16(&s, 0), 0x1345);
        assert_eq!(wram_u16(&s, 2), 0xcafe);
        assert_eq!(
            s.machine
                .sys
                .expansion
                .island
                .c
                .gate
                .register(Port::Main, 0, &CycleReq::default(), 0)
                .unwrap()
                & 0x100,
            0,
            "Sub IACK cleared IFL2"
        );
        assert!(!s.machine.sys.expansion.island.c.cpu.held_in_reset());
        assert_eq!(s.machine.sys.config.bios, bios, "firmware is immutable");
        // A supplied TMSS image has a different reset PC; it must stay unmapped.
        let mut supplied = vec![0; 2048];
        supplied[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 0, 0x20]);
        supplied[0x20..0x22].copy_from_slice(&[0x60, 0xfe]);
        let mut with_tmss = System::<MdCd>::power_on_mode2(
            Mode2Config {
                board,
                options: MdOptions::default(),
                bios,
                phase: 0,
                drive_phase: 0,
                strict: false,
                word: WordRamProfile::default(),
            },
            supplied.into_boxed_slice(),
            NonZeroU64::new(2).unwrap(),
        )
        .unwrap();
        run(&mut with_tmss, 100_000);
        assert_eq!(wram_u16(&with_tmss, 2), 0xcafe);
    }
}

fn map_code() -> Vec<u8> {
    let mut code = Vec::new();
    move_w_imm(&mut code, 0xdead, 0x100);
    for (src, dst) in [
        (0x100, 0xff_0000),
        (0x04_0100, 0xff_0004),
        (0x1c_0100, 0xff_0008),
    ] {
        move_l(&mut code, src, dst);
    }
    move_w_imm(&mut code, 0xcafe, 0x02_0100);
    move_w(&mut code, 0x06_0100, 0xff_000c);
    move_w(&mut code, 0x1e_0100, 0xff_000e);
    move_w_imm(&mut code, 0xbeef, 0x20_0100);
    move_w(&mut code, 0x24_0100, 0xff_0010);
    move_w(&mut code, 0x3c_0100, 0xff_0012);
    move_w_imm(&mut code, 0xdead, 0x40_0100);
    move_w(&mut code, 0x40_0100, 0xff_0014);
    move_w(&mut code, 0x7f_fffe, 0xff_0016);
    code.extend_from_slice(&[0x60, 0xfe]);
    code
}

#[test]
fn t2_main_map_sweep_and_rom_write_ignored() {
    let board = Board::EARLY_NTSC;
    let mut s = build(firmware(&map_code(), 0xffff, board), board, 0, false, 1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    assert_eq!(
        s.run_until(&mut trace, Time::md(20_000), &mut s.slot()),
        RunOutcome::Reached(Time::md(20_000))
    );
    for offset in [0, 4, 8] {
        assert_eq!(wram_u32(&s, offset), u32::from_be_bytes(*b"SEGA"));
    }
    for offset in [0x0c, 0x0e] {
        assert_eq!(wram_u16(&s, offset), 0xcafe);
    }
    for offset in [0x10, 0x12] {
        assert_eq!(wram_u16(&s, offset), 0xbeef);
    }
    // The vacant slot drives no lanes: the board's retained instruction word
    // ($00FF, the destination high extension word) is sampled (md/bus.md).
    assert_eq!(wram_u16(&s, 0x14), 0x00ff);
    assert_eq!(wram_u16(&s, 0x16), 0x00ff);
    assert!(trace.obs.0.iter().any(|(storage, e)| *storage == crate::Storage::CdWordRam as u16 && e.addr == 0x24_0100));
}

// Gate array §8. The ID alias and control read are the U-0223 profile.
#[test]
fn mode2_backup_cart_boot_play_exact_and_state_identity() {
    let board = Board::EARLY_NTSC;
    let mut code = Vec::new();
    move_b(&mut code, 0x40_0001, 0xff_0000);
    move_b(&mut code, 0x60_0001, 0xff_0001);
    move_b_imm(&mut code, 1, 0x70_0001);
    move_w_imm(&mut code, 0x125a, 0x60_0000);
    move_b(&mut code, 0x64_0001, 0xff_0002);
    move_b(&mut code, 0x70_0001, 0xff_0003);
    code.extend_from_slice(&[0x60, 0xfe]);
    let bios = firmware(&code, 0xffff, board);
    let boot = |kib, save: Option<&[u8]>| {
        let size = top_cart::CdBackupSize::from_kib(kib).unwrap();
        System::power_on_mode2_with_slot(
            Mode2Config {
                board,
                options: MdOptions::default(),
                bios: bios.clone(),
                phase: 0,
                drive_phase: 0,
                strict: false,
                word: WordRamProfile::default(),
            },
            Box::default(),
            NonZeroU64::MIN,
            Vec::new(),
            None,
            Some((size, save)),
        )
    };
    let initial = vec![0xa5; 128 * 1024];
    assert!(boot(128, Some(&initial[1..])).is_err());
    let mut play = boot(128, Some(&initial)).unwrap();
    let mut exact = boot(128, Some(&initial)).unwrap();
    run(&mut play, 20_000);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    assert_eq!(
        exact.run_until(&mut trace, Time::md(20_000), &mut exact.slot()),
        RunOutcome::Reached(Time::md(20_000))
    );
    for machine in [&play, &exact] {
        assert_eq!(machine.cd_expansion_base(), 0);
        assert_eq!(wram_u32(machine, 0), 0x04a5_5a01);
        assert_eq!(machine.export_save()[0], 0x5a);
        assert_eq!(machine.export_cd_bram(), &[0; CD_BRAM_LEN]);
    }
    let fresh = boot(128, None).unwrap();
    assert_eq!(
        play.configuration_fingerprint(),
        fresh.configuration_fingerprint()
    );
    let mut restored = restore_file(&mut play, fresh);
    assert_eq!(restored.export_save(), play.export_save());
    let mut slot = restored.slot();
    restored.save(&mut slot).unwrap();
    let mut assert_rejected = |other: &mut System<MdCd>| {
        assert_ne!(
            other.configuration_fingerprint(),
            play.configuration_fingerprint()
        );
        let before = tests::digest(other);
        assert!(other.load(&mut slot).is_err());
        assert_eq!(before, tests::digest(other));
    };
    assert_rejected(&mut boot(256, None).unwrap());
    assert_rejected(&mut build(bios, board, 0, false, 2));
}

fn vector_code() -> Vec<u8> {
    let mut code = Vec::new();
    move_l(&mut code, 0x70, 0xff_0000);
    move_w_imm(&mut code, 0xabcd, 0xa1_2006);
    move_l(&mut code, 0x70, 0xff_0004);
    move_l(&mut code, 0x04_0070, 0xff_0008);
    move_l(&mut code, 0x1c_0070, 0xff_000c);
    code.extend_from_slice(&[0x60, 0xfe]);
    code
}

#[test]
fn t3_vector_high_conditional_strict_stop_and_latch_mirrors() {
    let board = Board::EARLY_NTSC;
    let code = vector_code();
    for (high, strict) in [(0xffff, false), (0xffff, true), (0x1234, false)] {
        let mut s = build(firmware(&code, high, board), board, 0, strict, 1);
        run(&mut s, 20_000);
        assert_eq!(wram_u32(&s, 0), u32::from(high) << 16 | 0xffff);
        for offset in [4, 8, 12] {
            assert_eq!(wram_u32(&s, offset), u32::from(high) << 16 | 0xabcd);
        }
    }
    let bios = firmware(&code, 0x1234, board);
    let mut s = build(bios.clone(), board, 0, true, 2);
    let mut exact = build(bios, board, 0, true, 3);
    let outcome = s.run_until(&mut Play, Time::md(20_000), &mut s.slot());
    assert!(
        matches!(outcome, RunOutcome::UnknownHardware { evidence, .. } if evidence == Unknown::VectorLane.evidence())
    );
    let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    assert_eq!(
        exact.run_until(&mut reference, Time::md(20_000), &mut exact.slot()),
        outcome
    );
    assert_eq!(tests::digest(&mut s), tests::digest(&mut exact));
}

#[test]
fn t5_front_panel_reset_preserves_cd_island_during_mailbox_loop() {
    let board = tmss_board(false);
    let bios = handshake(board);
    let mut reset = build(bios.clone(), board, 0, false, 1);
    let mut control = build(bios, board, 0, false, 2);
    run(&mut reset, 100_000);
    run(&mut control, 100_000);
    assert_eq!(wram_u16(&reset, 2), 0xcafe);
    reset.submit_soft_reset(Time::md(100_001)).unwrap();
    run(&mut reset, 130_000);
    run(&mut control, 130_000);
    assert_eq!(
        wram_u16(&reset, 6),
        0xbeef,
        "Main restarted through BIOS vectors"
    );
    assert_eq!(wram_u16(&reset, 4), 0xabcd, "H-INT latch survived");
    let a = &reset.machine.sys.expansion.island.c;
    let b = &control.machine.sys.expansion.island.c;
    assert_eq!(a.ram.bytes(), b.ram.bytes());
    assert_eq!(a.word.bytes(), b.word.bytes());
    assert_eq!(
        a.cpu.registers(),
        b.cpu.registers(),
        "Sub PC and loop progress unchanged"
    );
    assert_eq!(
        top_state::scalar_hash(*b"TEST", *b"CSUB", &a.cpu_image()),
        top_state::scalar_hash(*b"TEST", *b"CSUB", &b.cpu_image())
    );
    assert_eq!(
        top_state::scalar_hash(*b"TEST", *b"GATE", &a.gate),
        top_state::scalar_hash(*b"TEST", *b"GATE", &b.gate)
    );
}

#[test]
fn mode2_identity_rejects_mode1_state_without_mutation() {
    let board = Board::EARLY_NTSC;
    let bios = firmware(&[0x60, 0xfe], 0xffff, board);
    let mut disc = build(bios.clone(), board, 0, false, 1);
    let mut cart = System::<MdCd>::power_on_mode1(
        mode1_config(board, bios, 0, false),
        Image::from_raw(Box::default()),
        Box::default(),
        &[],
        None,
        NonZeroU64::new(2).unwrap(),
    )
    .unwrap();
    assert_ne!(
        disc.configuration_fingerprint(),
        cart.configuration_fingerprint()
    );
    assert_eq!(cart.cd_expansion_base(), 0x40_0000);
    let mut slot = disc.slot();
    disc.save(&mut slot).unwrap();
    let before = tests::digest(&mut cart);
    assert!(cart.load(&mut slot).is_err());
    let mut tools = disc.cd_file_tools().unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let used = disc.save_cd_file(&mut bytes, &mut tools).unwrap();
    let mut target_tools = cart.cd_file_tools().unwrap();
    assert!(
        cart.load_cd_file(&bytes[..used], &mut target_tools)
            .is_err()
    );
    assert_eq!(before, tests::digest(&mut cart));
}

fn exclusive_cuts(t: DomainTimebase, end: Time, trace: &Trace) -> Vec<Time> {
    let mut cuts = vec![end];
    for edge in 1..=128 {
        cuts.push(Time::md(edge));
        cuts.push(cd(edge));
    }
    for (_, e) in &trace.0 {
        for edge in [e.at.edge.saturating_sub(1), e.at.edge, e.at.edge + 1] {
            cuts.push(Time { edge, ..e.at });
        }
    }
    for e in &trace.1 {
        if let top_bus::Event::Cycle {
            request,
            grant,
            effect,
            end,
            ..
        } = *e
        {
            for edge in [request, grant, effect, end] {
                for near in [edge.saturating_sub(1), edge, edge + 1] {
                    cuts.push(cd(near));
                }
            }
        }
    }
    cuts.retain(|&c| t.is_live(c) && t.cmp(c, Time::md(0)).is_gt() && !t.cmp(c, end).is_gt());
    cuts.sort_by(|&a, &b| t.cmp(a, b));
    cuts.dedup_by(|a, b| t.cmp(*a, *b).is_eq());
    cuts
}

fn restore_file(source: &mut System<MdCd>, mut fresh: System<MdCd>) -> System<MdCd> {
    let mut tools = fresh.cd_file_tools().unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let used = source.save_cd_file(&mut bytes, &mut tools).unwrap();
    fresh.load_cd_file(&bytes[..used], &mut tools).unwrap();
    assert_eq!(tests::digest(source), tests::digest(&mut fresh));
    fresh
}

fn cached_digest(
    s: &mut System<MdCd>,
    tools: &mut (top_state::Scratch<CdMachine>, top_state::HashCache),
) -> crate::StateHash {
    s.state_hash(&mut tools.0, &mut tools.1).unwrap()
}

#[test]
fn t8_exclusive_cuts_play_exact_output_trace_and_restoration() {
    // Every bus request/grant/effect/end and its neighboring edges from the
    // exact authored run becomes an exclusive cut, on both oscillator grids.
    for (pal, phase) in [(false, 0), (true, 777_777)] {
        let board = tmss_board(pal);
        for workload in 0..4 {
            let bios = match workload {
                0 => handshake(board),
                1 => firmware(&map_code(), 0xffff, board),
                _ => firmware(&vector_code(), 0xffff, board),
            };
            let make = |id| {
                let mut s = build(bios.clone(), board, phase, workload == 3, id);
                if workload == 0 {
                    s.submit_soft_reset(Time::md(100_001)).unwrap();
                }
                s
            };
            let end = Time::md(if workload == 0 { 125_000 } else { 20_000 });
            let mut probe = make(1);
            let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
            reference.steps = NonZeroU32::MIN;
            let (mut whole_video, mut whole_audio) = (Picture::default(), Audio::default());
            assert_eq!(
                probe.run_cd_with_sinks(
                    &mut reference,
                    end,
                    &mut probe.slot(),
                    &mut whole_video,
                    &mut whole_audio
                ),
                RunOutcome::Reached(end)
            );
            let t = DomainTimebase::with_drive(
                probe.machine.sys.config.epoch,
                probe.machine.sys.config.drive,
            );
            let cuts = exclusive_cuts(t, end, &reference.obs);
            let (mut play, mut exact) = (make(2), make(3));
            let mut play_hash = play.hash_tools();
            let (mut play_slot, mut exact_slot) = (play.slot(), exact.slot());
            let mut fast_trace = Inspect::trace(Trace::default(), TableKind::Fast);
            let mut exact_trace = Inspect::trace(Trace::default(), TableKind::Exact);
            exact_trace.steps = NonZeroU32::MIN;
            let (mut video, mut audio, mut ev, mut ea) = (
                Picture::default(),
                Audio::default(),
                Picture::default(),
                Audio::default(),
            );
            for (i, cut) in cuts.into_iter().enumerate() {
                assert_eq!(
                    play.run_cd_with_sinks(&mut Play, cut, &mut play_slot, &mut video, &mut audio),
                    RunOutcome::Reached(cut)
                );
                assert_eq!(
                    exact.run_cd_with_sinks(
                        &mut exact_trace,
                        cut,
                        &mut exact_slot,
                        &mut ev,
                        &mut ea
                    ),
                    RunOutcome::Reached(cut)
                );
                if i % 97 == 0 {
                    let before = cached_digest(&mut play, &mut play_hash);
                    play = restore_file(&mut play, make(10));
                    play_hash = play.hash_tools();
                    play_slot = play.slot();
                    assert_eq!(cached_digest(&mut play, &mut play_hash), before);
                }
            }
            let mut observed = make(20);
            assert_eq!(
                observed.run_until(&mut fast_trace, end, &mut observed.slot()),
                RunOutcome::Reached(end)
            );
            assert_eq!(
                fast_trace.obs, exact_trace.obs,
                "per-resource effects and Sub grant phases"
            );
            assert_eq!(ev, whole_video, "pal={pal} workload={workload}");
            assert_eq!(ea, whole_audio, "pal={pal} workload={workload}");
            assert_eq!(video, whole_video, "pal={pal} workload={workload}");
            assert_eq!(audio, whole_audio, "pal={pal} workload={workload}");
            let (offset, expected) =
                [(6, 0xbeef), (12, 0xcafe), (12, 0xffff), (12, 0xffff)][workload];
            assert_eq!(wram_u16(&play, offset), expected);
            assert_eq!(wram_u16(&probe, offset), expected);
            assert_eq!(wram_u16(&exact, offset), expected);
        }
    }
}

/// The line slices and the serial path save equal states, so that a movie
/// recorded on one of them matches its anchors on the other.
#[test]
fn slices_and_serial_steps_save_equal_states() {
    let board = Board::EARLY_NTSC;
    let mut code = Vec::new();
    move_b_imm(&mut code, 2, 0xa1_2003); // Word RAM to the Sub, which never reads it
    code.extend_from_slice(&[0x60, 0xfe]); // fetch the boot ROM from now on
    let make = |id| {
        let mut s = build(firmware(&code, 0xffff, board), board, 0, false, id);
        let c = &mut s.machine.sys.expansion.island.c;
        c.gate.released = true;
        c.gate.requested = false;
        for (at, word) in [(0, 7u16), (2, 0xfff0), (4, 0), (6, 0x100), (0x100, 0x60fe)] {
            assert!(c.ram.write(at, &word.to_be_bytes()));
        }
        s
    };
    let (mut play, mut exact) = (make(1), make(2));
    let (mut play_tools, mut exact_tools) = (play.hash_tools(), exact.hash_tools());
    let mut serial = Inspect::trace(crate::Silent, TableKind::Exact);
    serial.steps = NonZeroU32::MIN;
    let sum = |md: &MdScalars| {
        let mut hash = top_state::Xxh64::new(0);
        md.put(&mut hash);
        hash.finish()
    };
    let view = |s: &System<MdCd>| s.machine.sys.expansion.island.c.lines.word_mode;
    let (mut stale_view, mut boot_rom, mut different) = (0, 0, Vec::new());
    for cut in (1..=160).map(|i| Time::md(i * 1_021)) {
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut serial, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        stale_view += u32::from(view(&play) != view(&exact));
        let mut md = play.machine.sys.md.seed();
        let before = sum(&md);
        md.settle_cd_boot_rom(Boot::Disc);
        boot_rom += u32::from(sum(&md) != before);
        if cached_digest(&mut play, &mut play_tools) != cached_digest(&mut exact, &mut exact_tools)
        {
            different.push(cut);
        }
    }
    assert!(stale_view > 0, "no cut held a stale Word RAM view");
    assert!(boot_rom > 0, "no cut fell in a boot ROM read");
    assert!(different.is_empty(), "states differ at {different:?}");
    // The saved form continues on the slices exactly as the live machine does.
    let mut restored = restore_file(&mut play, make(3));
    let end = Time::md(200_000);
    for s in [&mut play, &mut restored] {
        assert_eq!(
            s.run_until(&mut Play, end, &mut s.slot()),
            RunOutcome::Reached(end)
        );
    }
    assert_eq!(tests::digest(&mut play), tests::digest(&mut restored));
}

#[test]
fn mode2_z80_bridge_and_vdp_dma_keep_original_master_and_base() {
    let board = Board::EARLY_NTSC;
    let mut z80 = Vec::new();
    // Select BIOS, PRG and Word RAM through the ordinary Z80 bank latch.
    for (bank, source, destination, count) in [
        (0u16, 0x8100u16, 0x0100u16, 4),
        (0, 0x8070, 0x0104, 4),
        (4, 0x8100, 0x0108, 2),
        (0x40, 0x8100, 0x010a, 2),
    ] {
        z80.extend_from_slice(&[0x21, 0x00, 0x60]); // LD HL,$6000
        for bit in 0..9 {
            z80.extend_from_slice(&[0x36, u8::from(bank >> bit & 1 != 0)]);
        }
        for i in 0..count {
            let [sl, sh] = (source + i).to_le_bytes();
            let [dl, dh] = (destination + i).to_le_bytes();
            z80.extend_from_slice(&[0x3a, sl, sh, 0x32, dl, dh]);
        }
    }
    z80.extend_from_slice(&[0x3e, 0x5a, 0x32, 0x0c, 0x01, 0x76]);
    let mut code = Vec::new();
    move_w_imm(&mut code, 0xabcd, 0xa1_2006);
    move_w_imm(&mut code, 0xcafe, 0x02_0100);
    move_w_imm(&mut code, 0xbeef, 0x20_0100);
    move_w_imm(&mut code, 0x100, 0xa1_1100);
    move_w_imm(&mut code, 0x100, 0xa1_1200);
    code.extend_from_slice(&[0x08, 0x39, 0x00, 0x00, 0x00, 0xa1, 0x11, 0x00, 0x66, 0xf6]);
    for (i, &byte) in z80.iter().enumerate() {
        move_b_imm(&mut code, byte, 0xa0_0000 + u32::try_from(i).unwrap());
    }
    move_w_imm(&mut code, 0, 0xa1_1200);
    move_w_imm(&mut code, 0, 0xa1_1100);
    move_w_imm(&mut code, 0x100, 0xa1_1200);
    // DMA BIOS signature to VRAM 0, vector to $10, Word RAM to $20.
    for word in [
        0x8114, 0x8f02, 0x9302, 0x9400, 0x9580, 0x9600, 0x9700, 0x4000, 0x0080, 0x9302, 0x9400,
        0x9538, 0x9600, 0x9700, 0x4010, 0x0080, 0x9302, 0x9400, 0x9580, 0x9600, 0x9710, 0x4020,
        0x0080,
    ] {
        move_w_imm(&mut code, word, 0xc0_0004);
    }
    for (address, offset) in [(0, 0), (0x10, 4), (0x20, 8)] {
        move_w_imm(&mut code, address, 0xc0_0004);
        move_w_imm(&mut code, 0, 0xc0_0004);
        move_l(&mut code, 0xc0_0000, 0xff_0000 + offset);
    }
    move_w_imm(&mut code, 0x4242, 0xff_000c);
    code.extend_from_slice(&[0x60, 0xfe]);
    let mut s = build(firmware(&code, 0xffff, board), board, 0, false, 1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    assert_eq!(
        s.run_until(&mut trace, Time::md(200_000), &mut s.slot()),
        RunOutcome::Reached(Time::md(200_000))
    );
    assert_eq!(
        &s.sound_ram()[0x100..0x10d],
        &[
            b'S', b'E', b'G', b'A', 0xff, 0xff, 0xab, 0xcd, 0xca, 0xfe, 0xbe, 0xef, 0x5a
        ]
    );
    assert_eq!(wram_u32(&s, 0), u32::from_be_bytes(*b"SEGA"));
    assert_eq!(wram_u32(&s, 4), 0xffff_abcd);
    assert_eq!(
        wram_u32(&s, 8),
        0x0000_beef,
        "Word RAM DMA's one-word latch"
    );
    assert_eq!(wram_u16(&s, 12), 0x4242);
    for master in [1, 2] {
        for address in [0x70, 0x20_0100] {
            assert!(
                trace.obs.0.iter().any(
                    |(_, e)| e.source == top_bus::SourceId::Master(master) && e.addr == address
                ),
                "master={master} addr={address:x}"
            );
        }
    }
}

fn stamp_main_read(boot: Boot, id: u64) -> (System<MdCd>, u64, u64) {
    let board = Board::EARLY_NTSC;
    let address = boot.base() + 0x20_1000;
    let mut code = vec![0x30, 0x39]; // MOVE.W Word RAM,D0; BRA.S *
    code.extend_from_slice(&address.to_be_bytes());
    code.extend_from_slice(&[0x60, 0xfe]);
    let bios = firmware(&code, 0xffff, board);
    let mut config = mode1_config(board, bios, 0, false);
    config.word.refresh_busy = 0;
    let mut s = match boot {
        Boot::Cartridge => System::power_on_mode1(
            config,
            Image::from_raw(rom_with_code(&code).into_boxed_slice()),
            Box::default(),
            &[],
            None,
            NonZeroU64::new(id).unwrap(),
        ),
        Boot::Disc => System::power_on_mode2(
            Mode2Config {
                board,
                options: config.options,
                bios: config.bios,
                phase: 0,
                drive_phase: 0,
                strict: false,
                word: config.word,
            },
            Box::default(),
            NonZeroU64::new(id).unwrap(),
        ),
    }
    .unwrap();
    s.machine
        .sys
        .expansion
        .island
        .c
        .gate
        .word
        .command(Port::Sub, 4); // 1M, Main bank 0
    assert!(s.machine.sys.expansion.island.c.word.set16(0x2000, 0xcafe));
    let mut slot = s.slot();
    for tick in 1..2000 {
        assert_eq!(
            s.run_until(&mut Play, Time::md(tick), &mut slot),
            RunOutcome::Reached(Time::md(tick))
        );
        let crossing = s.machine.sys.expansion.link.crossings[0];
        if crossing.address != address {
            continue;
        }
        let effect = crossing.cycle.pending_effect().unwrap();
        let edge = crossing.select + 1;
        let b = &mut s.machine.sys;
        let time = DomainTimebase::with_drive(b.config.epoch, b.config.drive);
        let release = time.align_up(&graphics::OSCILLATOR, Time::md(effect));
        assert!(time.cmp(Time::md(tick), cd(edge)).is_lt());
        assert!(edge < release);
        // The Main read retains its granted 1M view. Return to Sub-owned 2M
        // while it is outstanding, then start a beat inside that read's hold.
        // This exercises the comparison contention model (`crates/top-mcd/src/graphics.rs` G8/G9,
        // U-0021); it makes no new claim about hardware mode-switch timing.
        b.expansion.island.c.gate.word.command(Port::Main, 2);
        b.expansion.island.c.gate.word.command(Port::Sub, 0);
        for (i, value) in [0u16, 0x800, 0, 0x400, 0, 1, 1, 0xc00]
            .into_iter()
            .enumerate()
        {
            let offset = 0x58 + 2 * u32::try_from(i).unwrap();
            b.expansion
                .island
                .c
                .gate
                .graphics
                .register(
                    offset,
                    &CycleReq {
                        master: sub::SUB,
                        addr: 0xff_8000 + offset,
                        kind: top_bus::CycleKind::Write,
                        size: top_bus::Size::Word,
                        data: u32::from(value),
                        ..CycleReq::default()
                    },
                    edge,
                    true,
                    false,
                )
                .unwrap();
        }
        return (s, edge, release);
    }
    panic!("Main never posted the 1M Word RAM read");
}

#[test]
fn stamp_waits_for_a_mode2_main_1m_read_and_strict_reports_contention() {
    let mut mode1_timing = None;
    for boot in [Boot::Cartridge, Boot::Disc] {
        for strict in [false, true] {
            for table in [TableKind::Fast, TableKind::Exact] {
                let (mut s, edge, release) = stamp_main_read(boot, 1);
                s.machine.sys.config.strict = strict;
                let mut trace = Inspect::trace(Trace::default(), table);
                trace.steps = NonZeroU32::MIN;
                let end = cd(release + 13);
                let outcome = s.run_until(&mut trace, end, &mut s.slot());
                if strict {
                    assert_eq!(
                        outcome,
                        RunOutcome::UnknownHardware {
                            cut: cd(edge),
                            evidence: Unknown::WordRam.evidence(),
                        }
                    );
                } else {
                    assert_eq!(outcome, RunOutcome::Reached(end));
                    let first = trace
                        .obs
                        .0
                        .iter()
                        .map(|(_, e)| e)
                        .find(|e| {
                            e.source == top_bus::SourceId::Master(graphics::MASTER)
                                && e.class == top_bus::Class::Sample
                        })
                        .unwrap();
                    assert_eq!(first.at, cd(release + 12), "stamp waited for Main's read");
                    assert!(
                        trace
                            .obs
                            .0
                            .iter()
                            .any(|(_, e)| e.source == top_bus::SourceId::Master(0)
                                && e.addr == boot.base() + 0x20_1000
                                && e.sampled == 0xcafe)
                    );
                    let timing = (edge, release, first.at);
                    if let Some(expected) = mode1_timing {
                        assert_eq!(timing, expected);
                    } else {
                        mode1_timing = Some(timing);
                    }
                }
            }
        }
    }
}
