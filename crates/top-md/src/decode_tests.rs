// SPDX-License-Identifier: MPL-2.0
use top_bus::{CycleKind, CycleReq, Size};
use top_state::{Pod, Put, StateError};

use crate::decode::{
    Bus, Map, Master, Masters, Route, Target, bus_word, byte_value, byte_value_for, lower,
    pbc_sound, selects_vdp, sound_data_port, upper, vdp_port,
};

const MASTERS: Masters = Masters { main: 4, sound: 7 };
const OTHER_MASTER: u8 = 9;

struct StackBuf<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl<const N: usize> Put for StackBuf<N> {
    fn put(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        self.bytes[self.len..end].copy_from_slice(bytes);
        self.len = end;
    }
}

fn base_map() -> Map {
    Map {
        bank: 0,
        sound_accessible: false,
        tmss: false,
        internal_boot: false,
        unlocked: false,
    }
}

fn make_req(master: u8, kind: CycleKind, addr: u32, size: Size, data: u32) -> CycleReq {
    CycleReq {
        master,
        kind,
        addr,
        size,
        data,
        ..CycleReq::default()
    }
}

fn route(map: &Map, master: u8, kind: CycleKind, addr: u32, size: Size) -> Route {
    map.route(&make_req(master, kind, addr, size, 0), MASTERS)
}

#[test]
fn main_24bit_mask_and_regions() {
    let map = base_map();

    let masked = route(&map, MASTERS.main, CycleKind::Read, 0x01e0_0001, Size::Byte);
    assert_eq!(masked.address, 0xe0_0001);
    assert_eq!(masked.target, Target::WorkRam);
    assert_eq!(masked.buses, Bus::Main.bit());
    assert!(masked.uses_bus(Bus::Main));
    assert!(!masked.uses_bus(Bus::Sound));

    for (addr, expected) in [
        (0x00_0000, Target::Cartridge),
        (0x3f_ffff, Target::Cartridge),
        (0x40_0000, Target::Float),
        (0x7f_ffff, Target::Float),
        (0x80_0000, Target::Open),
        (0x9f_ffff, Target::Open),
        (0xa1_0000, Target::Version),
        (0xa1_0001, Target::Version),
        (0xa1_0002, Target::Io),
        (0xa1_001f, Target::Io),
        (0xa1_0020, Target::Float),
        (0xa1_00ff, Target::Float),
        (0xa1_0100, Target::Open),
        (0xa1_0fff, Target::Open),
        (0xa1_1000, Target::MemoryMode),
        (0xa1_10ff, Target::MemoryMode),
        (0xa1_1100, Target::BusRequest),
        (0xa1_11ff, Target::BusRequest),
        (0xa1_1200, Target::Reset),
        (0xa1_12ff, Target::Reset),
        (0xa1_1300, Target::Float),
        (0xa1_13ff, Target::Float),
        (0xa1_1400, Target::Open),
        (0xa1_1fff, Target::Open),
        (0xa1_2000, Target::Float),
        (0xa1_20ff, Target::Float),
        (0xa1_2100, Target::Open),
        (0xa1_2fff, Target::Open),
        (0xa1_3000, Target::Float),
        (0xa1_30ff, Target::Float),
        (0xa1_3100, Target::Open),
        (0xa1_3fff, Target::Open),
        (0xa1_4004, Target::Open),
        (0xa1_4fff, Target::Open),
        (0xa1_5000, Target::Open),
        (0xbf_ffff, Target::Open),
        (0xe0_0000, Target::WorkRam),
        (0xff_ffff, Target::WorkRam),
    ] {
        let got = route(&map, MASTERS.main, CycleKind::Read, addr, Size::Word);
        assert_eq!(got.target, expected, "addr={addr:#x}");
        assert_eq!(got.address, addr);
        assert_eq!(got.buses, Bus::Main.bit());
    }

    let pin = route(&map, MASTERS.main, CycleKind::Pin, 0x01a1_1100, Size::Byte);
    assert_eq!(pin.target, Target::ResetPin);
    assert_eq!(pin.address, 0xa1_1100);
    assert_eq!(pin.buses, 0);

    let iack = route(&map, MASTERS.main, CycleKind::Iack, 0x01ff_fff3, Size::Byte);
    assert_eq!(iack.target, Target::Autovector);
    assert_eq!(iack.address, 0xff_fff3);
    assert_eq!(iack.buses, Bus::Main.bit());
}

