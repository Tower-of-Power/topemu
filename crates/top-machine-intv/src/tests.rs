// SPDX-License-Identifier: MPL-2.0
//! Wiring checks with images written here, instruction words worked by hand
//! from the CP1610 encoding in `top-cp1610`.

use alloc::{boxed::Box, vec};

use top_intv::cartridge::MapDescription;

use crate::{
    BoardProfile, Cartridge, Firmware, FirmwareRole, Key, LEFT, LaunchError, Machine, Model,
    VideoStandard,
};

const PROFILE: BoardProfile = BoardProfile {
    model: Model::MasterComponent,
    video: VideoStandard::Ntsc,
    voice: false,
    ecs: false,
};

fn firmware(program: &[u16]) -> Firmware {
    let mut executive = vec![0u16; 4096];
    executive[..program.len()].copy_from_slice(program);
    Firmware {
        executive: executive.into_boxed_slice(),
        grom: vec![0u8; 2048].into_boxed_slice(),
        extension: None,
    }
}

#[test]
fn program_reaches_ram_ports_and_cartridge() {
    let program = [
        0x02b8, 0x0005, // MVII #5, R0
        0x0240, 0x0200, // MVO R0, $0200
        0x0281, 0x0200, // MVI $0200, R1
        0x0282, 0x01ff, // MVI $01FF, R2: the left hand controller
        0x0001, // SDBD
        0x02bc, 0x0000, 0x0050, // MVII #$5000, R4
        0x02a3, // MVI@ R4, R3
        0x0000, // HLT
    ];
    let image: Box<[u16]> = vec![0x0155, 0x02aa].into_boxed_slice();
    let cartridge = Cartridge::new(MapDescription::standard(2), image).unwrap();
    let mut machine = Machine::power_on(PROFILE, firmware(&program), Some(cartridge)).unwrap();
    assert_eq!(machine.cpu().registers().r[7], 0x1000);
    machine.board_mut().controllers[LEFT].set_key(Key::One, true);

    for _ in 0..8 {
        machine.step();
    }
    assert!(machine.cpu().halted());
    let registers = machine.cpu().registers();
    assert_eq!(registers.r[0], 5);
    assert_eq!(registers.r[1], 5);
    assert_eq!(registers.r[2], 0x007e);
    assert_eq!(registers.r[3], 0x0155);
    assert_eq!(registers.r[4], 0x5001);
    assert_eq!(machine.board().ram().read_system(0), 5);
}

#[test]
fn launch_refuses_missing_firmware_and_pal() {
    let mut short = firmware(&[]);
    short.grom = vec![0u8; 16].into_boxed_slice();
    assert_eq!(
        Machine::power_on(PROFILE, short, None).err(),
        Some(LaunchError::MissingFirmware(FirmwareRole::Grom))
    );
    let pal = BoardProfile {
        video: VideoStandard::Pal,
        ..PROFILE
    };
    assert!(Machine::power_on(pal, firmware(&[]), None).is_err());
}

#[test]
fn frame_position_follows_the_cycle_count() {
    // B $1000: an endless loop of nine-cycle branches back to itself.
    let mut machine = Machine::power_on(PROFILE, firmware(&[0x0220, 0x0001]), None).unwrap();
    for _ in 0..4000 {
        machine.step();
    }
    let board = machine.board();
    assert!(board.cycles() > 2 * 14_934);
    assert_eq!(u64::from(board.frame().cycle), board.cycles() % 14_934);
}
