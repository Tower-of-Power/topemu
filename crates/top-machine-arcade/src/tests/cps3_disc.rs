// SPDX-License-Identifier: MPL-2.0
//! The cabinet with its disc drive. The program and the disc are made here.

use super::{Arcade, ArcadeExt, NonZeroU64, REGISTRY, run};
use crate::{
    ArcadeMachine, GameDef, LoadOp, LoadedRegions, RegionId, RomEntry, RomFlags, RomSetDef,
    Signature, assemble_regions,
    drivers::cps3::{self, Saves},
    romset::cps3 as sets,
};
use alloc::{boxed::Box, vec, vec::Vec};
use top_arcade_cps3::{AccessClass, BOOT_BYTES, Cartridge, Mode};
use top_core::{CdMedia, CdSector, CdTrack, System};
use top_state::{StateError, file::Directory, scalar_hash};
use top_time::Time;

fn game(name: &str) -> &'static GameDef {
    REGISTRY.game(name).unwrap()
}

/// The drive works on the command at this tick.
const BUSY: u64 = 20_000;
/// The command has ended long before this one.
const DONE: u64 = 120_000;

/// A data disc of ten sectors, all with the same byte.
fn disc(fill: u8) -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    let sector = CdSector {
        raw: [fill; 2352],
        subcode: [0; 96],
    };
    CdMedia::new(Box::new([track]), 160)
        .unwrap()
        .with_sectors(vec![sector; 160].into())
        .unwrap()
}

/// Sets the controller up like the boot ROM, asks the drive whether it is
/// ready, and stops.
fn program() -> Vec<u8> {
    const POOL: usize = 0x400;
    const TEST_UNIT_READY: [u8; 6] = [0; 6];
    let mut code = vec![0xd47f]; // MOV.L @(pool),R4
    let select = |code: &mut Vec<u16>, register: u8| {
        code.extend([0xe000 | u16::from(register), 0x2401]); // MOV #n,R0; MOV.W R0,@R4
    };
    let status = |code: &mut Vec<u16>| {
        select(code, 0x17);
        code.push(0x8541); // MOV.W @(2,R4),R0
    };
    let write = |code: &mut Vec<u16>, register: u8, values: &[u8]| {
        select(code, register);
        for &value in values {
            code.extend([0xe000 | u16::from(value), 0x8141]); // MOV.W R0,@(2,R4)
        }
    };
    status(&mut code);
    write(&mut code, 0x00, &[0x4f]);
    write(&mut code, 0x18, &[0]);
    status(&mut code);
    write(&mut code, 0x01, &[2, 4]);
    write(&mut code, 0x03, &TEST_UNIT_READY);
    write(&mut code, 0x00, &[6]);
    write(&mut code, 0x0f, &[0, 0]);
    write(&mut code, 0x12, &[0, 0, 0]);
    write(&mut code, 0x15, &[0x41]);
    write(&mut code, 0x18, &[9]);
    code.extend([0xaffe, 9]); // BRA to itself, NOP

    let mut image = vec![0; BOOT_BYTES];
    image[..4].copy_from_slice(&0x200_u32.to_be_bytes());
    image[4..8].copy_from_slice(&0x0208_0000_u32.to_be_bytes());
    image[POOL..POOL + 4].copy_from_slice(&0x2514_0000_u32.to_be_bytes());
    assert!(0x200 + 2 * code.len() <= POOL);
    for (bytes, word) in image[0x200..].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    image
}

