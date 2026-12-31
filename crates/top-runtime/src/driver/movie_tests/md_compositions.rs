// SPDX-License-Identifier: MPL-2.0
//! Cold-boot movie recording and replay for Mega Drive compositions: Power Base
//! Converter, XBAND, and lock-on (ADR-0042 §2.4).
use top_core::{
    Board, CdRegion, MdOptions, PbcHost, PbcMedia,
    cartridge::{Format, Image, LockOnMedia, Mapper, sms},
};
use top_session::{MdSettings, TMSS_KEY, XbandSaveImages};

use super::*;
use crate::launch::md::{
    CARD, CARTRIDGE, COMPOSITION, COMPOSITION_LOCK_ON, COMPOSITION_XBAND, FITTED_CARTRIDGE,
    FITTED_SAVE, MdMedia, ReplayLaunchError, SAVE, TMSS, from_movie,
};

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
    replay_with_settings(movie, media, &MdSettings::default())
}

fn replay_with_settings(
    movie: &BenchMovie,
    media: MdMedia<'_>,
    settings: &MdSettings,
) -> (MovieEvent, u64) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let clock = VirtualClock::default();
    let rebuilt = from_movie(&movie, media, settings).unwrap();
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

/// 68000 loop sampling pad 1 into WRAM, with optional battery-backed SRAM.
pub(super) fn md_rom(len: usize, save_end: Option<u32>) -> Vec<u8> {
    let mut rom = vec![0; len];
    rom[..8].copy_from_slice(&[0x00, 0xff, 0x10, 0x00, 0, 0, 2, 0]);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x1f0..0x1f3].copy_from_slice(b"JUE");
    if let Some(end) = save_end {
        rom[0x1b0..0x1b4].copy_from_slice(b"RA\xe0\x20");
        rom[0x1b4..0x1b8].copy_from_slice(&0x20_0000_u32.to_be_bytes());
        rom[0x1b8..0x1bc].copy_from_slice(&end.to_be_bytes());
    }
    rom[0x200..0x20e].copy_from_slice(&[
        0x10, 0x39, 0, 0xa1, 0, 3, // move.b $a10003,d0
        0x11, 0xc0, 0x80, 0x00, // move.b d0,$ffff8000.w
        0x52, 0x41, // addq.w #1,d1
        0x60, 0xf2, // bra.s $200
    ]);
    rom
}

fn record_md(session: DebugSession) -> (BenchMovie, u64) {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, session, None);
    recorder.record();
    recorder.run(2);
    recorder.pad(&[Button::Up]);
    recorder.run(3);
    let hash = recorder.driver.session.state_hash().unwrap();
    (recorder.stop(), hash)
}

fn recorded_console(movie: &BenchMovie) -> &Console {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("a recorded movie has a bound manifest");
    };
    &seats[0].consoles[0]
}

fn check_pair(movie: &BenchMovie, media: MdMedia<'_>, user: &MdSettings, altered: &DebugSession) {
    let console = recorded_console(movie);
    assert_eq!(console.media.len(), 2);
    assert_eq!(console.media[0].role, CARTRIDGE);
    assert_eq!(console.media[1].role, FITTED_CARTRIDGE);
    let mut other = crate::launch::md::console(altered).unwrap();
    assert_ne!(other.media[1].digest, console.media[1].digest);
    other.media[1].digest = console.media[1].digest;
    assert_eq!(&other, console);

    assert!(matches!(
        from_movie(movie, MdMedia::default(), user),
        Err(ReplayLaunchError::MissingMedia(CARTRIDGE))
    ));
    let missing = MdMedia {
        fitted_cartridge: &[],
        ..media
    };
    assert!(matches!(
        from_movie(movie, missing, user),
        Err(ReplayLaunchError::MissingMedia(FITTED_CARTRIDGE))
    ));
    let mut wrong = media.fitted_cartridge.to_vec();
    wrong[0x300] ^= 1;
    let swapped = MdMedia {
        fitted_cartridge: &wrong,
        ..media
    };
    assert!(matches!(from_movie(movie, swapped, user),
        Err(ReplayLaunchError::Mismatch(Mismatch::Medium(role))) if role == FITTED_CARTRIDGE));
}

