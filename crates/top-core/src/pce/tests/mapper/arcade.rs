// SPDX-License-Identifier: MPL-2.0
use alloc::{boxed::Box, vec};
use core::num::NonZeroU64;

use top_huc6280::Read;

use super::harness::{byte, copy, image, map_window, run, store};
use crate::{
    System,
    pce::{
        Pce, PceError, PceMapper, PceProfile, PceSpace,
        cd::{CdBoard, CdBoot, CdUnit, FirmwareRole},
        mapper::arcade::{PceArcadeView, RAM, RAM_LEN, REGISTERS},
        prelude::*,
        tests::tamper,
    },
};

const PORT: u32 = REGISTERS;
const DATA_START: u32 = 0x08_0000;
const FIRMWARE_LEN: usize = 0x4_0000;

fn board(unit: CdUnit, firmware: FirmwareRole) -> CdBoard {
    CdBoard { unit, firmware }
}

fn machine(profile: PceProfile, cd: CdBoard, firmware: &[u8]) -> Result<System<Pce>, PceError> {
    System::new_pce_cd(
        profile,
        CdBoot {
            board: cd,
            firmware,
            discs: Box::default(),
            bram: None,
        },
        NonZeroU64::MIN,
    )
}

const CARDS: [(CdUnit, FirmwareRole); 4] = [
    (CdUnit::Ifu30, FirmwareRole::ArcadePro),
    (CdUnit::Duo, FirmwareRole::ArcadePro),
    (CdUnit::SuperCd, FirmwareRole::ArcadeDuo),
    (CdUnit::Duo, FirmwareRole::ArcadeDuo),
];

#[test]
fn impossible_compositions_are_refused_by_name() {
    let rom = vec![0; FIRMWARE_LEN];
    for unit in [CdUnit::Ifu30, CdUnit::TurboGrafxCd] {
        assert_eq!(
            machine(
                PceProfile::default(),
                board(unit, FirmwareRole::ArcadeDuo),
                &rom
            )
            .err(),
            Some(PceError::ArcadeDuoNeedsSuperCd)
        );
    }
    for (unit, firmware) in CARDS {
        for mapper in [PceMapper::Sf2, PceMapper::Populous] {
            let profile = PceProfile {
                mapper,
                ..PceProfile::default()
            };
            assert_eq!(
                machine(profile, board(unit, firmware), &rom).err(),
                Some(PceError::ArcadeSlotOccupied)
            );
        }
    }
}

#[test]
fn only_arcade_boards_fit_the_dram_ports_and_spaces() {
    let rom = vec![0; FIRMWARE_LEN];
    for (unit, firmware) in CARDS {
        let sys = machine(PceProfile::default(), board(unit, firmware), &rom).unwrap();
        assert_eq!(sys.pce_arcade_ram().unwrap().len(), RAM_LEN);
        assert_eq!(sys.pce_super_ram().unwrap().len(), 192 * 1024);
        assert_eq!(byte(&sys, PORT + 0xff), 0x51);
        let spaces = sys.pce_spaces();
        for (space, len) in [
            (PceSpace::ArcadeRam, 0x20_0000),
            (PceSpace::ArcadePorts, 0x100),
        ] {
            assert!(spaces.iter().any(|s| s.id == space && s.len == len));
        }
    }
    let sys = machine(
        PceProfile::default(),
        board(CdUnit::Duo, FirmwareRole::IntegratedSystem3),
        &rom,
    )
    .unwrap();
    assert!(sys.pce_arcade().is_none() && sys.pce_arcade_ram().is_none());
    assert_eq!(
        sys.pce_peek_physical(PORT + 0xff).value,
        Read::OpenBus(0xff)
    );
    assert!(sys.pce_spaces().iter().all(|s| s.id != PceSpace::ArcadeRam));
}

/// Firmware that writes through bank `$40` and reads back through the
/// `$1A00` data register, leaving what it saw in work RAM.
fn program() -> vec::Vec<u8> {
    // MPR1 work RAM, MPR2 bank $40, MPR3 I/O.
    let mut code = vec![0xa9, 0xf8, 0x53, 0x02];
    code.extend(map_window(0x40));
    code.extend([0xa9, 0xff, 0x53, 0x08]);
    code.extend(store(1, 0x7a07));
    code.extend(store(0x11, 0x7a09));
    code.extend(store(0xc3, 0x4123));
    code.extend(store(0x3c, 0x5fff));
    code.extend(store(0, 0x7a02));
    code.extend(copy(0x7a00, 0x2000));
    code.extend(copy(0x4000, 0x2001));
    image(FIRMWARE_LEN / 0x2000, |_| 0xee, &code)
}

#[test]
fn firmware_reaches_the_dram_and_peeks_do_not_advance() {
    for (unit, firmware) in CARDS {
        let mut sys = machine(PceProfile::default(), board(unit, firmware), &program()).unwrap();
        run(&mut sys);
        assert_eq!(&sys.pce_arcade_ram().unwrap()[..3], &[0xc3, 0x3c, 0]);
        assert_eq!([byte(&sys, 0x1f_0000), byte(&sys, 0x1f_0001)], [0xc3, 0x3c]);
        let base = sys.pce_arcade().unwrap().ports[0].base;
        assert_eq!(base, 2);
        for address in [DATA_START, PORT, PORT + 1] {
            assert_eq!(byte(&sys, address), 0);
            let peek = sys.pce_peek_physical(address);
            assert_eq!(peek.storage.map(|s| (s.id, s.offset)), Some((RAM, 2)));
        }
        assert_eq!(sys.pce_arcade().unwrap().ports[0].base, base);
    }
}

#[test]
fn states_restore_the_dram_and_registers_and_reset_clears_them() {
    let mut sys = machine(
        PceProfile::default(),
        board(CdUnit::Duo, FirmwareRole::ArcadeDuo),
        &program(),
    )
    .unwrap();
    run(&mut sys);
    tamper(&mut sys, |dev| {
        dev.write(PORT + 0xe1, 0x12, 0);
        dev.write(PORT + 0xe5, 4, 0);
    });
    let view = sys.pce_arcade().unwrap();
    let mut scratch = sys.state_scratch();
    let mut positional = vec![0; sys.pce_positional_len()];
    sys.pce_encode(&mut positional, &mut scratch).unwrap();
    let mut tools = sys.pce_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut file, &mut tools).unwrap();

    tamper(&mut sys, |dev| dev.reset(0));
    assert_eq!(sys.pce_arcade().unwrap(), PceArcadeView::power_on());
    assert!(sys.pce_arcade_ram().unwrap().iter().all(|&b| b == 0));
    sys.pce_load_file(&file[..len], &mut tools).unwrap();
    assert_eq!(sys.pce_arcade().unwrap(), view);
    assert_eq!(&sys.pce_arcade_ram().unwrap()[..2], &[0xc3, 0x3c]);
    tamper(&mut sys, |dev| dev.reset(0));
    sys.pce_decode(&positional, &mut scratch).unwrap();
    assert_eq!(sys.pce_arcade().unwrap(), view);
    assert_eq!(&sys.pce_arcade_ram().unwrap()[..2], &[0xc3, 0x3c]);
}
