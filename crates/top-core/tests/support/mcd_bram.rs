// SPDX-License-Identifier: MPL-2.0
//! `crates/top-mcd/src/bram.rs` B1–B5/B7. Authored firmware; high lane is single-source GPGX.
extern crate std;
use super::mode1_tests::{
    Trace, mode1_config, move_b, move_b_imm, move_l_imm, move_w, move_w_imm, rom_with_code,
};
use super::*;
use crate::{Inspect, Play, RunOutcome};
use alloc::{vec, vec::Vec};
use top_bus::{CycleKind, CycleReq, Size};

pub(super) fn build(sub: &[u8], disc: bool, strict: bool, id: u64) -> System<MdCd> {
    build_with_main(sub, disc, strict, id, &[])
}
fn build_with_main(sub: &[u8], disc: bool, strict: bool, id: u64, extra: &[u8]) -> System<MdCd> {
    let mut main = Vec::new();
    if !extra.is_empty() {
        // A front-panel restart must not upload into a running Sub's PRG window.
        main.extend_from_slice(&[0x4a, 0x39, 0x00, 0xff, 0x00, 0x02]); // TST.B cold flag
        main.extend_from_slice(&[0x66, 0x00, 0, 0]); // BNE.W warm
        move_b_imm(&mut main, 0, 0xa1_2001);
    }
    let base = if disc { 0x02_0000 } else { 0x42_0000 };
    move_l_imm(&mut main, 0x0007_fff0, base);
    move_l_imm(&mut main, 0x100, base + 4);
    for (i, pair) in sub.chunks_exact(2).enumerate() {
        move_w_imm(
            &mut main,
            u16::from_be_bytes([pair[0], pair[1]]),
            base + 0x100 + u32::try_from(i).unwrap() * 2,
        );
    }
    move_b_imm(&mut main, 1, 0xa1_2001);
    main.extend_from_slice(extra);
    if !extra.is_empty() {
        move_b_imm(&mut main, 1, 0xff_0002);
        let displacement = i16::try_from(main.len() - 8).unwrap();
        main[8..10].copy_from_slice(&displacement.to_be_bytes());
        main.extend_from_slice(&[0x52, 0x39, 0x00, 0xff, 0x00, 0x04]); // ADDQ.B #1,boot count
    }
    main.extend_from_slice(&[0x4e, 0x72, 0x27, 0]);
    let board = Board::EARLY_NTSC;
    let mut firmware = rom_with_code(if disc { &main } else { &[0x60, 0xfe] });
    firmware.resize(CD_BIOS_LEN, 0);
    firmware[0x70..0x72].copy_from_slice(&[0xff, 0xff]);
    let bios = CdBios::new(
        firmware.into(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    if disc {
        System::power_on_mode2(
            Mode2Config {
                board,
                options: MdOptions::default(),
                bios,
                phase: 0,
                drive_phase: 0,
                strict,
                word: WordRamProfile::default(),
            },
            Box::default(),
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    } else {
        System::power_on_mode1(
            mode1_config(board, bios, 0, strict),
            Image::from_raw(rom_with_code(&main).into()),
            Box::default(),
            &[],
            None,
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    }
}
fn run(s: &mut System<MdCd>, target: Time) {
    assert_eq!(
        s.run_until(&mut Play, target, &mut s.slot()),
        RunOutcome::Reached(target)
    );
}
fn stop(code: &mut Vec<u8>) {
    code.extend_from_slice(&[0x4e, 0x72, 0x27, 0]);
}

#[test]
fn b1_authored_sub_aliases_and_complete_store_decode_both_boot_modes() {
    let mut code = Vec::new();
    for alias in 0..4u32 {
        for (i, index) in [0, 1, 127, 4095, 8191].into_iter().enumerate() {
            move_b_imm(
                &mut code,
                u8::try_from(alias * 16 + u32::try_from(i).unwrap() + 1).unwrap(),
                0xfe_0001 + alias * 0x4000 + index * 2,
            );
            for read_alias in 0..4u32 {
                move_b(
                    &mut code,
                    0xfe_0001 + read_alias * 0x4000 + index * 2,
                    0x1000 + alias * 32 + u32::try_from(i).unwrap() * 4 + read_alias,
                );
            }
        }
    }
    stop(&mut code);
    for disc in [false, true] {
        let mut s = build(&code, disc, false, 1);
        run(&mut s, Time::md(500_000));
        for alias in 0..4usize {
            for i in 0..5usize {
                for read_alias in 0..4usize {
                    assert_eq!(
                        s.machine.sys.expansion.island.c.ram.bytes()
                            [0x1000 + alias * 32 + i * 4 + read_alias],
                        u8::try_from(alias * 16 + i + 1).unwrap()
                    );
                }
            }
        }
        // Exhaust the mask independently, including A20–A23 aliases.
        for index in 0..8192u32 {
            let byte = index.to_le_bytes()[0];
            let req = CycleReq {
                addr: 0x1e_0001 + index * 2,
                data: byte.into(),
                kind: CycleKind::Write,
                size: Size::Byte,
                ..CycleReq::default()
            };
            bram::access(
                &mut s.machine.sys.expansion.island.c.bram,
                &mut s.machine.sys.expansion.island.c.bram_generation,
                &req,
                false,
            )
            .unwrap();
            for alias in 0..4 {
                let read = CycleReq {
                    addr: 0xfe_0001 + alias * 0x4000 + index * 2,
                    kind: CycleKind::Read,
                    ..req
                };
                assert_eq!(
                    bram::access(
                        &mut s.machine.sys.expansion.island.c.bram,
                        &mut s.machine.sys.expansion.island.c.bram_generation,
                        &read,
                        false
                    )
                    .unwrap(),
                    0xff00 | u16::from(byte)
                );
            }
        }
    }
}

#[test]
fn b2_b3_authored_lanes_word_and_longword() {
    let mut code = Vec::new();
    move_b_imm(&mut code, 0x12, 0xfe_0001);
    move_b_imm(&mut code, 0x99, 0xfe_0000);
    move_w(&mut code, 0xfe_0000, 0x1000);
    move_w_imm(&mut code, 0xab34, 0xfe_0000);
    move_w(&mut code, 0xfe_0000, 0x1002);
    move_l_imm(&mut code, 0xab56_cd78, 0xfe_0000);
    move_b(&mut code, 0xfe_0000, 0x1004);
    move_w(&mut code, 0xfe_0000, 0x1006);
    move_w(&mut code, 0xfe_0002, 0x1008);
    stop(&mut code);
    let mut s = build(&code, true, false, 1);
    run(&mut s, Time::md(30_000));
    assert_eq!(&s.export_cd_bram()[..2], &[0x56, 0x78]);
    assert_eq!(
        &s.machine.sys.expansion.island.c.ram.bytes()[0x1000..0x100a],
        &[0xff, 0x12, 0xff, 0x34, 0xff, 0, 0xff, 0x56, 0xff, 0x78]
    );
}

#[test]
fn b3_strict_high_lane_reads_stop_before_effect_and_replay() {
    for word in [false, true] {
        let mut code = Vec::new();
        move_w_imm(&mut code, 0xab42, 0xfe_0000); // strict writes never stop
        if word {
            move_w(&mut code, 0xfe_0000, 0x1000);
        } else {
            move_b(&mut code, 0xfe_0000, 0x1000);
        }
        stop(&mut code);
        let mut s = build(&code, true, true, 1);
        let target = Time::md(20_000);
        let outcome = s.run_until(&mut Play, target, &mut s.slot());
        assert!(
            matches!(outcome, RunOutcome::UnknownHardware { evidence, .. } if evidence.contains("U-0223")),
            "{outcome:?}"
        );
        assert_eq!(s.export_cd_bram()[0], 0x42);
        assert_eq!(s.machine.sys.expansion.island.c.ram.bytes()[0x1000], 0);
        let before = tests::digest(&mut s);
        let mut saved = s.slot();
        s.save(&mut saved).unwrap();
        let mut restored = build(&code, true, true, 2);
        restored.load(&mut saved).unwrap();
        assert_eq!(
            restored.run_until(&mut Play, target, &mut restored.slot()),
            outcome
        );
        assert_eq!(tests::digest(&mut restored), before);
    }
    let mut code = Vec::new();
    move_b(&mut code, 0xfe_0001, 0x1000);
    stop(&mut code);
    run(&mut build(&code, true, true, 1), Time::md(20_000));
}

#[test]
fn b4_raw_round_trip_blank_and_invalid_length_transactional() {
    let mut code = Vec::new();
    move_b(&mut code, 0xfe_3fff, 0x1000);
    stop(&mut code);
    let mut fresh = build(&code, true, false, 1);
    assert!(fresh.export_cd_bram().iter().all(|&b| b == 0));
    let mut image = vec![0; CD_BRAM_LEN];
    image[8191] = 0xa5;
    let identity = fresh.configuration_fingerprint();
    fresh.import_cd_bram(&image).unwrap();
    assert_eq!(fresh.configuration_fingerprint(), identity);
    for len in [0, 8191, 8193] {
        assert_eq!(
            fresh.import_cd_bram(&vec![0xff; len]),
            Err(crate::EditError::Rejected(CdBramError { actual: len }))
        );
        assert_eq!(fresh.export_cd_bram(), image);
    }
    let mut other = build(&code, false, false, 2);
    other.import_cd_bram(fresh.export_cd_bram()).unwrap();
    run(&mut other, Time::md(20_000));
    assert_eq!(
        other.machine.sys.expansion.island.c.ram.bytes()[0x1000],
        0xa5
    );
}

#[test]
fn b5_all_reset_paths_preserve_internal_store() {
    for disc in [false, true] {
        let mut sub = Vec::new();
        move_b(&mut sub, 0xfe_1235, 0x1800);
        move_b_imm(&mut sub, 0, 0xff_8001); // real RES0 bus cycle
        move_b(&mut sub, 0xfe_1235, 0x1801);
        stop(&mut sub);
        let mut main = Vec::new();
        move_b_imm(&mut main, 0, 0xa1_2001); // real Main SRES assertion
        move_b_imm(&mut main, 1, 0xa1_2001); // release/reset-vector reload
        move_w_imm(&mut main, 0xff00, 0xa1_2002);
        for value in [3, 2, 0] {
            // forced gate-reset sequence
            move_b_imm(&mut main, value, 0xa1_2001);
        }
        move_w_imm(&mut main, 0, 0xa1_2002); // remove the sequence's PRG write protection
        move_b_imm(&mut main, 1, 0xa1_2001);
        let mut s = build_with_main(&sub, disc, false, 1, &main);
        let image: Vec<_> = (0..CD_BRAM_LEN)
            .map(|i| i.to_le_bytes()[0].wrapping_add(1))
            .collect();
        s.import_cd_bram(&image).unwrap();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        trace.steps = NonZeroU32::MIN;
        let end = Time::md(100_000);
        assert_eq!(
            s.run_until(&mut trace, end, &mut s.slot()),
            RunOutcome::Reached(end)
        );
        assert_eq!(s.export_cd_bram(), image);
        assert_eq!(
            &s.machine.sys.expansion.island.c.ram.bytes()[0x1800..0x1802],
            &[image[0x91a]; 2]
        );
        for (addr, data) in [
            (0xa1_2001, 0),
            (0xa1_2001, 1),
            (0xa1_2001, 3),
            (0xa1_2001, 2),
            (0xa1_2002, 0xff00),
            (0xff_8001, 0),
        ] {
            assert!(
                trace
                    .obs
                    .0
                    .iter()
                    .any(|(_, e)| e.class == top_bus::Class::Change
                        && e.addr == addr
                        && e.written == data),
                "missing reset bus effect {addr:x}={data:x}"
            );
        }
        assert_eq!(s.work_ram()[4], 1);
        s.submit_soft_reset(s.cut()).unwrap();
        let end = Time::md(200_000);
        assert_eq!(
            s.run_until(&mut trace, end, &mut s.slot()),
            RunOutcome::Reached(end)
        );
        assert_eq!(s.export_cd_bram(), image);
        assert_eq!(
            s.work_ram()[4],
            2,
            "Main restarted through the real reset vectors"
        );
    }
}

#[test]
fn b7_exclusive_grant_effect_cuts_and_file_restore_match_global_exact() {
    let mut code = Vec::new();
    move_b_imm(&mut code, 0xa5, 0xfe_0001);
    stop(&mut code);
    let make = |id| build(&code, true, false, id);
    let mut probe = make(1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    let end = Time::md(20_000);
    assert_eq!(
        probe.run_until(&mut trace, end, &mut probe.slot()),
        RunOutcome::Reached(end)
    );
    let mut cuts = Vec::new();
    for event in &trace.obs.1 {
        if let top_bus::Event::Cycle {
            addr: 0xfe_0001,
            grant,
            effect,
            ..
        } = *event
        {
            assert_eq!(effect - grant, 16); // ordinary four-clock Sub cycle
            for edge in [grant, grant + 1, effect - 1, effect, effect + 1] {
                cuts.push(cd(edge));
            }
        }
    }
    assert!(!cuts.is_empty());
    cuts.push(end);
    let (mut play, mut exact) = (make(2), make(3));
    let mut reference = Inspect::trace(crate::Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    for cut in cuts {
        run(&mut play, cut);
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(tests::digest(&mut play), tests::digest(&mut exact));
        let mut file_tools = play.cd_file_tools().unwrap();
        let mut bytes = vec![0; file_tools.size_bound()];
        let len = play.save_cd_file(&mut bytes, &mut file_tools).unwrap();
        let mut restored = make(4);
        restored
            .load_cd_file(&bytes[..len], &mut file_tools)
            .unwrap();
        assert_eq!(tests::digest(&mut restored), tests::digest(&mut play));
        play = restored;
    }
}
