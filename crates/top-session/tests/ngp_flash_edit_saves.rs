// SPDX-License-Identifier: MPL-2.0
//! A debugger flash edit and the durable files (`docs/debug-mutation.md` §4.3.3): the edit
//! lives in the running machine and its states, and the confirmed writer never takes it into
//! the save file. Project-authored bytes only.
use core::num::NonZeroU64;
use top_core::{
    Play, RunOutcome, System, Time,
    cartridge::ngp::{Evidence, Timing},
    ngp::{
        BIOS_LEN, Cartridge, Model, Ngp, NgpEditExt, NgpExt, NgpFlashWrite,
        persist::{MemFiles, Pumped, Store},
    },
};
use top_host_api::clock::{CivilTime, ClockChoice, HostInstant};
use top_session::{NgpSaves, ngp_cartridge_key, ngp_open_saves};

/// Saturday, 2024-06-15 10:29:59.
const WALL: CivilTime = CivilTime::new(1_718_447_399).unwrap();
const NOW: u64 = 1_800_000_000;

/// The host at `utc` in a zone where the player's wall shows [`WALL`].
fn host(utc: u64) -> ClockChoice {
    let ahead = i128::from(WALL.seconds()) - i128::from(utc);
    ClockChoice::Host(HostInstant {
        utc,
        offset_seconds: ahead.try_into().unwrap(),
    })
}

fn bios() -> Vec<u8> {
    let mut bios = vec![0xff; BIOS_LEN];
    let reset = [
        6, 7, 0x47, 0, 0x6c, 0, 0, 0x08, 0x3c, 0x20, 0x08, 0x3d, 0xff, 0x08, 0x3e, 0x80, 0x08,
        0x3f, 0x7f, 0x08, 0x5c, 0xff, 0x08, 0x5d, 0xff, 0x08, 0x68, 0x17, 0x08, 0x69, 0x17, 0x08,
        0x6a, 0x10, 0xf1, 0, 0x40, 0, 0, 0xe2, 0x1c, 0, 0x20, 0x20, 0xb0, 0xd8,
    ];
    bios[..reset.len()].copy_from_slice(&reset);
    bios[0xff00..0xff04].copy_from_slice(&[0, 0, 0xff, 0]);
    bios
}

/// A cartridge that stores `$A5` at `$4000` and loops.
fn game() -> Cartridge {
    let mut cart = vec![0xff; 0x8_0000];
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU EDITS");
    cart[64..71].copy_from_slice(&[0xf1, 0, 0x40, 0, 0xa5, 0x68, 0xfe]);
    Cartridge {
        image: cart.into(),
        evidence: Evidence::Auto,
        timing: Timing::IMMEDIATE,
    }
}

struct Session {
    system: System<Ngp>,
    saves: NgpSaves,
}

fn open(store: &mut Store<MemFiles>, now: u64) -> Session {
    let game = game();
    let key = ngp_cartridge_key(Some(&game)).unwrap();
    let loaded = store.load(Model::Ngpc as u8, key).unwrap();
    let opened = ngp_open_saves(Model::Ngpc, Some(&game), &loaded, host(now)).unwrap();
    let system = System::<Ngp>::ngp_boot_saved(
        Model::Ngpc,
        bios().into(),
        Some(game),
        &opened.start,
        opened.flash.as_ref(),
        NonZeroU64::MIN,
    )
    .unwrap();
    Session {
        system,
        saves: opened.saves,
    }
}

fn run(system: &mut System<Ngp>, end: u64) {
    let target = Time::ngp(end);
    let mut slot = system.slot();
    assert_eq!(
        system.run_until(&mut Play, target, &mut slot),
        RunOutcome::Reached(target)
    );
}

#[test]
fn a_flash_edit_never_reaches_the_save_file() {
    let mut store = Store::new(MemFiles::default());
    let mut a = open(&mut store, NOW);
    run(&mut a.system, 16_384);
    let edit = NgpFlashWrite {
        select: 0,
        offset: 0x1000,
        bytes: vec![0x12, 0x34],
    };
    a.system.ngp_debug_write_flash(&[edit]).unwrap();
    assert!(a.system.ngp_flash_held());
    assert_eq!(a.system.ngp_flash_array(0).unwrap()[0x1000], 0x12);
    // The confirmed writer commits the profile, and the flash member is the one the machine
    // held, not the edited array.
    a.saves.confirm(&a.system, NOW);
    assert_eq!(a.saves.writer().pump(&mut store), Ok(Pumped::Committed));
    run(&mut a.system, 17_000);
    a.saves.confirm(&a.system, NOW + 1);
    assert_eq!(a.saves.writer().pump(&mut store), Ok(Pumped::Idle));

    // A reopen starts from the cartridge as it was: the guest's profile is there, the edit
    // is not.
    let again = open(&mut store, NOW + 10);
    assert_eq!(again.system.ngp_peek(0x4000), 0xa5);
    assert_eq!(
        again.system.ngp_flash_array(0).unwrap()[0x1000..0x1002],
        [0xff, 0xff]
    );
    assert!(!again.system.ngp_flash_held());
}