#[test]
fn tmss_overlay_signature_and_boot_select_gating() {
    let mut map = base_map();

    assert_eq!(
        route(&map, MASTERS.main, CycleKind::Read, 0x00_0000, Size::Word).target,
        Target::Cartridge
    );
    map.internal_boot = true;
    assert_eq!(
        route(&map, MASTERS.main, CycleKind::Read, 0x00_0000, Size::Word).target,
        Target::TmssRom
    );
    assert_eq!(
        route(&map, MASTERS.main, CycleKind::Read, 0x3f_fffe, Size::Word).target,
        Target::TmssRom
    );

    // TMSS disabled: signature and boot-select remain open.
    for addr in [0xa1_4000, 0xa1_4002, 0xa1_4100, 0xa1_4101] {
        assert_eq!(
            route(&map, MASTERS.main, CycleKind::Write, addr, Size::Word).target,
            Target::Open
        );
    }

    map.tmss = true;
    for addr in [0xa1_4000, 0xa1_4002] {
        assert_eq!(
            route(&map, MASTERS.main, CycleKind::Write, addr, Size::Word).target,
            Target::Signature
        );
        assert_eq!(
            route(&map, MASTERS.main, CycleKind::Write, addr, Size::Byte).target,
            Target::Open
        );
        assert_eq!(
            route(&map, MASTERS.main, CycleKind::Write, addr + 1, Size::Byte).target,
            Target::Open
        );
        assert_eq!(
            route(&map, MASTERS.main, CycleKind::Write, addr, Size::Long).target,
            Target::Open
        );
    }

    assert_eq!(
        route(&map, MASTERS.main, CycleKind::Write, 0xa1_4100, Size::Word).target,
        Target::BootSelect
    );
    assert_eq!(
        route(&map, MASTERS.main, CycleKind::Write, 0xa1_4101, Size::Byte).target,
        Target::BootSelect
    );
    assert_eq!(
        route(&map, MASTERS.main, CycleKind::Write, 0xa1_4100, Size::Byte).target,
        Target::Open
    );
}

#[test]
fn vdp_sparse_mask_and_subdecode() {
    let mut map = base_map();
    assert_eq!(
        route(&map, MASTERS.main, CycleKind::Read, 0xc0_0000, Size::Word).target,
        Target::Open
    );

    map.unlocked = true;
    for base in [0xc0_0000, 0xc8_0000, 0xd0_0000, 0xd8_0000] {
        for hi in [0x0000, 0x0100, 0x7f00, 0xff00] {
            let addr = base | hi;
            assert!(selects_vdp(addr), "expected valid VDP mirror {addr:#x}");
            assert_eq!(
                route(&map, MASTERS.main, CycleKind::Read, addr, Size::Word).target,
                Target::VdpData
            );
        }
    }

    for invalid in [
        0xc0_0020, 0xc0_0040, 0xc0_0080, 0xc1_0000, 0xc4_0000, 0xdf_0000,
    ] {
        assert!(!selects_vdp(invalid), "expected invalid VDP {invalid:#x}");
        assert_eq!(
            route(&map, MASTERS.main, CycleKind::Read, invalid, Size::Word).target,
            Target::Open
        );
    }

    for offset in 0u32..32 {
        let addr = 0xc0_0000 | offset;
        let read_byte = make_req(MASTERS.main, CycleKind::Read, addr, Size::Byte, 0);
        let write_byte = make_req(MASTERS.main, CycleKind::Write, addr, Size::Byte, 0);
        let write_word = make_req(MASTERS.main, CycleKind::Write, addr, Size::Word, 0);
        let (expected_read, expected_byte, expected_word) = match offset {
            0..=3 => (Target::VdpData, Target::VdpData, Target::VdpData),
            4..=7 => (Target::VdpStatus, Target::VdpStatus, Target::VdpStatus),
            8..=15 => (Target::VdpCounter, Target::Open, Target::Open),
            16..=23 => (
                Target::Open,
                if offset & 1 != 0 {
                    Target::Psg
                } else {
                    Target::Float
                },
                Target::Psg,
            ),
            _ => (Target::Float, Target::VdpDebug, Target::VdpDebug),
        };
        assert_eq!(vdp_port(&read_byte, addr), expected_read, "read {addr:#x}");
        assert_eq!(vdp_port(&write_byte, addr), expected_byte, "wb {addr:#x}");
        assert_eq!(vdp_port(&write_word, addr), expected_word, "ww {addr:#x}");
    }
}

