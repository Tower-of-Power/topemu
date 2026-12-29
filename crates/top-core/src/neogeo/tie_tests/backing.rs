// SPDX-License-Identifier: MPL-2.0
//! Plant real bus receipts and compare retained fragments with returned data.

use super::*;
use crate::neogeo::{
    BoardVariant, CabinetBoot, CardBoot, CartRamProfile, LinkProfile, NeoGeoDebugMemory as Store,
    ProtectionKind, tests::observe_cycles,
};
use top_bus::observe::{EvidenceBacking, EvidenceRecord, PhysicalSpan, ProducerId};

fn physical(store: Store, slot: u8, start: u64, len: u64) -> EvidenceBacking {
    EvidenceBacking::Physical(PhysicalSpan {
        store: store.cycle_store(slot).unwrap(),
        start,
        end: start + len,
    })
}

fn parked(cart: Cartridge) -> System<NeoGeo> {
    let mut sys = System::neogeo_boot(
        Board::Mvs,
        firmware(Board::Mvs),
        Some(cart),
        NonZeroU64::MIN,
    )
    .unwrap();
    arm(&mut sys);
    sys
}

fn cycle(
    sys: &mut System<NeoGeo>,
    master: u8,
    kind: CycleKind,
    addr: u32,
    size: Size,
    data: u32,
) -> EvidenceRecord {
    let board = sys.neogeo_board();
    let step = tick(board);
    let edge = (sys.cut().edge.div_ceil(step) + 1) * step;
    plant(sys, req(board, master, kind, addr, size, data, edge));
    let rows = observe_cycles(sys, edge + 1);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = rows[0];
    assert_eq!(row.logical, u64::from(addr));
    assert_eq!(row.part.event.at, at(board, edge));
    assert_eq!(row.part.event.producer, ProducerId(u16::from(master)));
    assert_eq!(row.size, size);
    let [lo, hi, ..] = retire(sys, master).to_le_bytes();
    assert_eq!(
        row.data,
        if size == Size::Word {
            u32::from(u16::from_le_bytes([hi, lo]))
        } else {
            u32::from(lo)
        }
    );
    row
}

fn read(sys: &mut System<NeoGeo>, addr: u32) -> EvidenceRecord {
    cycle(sys, MAIN, CycleKind::Read, addr, Size::Word, 0)
}

fn write(sys: &mut System<NeoGeo>, addr: u32, value: u32) -> EvidenceBacking {
    cycle(sys, MAIN, CycleKind::Write, addr, Size::Word, value).backing
}

#[test]
fn vectors_mirrors_plain_banks_and_partial_program_words() {
    let mut p = vec![0x31; 0x20_0003];
    p[0x10_0000..0x10_0002].copy_from_slice(&[0x41, 0x42]);
    p[0x20_0000..].copy_from_slice(&[0x51, 0x52, 0x53]);
    let mut sys = parked(Cartridge {
        p: p.into(),
        ..Cartridge::default()
    });
    assert_eq!(
        read(&mut sys, 0x7e).backing,
        physical(Store::Bios, 0, 0x7e, 2)
    );
    assert_eq!(
        read(&mut sys, 0xce_0100).backing,
        physical(Store::Bios, 0, 0x100, 2)
    );
    cycle(&mut sys, MAIN, CycleKind::Write, 0x3a_0013, Size::Byte, 0);
    for addr in [0, 0x7e, 0x80, 0x0f_fffe] {
        let row = read(&mut sys, addr);
        assert_eq!(row.backing, physical(Store::Program, 0, u64::from(addr), 2));
        assert_eq!(row.data, 0x3131);
    }
    assert_eq!(
        write(&mut sys, 0x1e_0120, 0xabcd),
        physical(Store::Work, 0, 0x120, 2)
    );
    let mirror = read(&mut sys, 0x10_0120);
    assert_eq!(mirror.backing, physical(Store::Work, 0, 0x120, 2));
    assert_eq!(mirror.data, 0xcdab);
    assert_eq!(write(&mut sys, 0x80, 0x1234), EvidenceBacking::IgnoredWrite);
    let before = read(&mut sys, 0x20_0000);
    assert_eq!(before.backing, physical(Store::Program, 0, 0x10_0000, 2));
    assert_eq!(before.data, 0x4241);
    assert_eq!(write(&mut sys, 0x2f_fff0, 1), EvidenceBacking::Unbacked);
    let after = read(&mut sys, 0x20_0000);
    assert_eq!(after.backing, physical(Store::Program, 0, 0x20_0000, 2));
    assert_eq!(after.data, 0x5251);
    let edge = 32 * tick(Board::Mvs);
    plant(
        &mut sys,
        req(
            Board::Mvs,
            MAIN,
            CycleKind::Read,
            0x20_0002,
            Size::Word,
            0,
            edge,
        ),
    );
    let rows = observe_cycles(&mut sys, edge + 1);
    assert_eq!(retire(&mut sys, MAIN), 0x5300);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].part.event, rows[1].part.event);
    assert_eq!(rows[0].backing, physical(Store::Program, 0, 0x20_0002, 1));
    assert_eq!(
        (rows[1].part.byte, rows[1].backing),
        (1, EvidenceBacking::Unbacked)
    );
}