#[test]
fn xband_pair_movie_restores_both_batteries_and_offline_policy() {
    let modem = md_rom(0x8_0000, Some(0x20_ffff));
    let game = md_rom(0x400, Some(0x20_001f));
    let modem_save = vec![0x42; 0x1_0000];
    let game_save = [0x73; 32];
    let media = MdMedia {
        cartridge: &modem,
        fitted_cartridge: &game,
        ..MdMedia::default()
    };
    // Only the test fixture supplies the modem board. The fitted game uses
    // normal board selection on both recording and replay.
    let mut pcb = MdSettings::default()
        .board_in_use(&modem, Format::Raw)
        .unwrap();
    pcb.mapper = Mapper::Xband;
    let user = MdSettings::new(
        Board::EARLY_NTSC,
        MdOptions {
            cartridge_board: Some(pcb),
            ..MdOptions::default()
        },
    );
    let mut settings = user.clone();
    settings.add_xband_hack();
    settings.select("HACK-0022", "off").unwrap();
    let build = |game: &[u8]| {
        settings
            .load_xband(
                Image::from_raw(modem.as_slice().into()),
                Image::from_raw(game.into()),
                Box::new([]),
                NonZeroU64::MIN,
                XbandSaveImages {
                    modem: Some(&modem_save),
                    game: Some(&game_save),
                },
            )
            .unwrap()
    };
    let session = build(&game);
    let content = session.content_id().unwrap();
    assert_eq!(content.profile.key(), "sega.md");
    assert_eq!(
        content.media,
        [
            crate::attachment::image_medium("cartridge", &modem),
            crate::attachment::image_medium("cartridge.2", &game),
        ]
    );
    let (movie, hash) = record_md(session);
    let console = recorded_console(&movie);
    assert_eq!(
        console.boot[0],
        (COMPOSITION.into(), COMPOSITION_XBAND.to_vec())
    );
    assert_eq!(console.durable.len(), 2);
    assert_eq!(console.durable[0].role, SAVE);
    assert_eq!(console.durable[0].bytes, modem_save);
    assert_eq!(console.durable[1].role, FITTED_SAVE);
    assert_eq!(console.durable[1].bytes, game_save);
    assert_eq!(
        replay_with_settings(&movie, media, &user),
        (REPRODUCED, hash)
    );
    assert!(!from_movie(&movie, media, &user).unwrap().xband_offline());
    // The movie itself cannot opt an unrecognized modem into the fixture.
    assert!(matches!(
        from_movie(&movie, media, &MdSettings::default()),
        Err(ReplayLaunchError::Load(
            top_session::MdLoadError::XbandModemImage
        ))
    ));
    let mut other = game.clone();
    other[0x300] ^= 1;
    check_pair(&movie, media, &user, &build(&other));
}

#[test]
fn lock_on_movie_keeps_the_patch_with_the_base_and_restores_the_top_battery() {
    let base = md_rom(0x20_0000, None);
    let patch = vec![0x55; 0x4_0000];
    let combined = [base.as_slice(), &patch].concat();
    let top = md_rom(0x400, Some(0x20_001f));
    let save = [0x95; 32];
    let mut settings = MdSettings::default();
    settings.detect_region(Some(CdRegion::Europe));
    let build = |top: &[u8]| {
        let unit = LockOnMedia::new(
            Image::from_raw(base.as_slice().into()),
            Some(Image::from_raw(patch.as_slice().into())),
        )
        .unwrap();
        settings
            .load_lock_on(
                unit,
                Some(Image::from_raw(top.into())),
                Box::new([]),
                NonZeroU64::MIN,
                Some(&save),
            )
            .unwrap()
    };
    let (movie, hash) = record_md(build(&top));
    let console = recorded_console(&movie);
    assert_eq!(
        console.boot[0],
        (COMPOSITION.into(), COMPOSITION_LOCK_ON.to_vec())
    );
    assert_eq!(console.media[0].size, combined.len() as u64);
    assert_eq!(console.durable.len(), 1);
    assert_eq!(console.durable[0].role, FITTED_SAVE);
    assert_eq!(console.durable[0].bytes, save);
    let media = MdMedia {
        cartridge: &combined,
        fitted_cartridge: &top,
        ..MdMedia::default()
    };
    assert_eq!(replay_md(&movie, media), (REPRODUCED, hash));
    let mut other = top.clone();
    other[0x300] ^= 1;
    check_pair(&movie, media, &MdSettings::default(), &build(&other));
}

#[test]
fn bare_lock_on_movie_uses_recorded_tmss_and_ignores_unlisted_top() {
    let base = md_rom(0x20_0000, None);
    let unit = LockOnMedia::new(Image::from_raw(base.as_slice().into()), None).unwrap();
    let mut settings = MdSettings::default();
    settings.select(TMSS_KEY, "on").unwrap();
    let session = settings
        .load_lock_on(unit, None, Box::new([]), NonZeroU64::MIN, None)
        .unwrap();
    let (movie, hash) = record_md(session);
    let console = recorded_console(&movie);
    assert_eq!(console.media.len(), 1);
    assert_eq!(console.media[0].role, CARTRIDGE);
    assert_eq!(console.firmware[0].role, TMSS);
    assert!(console.durable.is_empty());
    let media = MdMedia {
        cartridge: &base,
        fitted_cartridge: &[0x44; 0x400],
        ..MdMedia::default()
    };
    assert_eq!(replay_md(&movie, media), (REPRODUCED, hash));
}