#[test]
fn lanes_bus_word_and_master_classification() {
    assert_eq!(MASTERS.classify(4), Master::Main);
    assert_eq!(MASTERS.classify(7), Master::Sound);
    assert_eq!(MASTERS.classify(OTHER_MASTER), Master::Other);
    assert_eq!(MASTERS.classify(0), Master::Other);

    let even_byte = make_req(
        MASTERS.main,
        CycleKind::Write,
        0x00,
        Size::Byte,
        0x1234_56ab,
    );
    let odd_byte = make_req(
        MASTERS.main,
        CycleKind::Write,
        0x01,
        Size::Byte,
        0x1234_56ab,
    );
    let word = make_req(
        MASTERS.main,
        CycleKind::Write,
        0x00,
        Size::Word,
        0x1234_56ab,
    );
    let long = make_req(
        MASTERS.main,
        CycleKind::Write,
        0x00,
        Size::Long,
        0x1234_56ab,
    );

    assert!(upper(&even_byte, 0x00));
    assert!(!lower(&even_byte, 0x00));
    assert!(!upper(&odd_byte, 0x01));
    assert!(lower(&odd_byte, 0x01));
    assert!(upper(&word, 0x01));
    assert!(lower(&word, 0x00));
    assert!(upper(&long, 0x01));
    assert!(lower(&long, 0x00));

    assert_eq!(bus_word(&even_byte), 0xabab);
    assert_eq!(bus_word(&odd_byte), 0xabab);
    assert_eq!(bus_word(&word), 0x56ab);
    assert_eq!(bus_word(&long), 0x56ab);

    let sound_word = make_req(
        MASTERS.sound,
        CycleKind::Write,
        0x00,
        Size::Word,
        0x1234_56ab,
    );
    let other_word = make_req(
        OTHER_MASTER,
        CycleKind::Write,
        0x00,
        Size::Word,
        0x1234_56ab,
    );

    assert_eq!(byte_value(&even_byte, MASTERS), 0xab);
    assert_eq!(byte_value(&odd_byte, MASTERS), 0xab);
    assert_eq!(byte_value(&word, MASTERS), 0x56);
    assert_eq!(byte_value(&long, MASTERS), 0x56);
    assert_eq!(byte_value(&sound_word, MASTERS), 0xab);
    assert_eq!(byte_value(&other_word, MASTERS), 0xab);

    assert_eq!(byte_value_for(&word, Master::Main), 0x56);
    assert_eq!(byte_value_for(&word, Master::Sound), 0xab);
    assert_eq!(byte_value_for(&word, Master::Other), 0xab);
    assert_eq!(byte_value_for(&even_byte, Master::Main), 0xab);
}

#[test]
fn z80_aperture_from_main_bus() {
    let mut map = base_map();

    for addr in [0xa0_0000, 0xa0_4000, 0xa0_7fff, 0xa0_ffff] {
        let denied = route(&map, MASTERS.main, CycleKind::Read, addr, Size::Byte);
        assert_eq!(denied.target, Target::Float);
        assert_eq!(denied.address, addr);
        assert_eq!(denied.buses, Bus::Main.bit());
    }

    map.sound_accessible = true;
    for (addr, expected_off, expected_target) in [
        (0xa0_0000, 0x0000, Target::SoundRam),
        (0xa0_3fff, 0x3fff, Target::SoundRam),
        (0xa0_4000, 0x4000, Target::Ym),
        (0xa0_5fff, 0x5fff, Target::Ym),
        (0xa0_6000, 0x6000, Target::Bank),
        (0xa0_60ff, 0x60ff, Target::Bank),
        (0xa0_6100, 0x6100, Target::SoundFloat),
        (0xa0_7eff, 0x7eff, Target::SoundFloat),
        (0xa0_7f00, 0x7f00, Target::Open),
        (0xa0_7fff, 0x7fff, Target::Open),
        (0xa0_8000, 0x0000, Target::SoundRam),
        (0xa0_c000, 0x4000, Target::Ym),
        (0xa0_ff00, 0x7f00, Target::Open),
    ] {
        let got = route(&map, MASTERS.main, CycleKind::Read, addr, Size::Byte);
        assert_eq!(got.address, expected_off, "addr={addr:#x}");
        assert_eq!(got.target, expected_target, "addr={addr:#x}");
        assert_eq!(got.buses, Bus::Sound.bit());
    }

    assert!(sound_data_port(0xa0_0000));
    assert!(sound_data_port(0xa0_5fff));
    assert!(sound_data_port(0xa0_8001));
    assert!(!sound_data_port(0xa0_6000));
    assert!(!sound_data_port(0xa0_7f00));
}