#[test]
fn sma_fallback_pvc_and_cart_ram_use_the_selected_store() {
    let mut p = vec![0; 0x40_0000];
    p[0x20_0000] = 0x20;
    p[0x30_0000] = 0x30;
    let mut sys = parked(Cartridge {
        p: p.into(),
        protection: ProtectionKind::SmaKof99,
        ..Cartridge::default()
    });
    for (addr, value, base) in [(0x2f_fff0, 0x4000, 0x20_0000), (0x2f_fff4, 2, 0x30_0000)] {
        assert_eq!(write(&mut sys, addr, value), EvidenceBacking::Unbacked);
        let row = read(&mut sys, 0x20_0000);
        assert_eq!(row.backing, physical(Store::Program, 0, base, 2));
        assert_eq!(u64::from(row.data), base >> 16);
        assert_eq!(sys.neogeo_debug_banks_protection().p_bank_base as u64, base);
    }
    for addr in [0x2f_e446, 0x2f_fff8] {
        assert_eq!(read(&mut sys, addr).backing, EvidenceBacking::Unbacked);
    }
    let snap = sys.neogeo_debug_banks_protection();
    assert_eq!(sys.neogeo_debug_main_byte(0x2f_fff8), None);
    assert_eq!(sys.neogeo_debug_banks_protection(), snap);
    assert_eq!(read(&mut sys, 0x2f_fff8).data, 0x8a46);

    let mut p = vec![0; 0x20_0000];
    p[0x12_3410] = 0x93;
    let mut pvc = parked(Cartridge {
        p: p.into(),
        protection: ProtectionKind::Pvc,
        ..Cartridge::default()
    });
    assert_eq!(
        write(&mut pvc, 0x2f_fff2, 0x0234),
        physical(Store::PvcRam, 0, 0x1ff2, 2)
    );
    assert_eq!(
        read(&mut pvc, 0x2f_fff2).backing,
        physical(Store::PvcRam, 0, 0x1ff2, 2)
    );
    let row = read(&mut pvc, 0x20_0010);
    assert_eq!(row.backing, physical(Store::Program, 0, 0x12_3410, 2));
    assert_eq!(row.data, 0x93);

    let mut ram = parked(Cartridge {
        cart_ram: CartRamProfile::Ram8KVlinerIo,
        ..Cartridge::default()
    });
    assert_eq!(
        write(&mut ram, 0x20_0002, 0x4567),
        physical(Store::CartRam, 0, 2, 2)
    );
    let row = read(&mut ram, 0x20_0002);
    assert_eq!(row.backing, physical(Store::CartRam, 0, 2, 2));
    assert_eq!(row.data, 0x6745);
    assert_eq!(read(&mut ram, 0x28_0000).backing, EvidenceBacking::Unbacked);
}

#[test]
fn devices_never_claim_program_bytes() {
    for (kind, addr) in [
        (ProtectionKind::Kof98Overlay, 0x100),
        (ProtectionKind::ProCt0, 0x20_0000),
        (ProtectionKind::MslugxSerial, 0x2f_ffe8),
        (ProtectionKind::None, 0x20_0000),
    ] {
        let link = if kind == ProtectionKind::None {
            LinkProfile::Linkable
        } else {
            LinkProfile::None
        };
        let mut sys = parked(Cartridge {
            p: vec![0x55; 0x20_0000].into(),
            protection: kind,
            link,
            ..Cartridge::default()
        });
        if kind == ProtectionKind::Kof98Overlay {
            assert_eq!(read(&mut sys, addr).data, 0x5555);
            write(&mut sys, 0x20_aaaa, 0x90);
        }
        if kind == ProtectionKind::MslugxSerial {
            write(&mut sys, 0x2f_ffe2, 1);
        }
        assert_eq!(read(&mut sys, addr).backing, EvidenceBacking::Unbacked);
        let before = sys.neogeo_debug_system();
        assert_eq!(sys.neogeo_debug_system(), before);
    }
}