/// The regions of the set with a boot flash made here. Its cipher is its own
/// inverse.
fn regions() -> LoadedRegions {
    let cart = sets::CARTRIDGES
        .iter()
        .find(|cart| cart.set.set_name == "jojobar1")
        .unwrap();
    let cipher = Cartridge::keyed(cart.security.key, Mode::Program);
    let boot = (0..)
        .zip(program())
        .map(|(at, byte)| (cipher.decode)(cipher.key, AccessClass::Operand, at, byte))
        .collect::<Vec<_>>();
    let sig = Signature::of(&boot);
    let entry = RomEntry {
        name: "boot",
        region: RegionId::MainCpu,
        offset: 0,
        length: sig.length,
        sha1: sig.sha1,
        crc32: sig.crc32,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    };
    let set = Box::leak(Box::new(RomSetDef {
        entries: Box::leak(Box::new([entry])),
        regions: cart.set.regions,
        ..RomSetDef::empty("synthetic")
    }));
    let members = [("boot", boot.as_slice())];
    assemble_regions(&REGISTRY.resolve(set).unwrap(), &members[..]).unwrap()
}

fn start(
    game: &'static GameDef,
    regions: &LoadedRegions,
    disc: Option<CdMedia>,
) -> Result<System<Arcade>, StateError> {
    Arcade::from_cps3(game, regions, Saves::default(), disc, NonZeroU64::MIN)
}

/// State of the controller and the drive.
fn drive(system: &System<Arcade>) -> u64 {
    let ArcadeMachine::Cps3(cabinet) = system.machine() else {
        panic!("wrong driver")
    };
    scalar_hash([0; 4], *b"TEST", &cabinet.board.disc_scalars().unwrap())
}

#[test]
fn a_set_with_a_disc_needs_it_and_the_others_refuse_one() {
    let refused = Err(StateError::IncompatibleOption("CPS-3 disc"));
    assert!(cps3::needs_disc(game("jojobar1")) && !cps3::needs_disc(game("jojoba")));
    assert_eq!(start(game("jojobar1"), &regions(), None).map(drop), refused);
    let layout = REGISTRY.resolve(cps3::TEST.set).unwrap();
    let plain = assemble_regions(&layout, &[][..]).unwrap();
    assert_eq!(start(&cps3::TEST, &plain, Some(disc(1))).map(drop), refused);
    assert!(start(&cps3::TEST, &plain, None).is_ok());
}

#[test]
fn a_command_to_the_drive_goes_on_from_both_kinds_of_state() {
    let regions = regions();
    let boot = |fill| start(game("jojobar1"), &regions, Some(disc(fill))).unwrap();
    let mut system = boot(1);
    let reset = drive(&system);
    run(&mut system, BUSY);
    let busy = drive(&system);
    assert_ne!(busy, reset);

    let mut scratch = system.state_scratch();
    let (size, count) = system.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = system
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    file.truncate(len);
    for chunk in [b"AC3S", b"AC3D"] {
        assert!(file.windows(4).any(|tag| tag == chunk));
    }
    let mut image = vec![0; system.arcade_positional_len()];
    system.arcade_encode(&mut image, &mut scratch).unwrap();

    let tail = run(&mut system, DONE);
    let done = drive(&system);
    assert_ne!(done, busy);
    system.arcade_decode(&image, &mut scratch).unwrap();
    assert_eq!((system.cut(), drive(&system)), (Time::arcade(BUSY), busy));
    assert_eq!(run(&mut system, DONE), tail);
    assert_eq!(drive(&system), done);

    // The same disc in another console, then another disc.
    let mut other = boot(1);
    let mut directory = Directory::new(count);
    assert_eq!(other.arcade_fingerprint(), system.arcade_fingerprint());
    other
        .arcade_load_file(&file, &mut scratch, &mut directory)
        .unwrap();
    assert_eq!((other.cut(), drive(&other)), (Time::arcade(BUSY), busy));
    assert_eq!(run(&mut other, DONE), tail);
    assert_eq!(drive(&other), done);
    drop(other);
    let mut foreign = boot(2);
    assert_ne!(foreign.arcade_fingerprint(), system.arcade_fingerprint());
    assert!(
        foreign
            .arcade_load_file(&file, &mut scratch, &mut directory)
            .is_err()
    );
    assert!(foreign.arcade_decode(&image, &mut scratch).is_err());
    assert_eq!((foreign.cut(), drive(&foreign)), (Time::arcade(0), reset));
}