#[test]
fn z80_local_vdp_window_and_io() {
    let mut map = base_map();
    map.unlocked = true;

    for kind in [CycleKind::IoRead, CycleKind::IoWrite, CycleKind::Iack] {
        let got = route(&map, MASTERS.sound, kind, 0x00be, Size::Byte);
        assert_eq!(got.target, Target::SoundFloat);
        assert_eq!(got.address, 0x00be);
        assert_eq!(got.buses, Bus::Sound.bit());
    }

    for (addr, expected) in [
        (0x0000, Target::SoundRam),
        (0x3fff, Target::SoundRam),
        (0x4000, Target::Ym),
        (0x5fff, Target::Ym),
        (0x6000, Target::Bank),
        (0x60ff, Target::Bank),
        (0x6100, Target::SoundFloat),
        (0x7eff, Target::SoundFloat),
        (0x7f20, Target::SoundFloat),
        (0x7fff, Target::SoundFloat),
    ] {
        let got = route(&map, MASTERS.sound, CycleKind::Read, addr, Size::Byte);
        assert_eq!(got.target, expected, "addr={addr:#x}");
        assert_eq!(got.address, addr);
        assert_eq!(got.buses, Bus::Sound.bit());
    }

    let both = Bus::Main.bit() | Bus::Sound.bit();
    let vdp_r = route(&map, MASTERS.sound, CycleKind::Read, 0x7f04, Size::Byte);
    assert_eq!(vdp_r.target, Target::VdpStatus);
    assert_eq!(vdp_r.address, 0xc0_0004);
    assert_eq!(vdp_r.buses, both);

    for addr in 0x7f10..=0x7f17 {
        let r = route(&map, MASTERS.sound, CycleKind::Read, addr, Size::Byte);
        assert_eq!(r.target, Target::SoundFloat);
        assert_eq!(r.address, 0xc0_0000 | (addr & 0x1f));
        assert_eq!(r.buses, both);

        let w = route(&map, MASTERS.sound, CycleKind::Write, addr, Size::Byte);
        let expected_w = if addr & 1 != 0 {
            Target::Psg
        } else {
            Target::Float
        };
        assert_eq!(w.target, expected_w);
        assert_eq!(w.buses, both);
    }
}

#[test]
fn z80_bank_sweep_and_special_rules() {
    let mut map = base_map();
    map.unlocked = true;
    let both = Bus::Main.bit() | Bus::Sound.bit();

    for bank in 0u16..512 {
        map.bank = bank;
        let base = u32::from(bank) << 15;
        let expected_r = match base {
            0..=0x3f_ffff => Target::Cartridge,
            0x40_0000..=0x7f_ffff => Target::Float,
            0xa1_0000..=0xa1_0001 => Target::Version,
            0xc0_0000..=0xdf_ffff if selects_vdp(base) => Target::VdpData,
            0xe0_0000..=0xff_ffff => Target::SoundFloat,
            _ => Target::Open,
        };
        let r = route(&map, MASTERS.sound, CycleKind::Read, 0x8000, Size::Byte);
        assert_eq!(r.address, base, "bank={bank}");
        assert_eq!(r.buses, both, "bank={bank}");
        assert_eq!(r.target, expected_r, "bank={bank}");
    }

    map.bank = 0x1c0; // $E00000 Work RAM.
    let w = route(&map, MASTERS.sound, CycleKind::Write, 0x8042, Size::Byte);
    assert_eq!(w.address, 0xe0_0042);
    assert_eq!(w.target, Target::WorkRam);
    assert_eq!(w.buses, both);

    map.bank = 0x140; // $A00000 loopback.
    map.sound_accessible = true;
    let loopback = route(&map, MASTERS.sound, CycleKind::Write, 0x8000, Size::Byte);
    assert_eq!(loopback.address, 0xa0_0000);
    assert_eq!(loopback.target, Target::Open);
    assert_eq!(loopback.buses, both);
}