#[test]
fn z80_port_reads_select_wrapped_m1_offsets_while_q5_is_clear() {
    let mut m1 = vec![0; 0x3_0000];
    for (i, byte) in m1.iter_mut().enumerate() {
        *byte = (i >> 11).to_le_bytes()[0];
    }
    let mut sys = parked(Cartridge {
        m1: m1.into(),
        ..Cartridge::default()
    });
    let sound = |sys: &mut System<NeoGeo>, kind, addr, data| {
        cycle(sys, SOUND, kind, addr, Size::Byte, data)
    };
    for (port, addr, size) in [
        (8, 0xf000, 0x800),
        (9, 0xe000, 0x1000),
        (10, 0xc000, 0x2000),
        (11, 0x8000, 0x4000),
    ] {
        let before = sound(&mut sys, CycleKind::Read, addr, 0);
        assert_eq!(before.backing, physical(Store::M1, 0, u64::from(addr), 1));
        assert_eq!(
            sound(&mut sys, CycleKind::IoRead, 0xff00 | port, 0).backing,
            EvidenceBacking::Unbacked
        );
        let expected = 0x1_0000 - size;
        let row = sound(&mut sys, CycleKind::Fetch, addr, 0);
        assert_eq!(row.backing, physical(Store::M1, 0, expected, 1));
        assert_eq!(u64::from(row.data), expected >> 11);
    }
    sound(&mut sys, CycleKind::IoWrite, 0x0108, 1);
    assert_eq!(
        sys.neogeo_debug_banks_protection().z80_banks,
        [127, 63, 31, 15]
    );
    assert_eq!(
        sound(&mut sys, CycleKind::Read, 0xf7ff, 0).backing,
        physical(Store::M1, 0, 0xffff, 1)
    );
    for addr in [0xf800, 0xffff] {
        let offset = u64::from(addr - 0xf800);
        assert_eq!(
            sound(&mut sys, CycleKind::Write, addr, 0x73).backing,
            physical(Store::SoundRam, 0, offset, 1)
        );
        let row = sound(&mut sys, CycleKind::Read, addr, 0);
        assert_eq!(row.backing, physical(Store::SoundRam, 0, offset, 1));
        assert_eq!(row.data, 0x73);
    }
}

#[test]
fn coincident_q5_keeps_sm1_and_slot_switch_cancels_the_sound_strobe() {
    let board = Board::Mvs;
    let variant = BoardVariant::Mv2F;
    let cart = |tag| {
        Some(Cartridge {
            p: vec![tag; 0x1000].into(),
            m1: vec![tag; 0x8000].into(),
            ..Cartridge::default()
        })
    };
    let mut sys = NeoGeo::boot_slots(
        variant,
        firmware(board),
        &[cart(0x11), cart(0x22)],
        &CabinetBoot::for_variant(variant),
        &CardBoot::default(),
        &[],
        NonZeroU64::MIN,
    )
    .unwrap();
    arm(&mut sys);
    let t = tick(board);
    plant(
        &mut sys,
        req(board, MAIN, CycleKind::Write, 0x3a_001b, Size::Byte, 0, t),
    );
    plant(
        &mut sys,
        req(board, SOUND, CycleKind::Fetch, 0, Size::Byte, 0, t),
    );
    let rows = observe_cycles(&mut sys, t + 1);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].backing, physical(Store::BoardSm1, 0, 0, 1));
    assert_eq!(rows[1].data, retire(&mut sys, SOUND));
    retire(&mut sys, MAIN);
    assert_eq!(
        cycle(&mut sys, SOUND, CycleKind::Read, 0, Size::Byte, 0).data,
        0x11
    );
    cycle(&mut sys, MAIN, CycleKind::Write, 0x3a_000b, Size::Byte, 0);
    let edge = t * 8;
    plant(
        &mut sys,
        req(
            board,
            MAIN,
            CycleKind::Write,
            0x38_0021,
            Size::Byte,
            1,
            edge,
        ),
    );
    plant(
        &mut sys,
        req(board, SOUND, CycleKind::Fetch, 0, Size::Byte, 0, edge),
    );
    let rows = observe_cycles(&mut sys, edge + 1);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].logical, 0x38_0021);
    retire(&mut sys, MAIN);
    // The restarted CPU can already have a new grant. Let it fetch normally.
    plant(
        &mut sys,
        req(
            board,
            MAIN,
            CycleKind::Read,
            0x80,
            Size::Word,
            0,
            edge + 2 * t,
        ),
    );
    let rows = observe_cycles(&mut sys, edge + 2 * t + 1);
    let first = rows
        .iter()
        .find(|row| row.part.event.producer == ProducerId(1))
        .unwrap();
    assert_eq!(first.backing, physical(Store::M1, 1, 0, 1));
    assert_eq!(first.data, 0x22);
    assert!(
        rows.iter()
            .any(|r| r.backing == physical(Store::Program, 1, 0x80, 2))
    );
    retire(&mut sys, MAIN);
    plant(
        &mut sys,
        req(
            board,
            MAIN,
            CycleKind::Write,
            0x3a_000b,
            Size::Byte,
            0,
            edge + 3 * t,
        ),
    );
    let _ = observe_cycles(&mut sys, edge + 3 * t + 1);
    assert!(!sys.neogeo_debug_banks_protection().z80_source_cartridge);
    assert_eq!(sys.neogeo_debug_sound_byte(0), 0x3e);
}

