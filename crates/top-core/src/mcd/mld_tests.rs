// SPDX-License-Identifier: MPL-2.0
//! C1 test harness. Authored bus program and optional owner-supplied BIOS.
#[path = "../../tests/support/mld_bios.rs"]
mod corpus;

use super::mode1_tests::{
    move_b, move_b_imm, move_l_imm, move_w, move_w_imm, rom_with_code, wram_u16,
};
use super::*;
use crate::{Inspect, Play, RunOutcome, Silent};
use alloc::{vec, vec::Vec};
use corpus::owner_bios;
use top_bus::{CycleKind, Size};
mod transport;

fn config(bios: CdBios, region: CdRegion) -> Mode2Config {
    Mode2Config {
        board: Board {
            overseas: region == CdRegion::Usa,
            ..Board::EARLY_NTSC
        },
        options: MdOptions::default(),
        bios,
        phase: 0,
        drive_phase: 0,
        strict: false,
        word: WordRamProfile::default(),
    }
}

fn authored() -> Mode2Config {
    let mut sub = Vec::new();
    move_b_imm(&mut sub, 5, 0xff_8003); // 1M view, where the normal alias decodes.
    move_b_imm(&mut sub, 0xa5, 0x0d_fe49);
    move_b_imm(&mut sub, 0x42, 0xfd_fe49);
    move_w(&mut sub, 0xfd_fe48, 0xff_8020);
    move_w(&mut sub, 0x0d_fe48, 0xff_8022);
    move_b(&mut sub, 0xfd_fe8c, 0xff_8024);
    for _ in 0..11 {
        move_b(&mut sub, 0xfd_fe8d, 0xff_8027);
    }
    move_b_imm(&mut sub, 0x6a, 0xff_8029);
    sub.extend_from_slice(&[0x60, 0xfe]);

    let mut main = Vec::new();
    move_l_imm(&mut main, 0x0007_fff0, 0x02_0000);
    move_l_imm(&mut main, 0x80, 0x02_0004);
    for (index, pair) in sub.chunks_exact(2).enumerate() {
        move_w_imm(
            &mut main,
            u16::from_be_bytes([pair[0], pair[1]]),
            0x02_0080 + u32::try_from(index).unwrap() * 2,
        );
    }
    move_b_imm(&mut main, 1, 0xa1_2001);
    // Wait for the Sub program to publish results.
    main.extend_from_slice(&[0x0c, 0x39, 0x00, 0x6a, 0x00, 0xa1, 0x20, 0x29, 0x66, 0xf6]);
    for offset in [0, 2, 6] {
        move_w(&mut main, 0xa1_2020 + offset, 0xff_0000 + offset);
    }
    main.extend_from_slice(&[0x60, 0xfe]);

    let mut bytes = rom_with_code(&main);
    bytes.resize(CD_BIOS_LEN, 0);
    let bios = CdBios::new(
        bytes.into_boxed_slice(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    config(bios, CdRegion::Usa)
}

#[test]
fn authored_sub_program_isolates_pac_from_word_ram_in_play_and_exact() {
    for board in [CdBoard::MegaCd, CdBoard::SegaPac] {
        for exact in [false, true] {
            let mut s =
                System::power_on_mode2(authored(), Box::default(), NonZeroU64::MIN).unwrap();
            // The authored firmware is intentionally ineligible for retail
            // construction. Inject only the bridge for the synthetic bus test.
            s.machine.sys.config.board = board;
            s.machine.sys.expansion.island.c.pac =
                (board == CdBoard::SegaPac).then(Bridge::default);
            let cut = Time::md(100_000);
            let mut slot = s.slot();
            let result = if exact {
                s.run_until(
                    &mut Inspect::trace(Silent, TableKind::Exact),
                    cut,
                    &mut slot,
                )
            } else {
                // Short cuts force both inline and deferred effects.
                for edge in (31..cut.edge).step_by(421) {
                    let at = Time::md(edge);
                    assert_eq!(
                        s.run_until(&mut Play, at, &mut slot),
                        RunOutcome::Reached(at)
                    );
                }
                s.run_until(&mut Play, cut, &mut slot)
            };
            assert_eq!(result, RunOutcome::Reached(cut));
            assert_eq!(wram_u16(&s, 0), 0x42);
            assert_eq!(
                wram_u16(&s, 2),
                if board == CdBoard::SegaPac {
                    0xa5
                } else {
                    0x42
                }
            );
            if board == CdBoard::SegaPac {
                assert_eq!(wram_u16(&s, 6), 2);
            }
        }
    }
}

fn write_pac_main(m: &mut CdMachine, addr: u32, size: Size, data: u32) {
    let req = CycleReq {
        addr,
        size,
        data,
        kind: CycleKind::Write,
        ..CycleReq::default()
    };
    let mut cycle = Transaction::posted(req);
    assert!(cycle.grant(
        0,
        Timing {
            grant: 0,
            effect: Some(8),
            end: Some(8),
            sample: top_bus::SampleAt::None
        },
        4
    ));
    m.split_port()
        .1
        .main_effect::<true>(
            Crossing {
                cycle,
                address: addr,
                ..Crossing::idle()
            },
            0,
            false,
        )
        .unwrap();
}

fn bridge_access(m: &mut CdMachine, addr: u32, kind: CycleKind, data: u32) -> u16 {
    m.expansion.island.c.pac.as_mut().unwrap().access(
        &CycleReq {
            addr,
            kind,
            data,
            size: Size::Byte,
            ..CycleReq::default()
        },
        0,
    )
}

#[test]
fn main_gate_reset_matches_the_latches_without_a_write_sequence() {
    let mut s = System::power_on_mode2(authored(), Box::default(), NonZeroU64::MIN).unwrap();
    let m = &mut s.machine.sys;
    for (case, mode, control, addr, data) in [
        ("switch latch clear", 0xff02, 2, 0xa1_2001, 0),
        ("write protection below FF", 0xfe00, 2, 0xa1_2001, 0),
        ("PRG bank nonzero", 0xff40, 2, 0xa1_2001, 0),
        ("run set", 0xff00, 3, 0xa1_2001, 0),
        ("bus request clear", 0xff00, 0, 0xa1_2001, 0),
        ("incoming run set", 0xff00, 2, 0xa1_2001, 1),
        ("incoming request set", 0xff00, 2, 0xa1_2001, 2),
        ("upper strobe only", 0xff00, 2, 0xa1_2000, 0),
    ] {
        m.expansion.island.c.gate = Gate::POWER;
        m.expansion.island.c.pac = Some(Bridge::default());
        bridge_access(m, 0xfd_fe49, CycleKind::Write, 0x42);
        write_pac_main(m, 0xa1_2001, Size::Byte, control);
        write_pac_main(m, 0xa1_2002, Size::Word, mode);
        write_pac_main(m, addr, Size::Byte, data);
        assert!(m.expansion.island.c.cdd.deadline().is_none(), "{case}");
        assert_eq!(
            bridge_access(m, 0xfd_fe49, CycleKind::Read, 0),
            0x42,
            "{case}"
        );
    }

    m.expansion.island.c.gate = Gate::POWER;
    m.expansion.island.c.pac = Some(Bridge::default());
    bridge_access(m, 0xfd_fe59, CycleKind::Write, 0x20);
    bridge_access(m, 0xfd_fe49, CycleKind::Write, 0x42);
    write_pac_main(m, 0xa1_2002, Size::Word, 0xff00);
    // Bit 1 high leaves the switch latch set, even after the sequence breaks.
    write_pac_main(m, 0xa1_2003, Size::Byte, 2);
    write_pac_main(m, 0xa1_2001, Size::Byte, 0);
    assert!(m.expansion.island.c.gate.requested && !m.expansion.island.c.gate.released);
    assert!(m.expansion.island.c.cdd.deadline().is_some());
    assert_eq!(bridge_access(m, 0xfd_fe49, CycleKind::Read, 0), 0);
    assert_eq!(bridge_access(m, 0xfd_fe59, CycleKind::Read, 0), 0x20);
}

#[test]
fn full_main_gate_reset_sequence_also_resets_pac_gate_latches() {
    let mut s = System::power_on_mode2(authored(), Box::default(), NonZeroU64::MIN).unwrap();
    let m = &mut s.machine.sys;
    m.expansion.island.c.pac = Some(Bridge::default());
    let write = CycleReq {
        kind: CycleKind::Write,
        size: Size::Word,
        data: 4,
        ..CycleReq::default()
    };
    m.expansion
        .island
        .c
        .gate
        .register(Port::Sub, 0x32, &write, 0)
        .unwrap();
    m.expansion
        .island
        .c
        .gate
        .register(Port::Sub, 0x30, &write, 0)
        .unwrap();
    write_pac_main(m, 0xa1_2000, Size::Byte, 1);
    let read = CycleReq {
        kind: CycleKind::Read,
        ..CycleReq::default()
    };
    assert_eq!(
        m.expansion
            .island
            .c
            .gate
            .register(Port::Sub, 0x32, &read, 0),
        Ok(4)
    );
    assert!(m.expansion.island.c.gate.ifl2 && m.expansion.island.c.gate.deadline().is_some());

    m.expansion.island.c.diagnostics.enable(true);
    bridge_access(m, 0xfd_fe49, CycleKind::Write, 0x42);
    write_pac_main(m, 0xa1_2002, Size::Word, 0xff00);
    for data in [3, 2, 0] {
        write_pac_main(m, 0xa1_2001, Size::Byte, data);
    }
    assert_eq!(
        m.expansion
            .island
            .c
            .gate
            .register(Port::Sub, 0x32, &read, 0),
        Ok(0)
    );
    assert!(!m.expansion.island.c.gate.ifl2 && m.expansion.island.c.gate.deadline().is_none());
    assert!(m.expansion.island.c.gate.requested && !m.expansion.island.c.gate.released);
    assert!(m.expansion.island.c.cdd.deadline().is_some());
    assert_eq!(bridge_access(m, 0xfd_fe49, CycleKind::Read, 0), 0);
    let mut reset_levels = [false; 2];
    m.expansion.island.c.diagnostics.drain(&mut |event| {
        if let crate::DiagnosticEvent::SubCpu {
            reset,
            busreq: true,
            ..
        } = event
        {
            reset_levels[usize::from(reset)] = true;
        }
    });
    assert_eq!(reset_levels, [true; 2]);
}

#[test]
fn pac_state_schema() {
    assert_eq!(top_state::file::layout::<Bridge>(), 0x61f0_4fb7_0078_f3ac);
}

#[test]
fn pac_rejects_candidate_and_pal_and_keeps_staged_state_in_all_forms() {
    let candidate = System::power_on_sega_pac(authored(), Box::default(), NonZeroU64::MIN);
    assert!(matches!(candidate, Err(CdLoadError::IncompatibleBiosBoard)));

    let row = crate::SegaPacBios::Usa104;
    let Some(bios) = owner_bios(row) else { return };
    let config = config(bios, row.region());
    let mut pal = config.clone();
    pal.board.pal = true;
    assert!(System::power_on_sega_pac(pal, Box::default(), NonZeroU64::MIN).is_err());
    let mut japan = config.clone();
    japan.board.overseas = false;
    assert!(matches!(
        System::power_on_sega_pac(japan, Box::default(), NonZeroU64::MIN),
        Err(CdLoadError::BiosRegionMismatch { .. })
    ));
    assert!(matches!(
        System::power_on_mode2(config.clone(), Box::default(), NonZeroU64::MIN),
        Err(CdLoadError::IncompatibleBiosBoard)
    ));
    let mut system = System::power_on_sega_pac(config, Box::default(), NonZeroU64::MIN).unwrap();
    assert_eq!(system.cd_board(), CdBoard::SegaPac);
    assert_eq!(system.cd_profile(), Some(mld::PROFILE));
    assert!(!system.cd_tray_open());
    let transfer = |system: &mut System<MdCd>, addr, kind, data| {
        system
            .machine
            .sys
            .expansion
            .island
            .c
            .pac
            .as_mut()
            .unwrap()
            .access(
                &CycleReq {
                    addr,
                    kind,
                    data,
                    size: Size::Byte,
                    ..CycleReq::default()
                },
                0,
            )
    };
    transfer(&mut system, 0xfd_fe8d, CycleKind::Write, 0x55);
    transfer(&mut system, 0xfd_fe41, CycleKind::Write, 0x41);
    transfer(&mut system, 0xfd_fe49, CycleKind::Write, 0x42);
    assert_eq!(transfer(&mut system, 0xfd_fe8d, CycleKind::Read, 0), 0x55);
    let mut slot = system.slot();
    let mut scratch = system.state_scratch();
    let mut positional = vec![0; system.cd_positional_len()];
    let mut tools = system.cd_file_tools().unwrap();
    let mut file = vec![0; tools.size_bound()];
    system.save(&mut slot).unwrap();
    system.encode_cd(&mut positional, &mut scratch).unwrap();
    let size = system.save_cd_file(&mut file, &mut tools).unwrap();
    for form in 0..3 {
        system
            .machine
            .sys
            .expansion
            .island
            .c
            .pac
            .as_mut()
            .unwrap()
            .gate_reset();
        match form {
            0 => system.load(&mut slot).unwrap(),
            1 => system.decode_cd(&positional, &mut scratch).unwrap(),
            _ => {
                system.load_cd_file(&file[..size], &mut tools).unwrap();
            }
        }
        assert_eq!(transfer(&mut system, 0xfd_fe49, CycleKind::Read, 0), 0x42);
        for _ in 0..4 {
            assert_eq!(transfer(&mut system, 0xfd_fe8d, CycleKind::Read, 0), 0x55);
        }
        assert_eq!(transfer(&mut system, 0xfd_fe8d, CycleKind::Read, 0), 0x80);
        transfer(&mut system, 0xfd_fe41, CycleKind::Write, 0x81);
        for _ in 0..9 {
            assert_eq!(transfer(&mut system, 0xfd_fe8d, CycleKind::Read, 0), 0x80);
        }
        assert_eq!(transfer(&mut system, 0xfd_fe8d, CycleKind::Read, 0), 2);
    }
}