#[test]
fn pbc_io_sweep_and_memory_decode() {
    for hi in [0x00u32, 0x37, 0xff] {
        for port in 0u8..=u8::MAX {
            let addr = (hi << 8) | u32::from(port);
            let odd = port & 1 != 0;

            let r = pbc_sound(&make_req(
                MASTERS.sound,
                CycleKind::IoRead,
                addr,
                Size::Byte,
                0,
            ));
            let expected_r = match (port, odd) {
                (0x40..=0x7f, false) => Target::PbcVCounter,
                (0x40..=0x7f, true) => Target::PbcHCounter,
                (0x80..=0xbf, false) => Target::PbcVdpData,
                (0x80..=0xbf, true) => Target::PbcVdpStatus,
                (0xc0 | 0xdc, _) => Target::PbcPadA,
                (0xc1 | 0xdd, _) => Target::PbcPadB,
                _ => Target::PbcUnclaimed,
            };
            assert_eq!(r.target, expected_r, "IoRead {addr:#x}");
            assert_eq!(r.address, addr);
            assert_eq!(r.buses, Bus::Sound.bit());
            assert!(r.target.is_pbc());

            let w = pbc_sound(&make_req(
                MASTERS.sound,
                CycleKind::IoWrite,
                addr,
                Size::Byte,
                0,
            ));
            let expected_w = match (port, odd) {
                (0x00..=0x3f, false) => Target::PbcMemoryControl,
                (0x00..=0x3f, true) => Target::PbcPinControl,
                (0x40..=0x7f, _) => Target::PbcPsg,
                (0x80..=0xbf, false) => Target::PbcVdpData,
                (0x80..=0xbf, true) => Target::PbcVdpControl,
                _ => Target::PbcUnclaimed,
            };
            assert_eq!(w.target, expected_w, "IoWrite {addr:#x}");
            assert_eq!(w.address, addr);
            assert_eq!(w.buses, Bus::Sound.bit());
            assert!(w.target.is_pbc());
        }
    }

    let iack = pbc_sound(&make_req(
        MASTERS.sound,
        CycleKind::Iack,
        0x01_1234,
        Size::Byte,
        0,
    ));
    assert_eq!(iack.target, Target::PbcUnclaimed);
    assert_eq!(iack.address, 0x1234);
    assert_eq!(iack.buses, Bus::Sound.bit());

    for (addr, expected) in [
        (0x0000, Target::PbcMedia),
        (0xbfff, Target::PbcMedia),
        (0xc000, Target::PbcUpper),
        (0x1_ffff, Target::PbcUpper),
    ] {
        let got = pbc_sound(&make_req(
            MASTERS.sound,
            CycleKind::Read,
            addr,
            Size::Byte,
            0,
        ));
        assert_eq!(got.target, expected, "addr={addr:#x}");
        assert_eq!(got.address, addr & 0xffff);
        assert_eq!(got.buses, Bus::Sound.bit());
        assert!(got.target.is_pbc_board());
    }

    assert!(!Target::Open.is_pbc());
    assert!(!Target::Open.is_pbc_board());
    assert!(!Target::PbcPsg.is_pbc_board());
    assert!(Target::PbcMemoryControl.is_pbc_board());
    assert!(Target::PbcUnclaimed.is_pbc_board());
}

#[test]
fn target_pod_round_trip_and_frozen_descriptors() {
    assert_eq!(<Target as Pod>::WIRE, <CycleKind as Pod>::WIRE);
    assert_eq!(<Target as Pod>::WIRE_LEN, 1);

    for tag in 0u8..37 {
        let mut target = Target::Open;
        let mut src: &[u8] = &[tag];
        assert!(target.get(&mut src).is_ok(), "tag={tag}");
        assert!(src.is_empty());
        assert_eq!(target as u8, tag);
        assert_eq!(target.is_pbc(), usize::from(tag) >= Target::NATIVE.len());

        let mut out = StackBuf::<1>::new();
        target.put(&mut out);
        assert_eq!(out.as_slice(), &[tag]);
    }

    for tag in 37u8..=u8::MAX {
        let mut target = Target::Open;
        let mut src: &[u8] = &[tag];
        assert_eq!(target.get(&mut src), Err(StateError::InvalidScalar));
    }

    let mut target = Target::Open;
    let mut empty: &[u8] = &[];
    assert_eq!(target.get(&mut empty), Err(StateError::Truncated));

    let mut native_desc = StackBuf::<64>::new();
    Target::describe(&mut native_desc);
    let mut expected_native = [0u8; 33];
    expected_native[..5].copy_from_slice(b"enum(");
    expected_native[5..8].copy_from_slice(b"u8;");
    for (i, byte) in expected_native[8..32].iter_mut().enumerate() {
        *byte = u8::try_from(i).expect("native tag fits in u8");
    }
    expected_native[32] = b')';
    assert_eq!(native_desc.as_slice(), &expected_native);

    let mut pbc_desc = StackBuf::<32>::new();
    Target::describe_pbc(&mut pbc_desc);
    let mut expected_pbc = [0u8; 13];
    for (i, byte) in expected_pbc.iter_mut().enumerate() {
        *byte = u8::try_from(Target::NATIVE.len() + i).expect("pbc tag fits in u8");
    }
    assert_eq!(pbc_desc.as_slice(), &expected_pbc);
}