#[test]
fn cabinet_writes_and_banked_board_ram_report_only_accepted_bytes() {
    for board in BOARDS {
        let mut sys = boot(board);
        arm(&mut sys);
        let port = |sys: &mut System<NeoGeo>, addr| {
            cycle(sys, MAIN, CycleKind::Write, addr, Size::Byte, 0).backing
        };
        assert_eq!(port(&mut sys, 0x38_007f), EvidenceBacking::IgnoredWrite);
        let output = if board == Board::Mvs {
            EvidenceBacking::Unbacked
        } else {
            EvidenceBacking::IgnoredWrite
        };
        assert_eq!(port(&mut sys, 0x38_0061), output);
        assert_eq!(
            write(&mut sys, 0xd0_0004, 0xabcd),
            EvidenceBacking::IgnoredWrite
        );
        port(&mut sys, 0x3a_001d);
        let backup = if board == Board::Mvs {
            physical(Store::Backup, 0, 4, 2)
        } else {
            EvidenceBacking::IgnoredWrite
        };
        assert_eq!(write(&mut sys, 0xd0_0004, 0xabcd), backup);
        assert_eq!(
            write(&mut sys, 0x40_0004, 0x1234),
            physical(Store::Palette, 0, 4, 2)
        );
        port(&mut sys, 0x3a_000f);
        assert_eq!(
            write(&mut sys, 0x40_0004, 0x5678),
            physical(Store::Palette, 0, 0x2004, 2)
        );
        assert_eq!(read(&mut sys, 0x40_0004).data, 0x7856);
    }
    assert_eq!(Store::M1.cycle_store(6), None);
}

#[test]
fn card_and_open_bus_words_split_at_the_driven_lane() {
    use top_bus::observe::EvidenceKind;
    let board = Board::Mvs;
    let mut sys = boot(board);
    arm(&mut sys);
    tamper(&mut sys, |m| m.controls.card.set_inserted(true));
    for addr in [0x3a_0017, 0x3a_0019] {
        cycle(&mut sys, MAIN, CycleKind::Write, addr, Size::Byte, 0);
    }
    let mut split = |n, kind, addr| {
        let edge = n * tick(board);
        plant(
            &mut sys,
            req(board, MAIN, kind, addr, Size::Word, 0xabcd, edge),
        );
        let rows = observe_cycles(&mut sys, edge + 1);
        retire(&mut sys, MAIN);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].part.event, rows[1].part.event);
        assert_eq!((rows[0].part.byte, rows[1].part.byte), (0, 1));
        rows
    };
    let written = split(8_u64, CycleKind::Write, 0x80_0004);
    assert_eq!(written[0].backing, EvidenceBacking::IgnoredWrite);
    assert_eq!(written[1].backing, physical(Store::Card, 0, 2, 1));
    let sampled = split(10, CycleKind::Read, 0x80_0004);
    assert_eq!(sampled[0].backing, EvidenceBacking::Unbacked);
    assert_eq!(sampled[1].backing, written[1].backing);
    assert_eq!(sampled[1].data, 0xcd);
    let inputs = split(12, CycleKind::Read, 0x34_0000);
    assert!(matches!(
        inputs[0].kind,
        EvidenceKind::Cycle {
            status: CycleStatus::Ok,
            ..
        }
    ));
    assert!(matches!(
        inputs[1].kind,
        EvidenceKind::Cycle {
            status: CycleStatus::OpenBus,
            ..
        }
    ));
}
