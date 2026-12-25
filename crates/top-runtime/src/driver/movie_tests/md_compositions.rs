// SPDX-License-Identifier: MPL-2.0
//! Cold-boot movie recording and replay for Mega Drive compositions: Power Base
//! Converter, XBAND, and lock-on (ADR-0042 §2.4).
use top_core::{PbcHost, PbcMedia, cartridge::sms};
use top_session::MdSettings;

use super::*;
use crate::launch::md::{CARD, CARTRIDGE, MdMedia, SAVE, from_movie};

/// Z80 loop that folds pad port `$DC` into WRAM `$C000`, so pad input changes
/// the machine's state hash.
fn pbc_reader_rom(pad_byte: u8) -> Vec<u8> {
    let mut rom = vec![pad_byte; 0x400];
    rom[..13].copy_from_slice(&[
        0x06, 0x00, // ld b,0
        0xdb, 0xdc, // in a,($dc)
        0xcb, 0x00, // rlc b
        0x80, // add a,b
        0x47, // ld b,a
        0x32, 0x00, 0xc0, // ld ($c000),a
        0x18, 0xf5, // jr -11 (to $0002)
    ]);
    rom
}

fn replay_md(movie: &BenchMovie, media: MdMedia<'_>) -> (MovieEvent, u64) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let rebuilt = from_movie(&movie, media, &MdSettings::default()).unwrap();
    let mut player = rig(&clock, rebuilt, None);
    player.play(&movie).unwrap();
    let event = player.paused_by();
    let hash = player.driver.session.state_hash().unwrap();
    (event, hash)
}

#[test]
fn pbc_cartridge_movie_records_and_replays_from_manifest() {
    let rom = pbc_reader_rom(0x11);
    let other_rom = pbc_reader_rom(0x22);
    let pcb = sms::Board::sega(sms::SegaWiring::Pages3, Some(sms::SramSize::KiB8));
    let save = vec![0x3c; sms::SramSize::KiB8.bytes()];

    let mut session = MdSettings::for_pbc(PbcHost::Md1, false)
        .load_pbc(
            PbcHost::Md1,
            false,
            PbcMedia::cartridge(rom.clone().into_boxed_slice(), pcb),
            NonZeroU64::MIN,
        )
        .unwrap();
    session.import_save(&save).unwrap();

    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, session, None);
    recorder.record();
    recorder.run(3);
    recorder.pad(&[Button::Up]);
    recorder.run(4);
    recorder.pad(&[]);
    recorder.run(3);
    let end_hash = recorder.driver.session.state_hash().unwrap();
    let movie = recorder.stop();

    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("a recorded movie has a bound manifest");
    };
    let console = &seats[0].consoles[0];
    assert_eq!(console.media.len(), 1);
    assert_eq!(console.media[0].role, CARTRIDGE);
    assert_eq!(console.durable.len(), 1);
    assert_eq!(console.durable[0].role, SAVE);
    assert_eq!(console.durable[0].bytes, save);

    assert_eq!(
        replay_md(
            &movie,
            MdMedia {
                cartridge: &rom,
                ..MdMedia::default()
            }
        ),
        (REPRODUCED, end_hash)
    );

    // Dropping the pad input produces a different state hash.
    let mut idle = MdSettings::for_pbc(PbcHost::Md1, false)
        .load_pbc(
            PbcHost::Md1,
            false,
            PbcMedia::cartridge(rom.clone().into_boxed_slice(), pcb),
            NonZeroU64::MIN,
        )
        .unwrap();
    idle.import_save(&save).unwrap();
    let mut idle_rig = rig(&clock, idle, None);
    idle_rig.run(10);
    assert_ne!(idle_rig.driver.session.state_hash().unwrap(), end_hash);

    // Changing the cartridge changes only its row.
    let mut other_session = MdSettings::for_pbc(PbcHost::Md1, false)
        .load_pbc(
            PbcHost::Md1,
            false,
            PbcMedia::cartridge(other_rom.into_boxed_slice(), pcb),
            NonZeroU64::MIN,
        )
        .unwrap();
    other_session.import_save(&save).unwrap();
    let altered_manifest =
        crate::movie::seat_manifest(&mut other_session, &seats[0].system, &[]).unwrap();
    let other_console = &altered_manifest.consoles[0];
    assert_ne!(other_console.media[0], console.media[0]);
    assert_eq!(other_console.durable, console.durable);
    assert_eq!(other_console.boot, console.boot);
}

#[test]
fn pbc_card_movie_records_and_replays_from_manifest() {
    let card = pbc_reader_rom(0x41);
    let other_card = pbc_reader_rom(0x42);

    let session = MdSettings::for_pbc(PbcHost::Md2, true)
        .load_pbc(
            PbcHost::Md2,
            true,
            PbcMedia::card(card.clone().into_boxed_slice()),
            NonZeroU64::MIN,
        )
        .unwrap();

    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, session, None);
    recorder.record();
    recorder.run(3);
    recorder.pad(&[Button::Left]);
    recorder.run(4);
    recorder.pad(&[]);
    recorder.run(3);
    let end_hash = recorder.driver.session.state_hash().unwrap();
    let movie = recorder.stop();

    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("a recorded movie has a bound manifest");
    };
    let console = &seats[0].consoles[0];
    assert_eq!(console.media.len(), 1);
    assert_eq!(console.media[0].role, CARD);
    assert!(console.durable.is_empty());

    assert_eq!(
        replay_md(
            &movie,
            MdMedia {
                card: &card,
                ..MdMedia::default()
            }
        ),
        (REPRODUCED, end_hash)
    );

    // Changing the card changes only its row.
    let mut other_session = MdSettings::for_pbc(PbcHost::Md2, true)
        .load_pbc(
            PbcHost::Md2,
            true,
            PbcMedia::card(other_card.into_boxed_slice()),
            NonZeroU64::MIN,
        )
        .unwrap();
    let altered_manifest =
        crate::movie::seat_manifest(&mut other_session, &seats[0].system, &[]).unwrap();
    let other_console = &altered_manifest.consoles[0];
    assert_ne!(other_console.media[0], console.media[0]);
    assert_eq!(other_console.durable, console.durable);
    assert_eq!(other_console.boot, console.boot);
}
