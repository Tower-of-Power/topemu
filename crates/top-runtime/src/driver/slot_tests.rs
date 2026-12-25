// SPDX-License-Identifier: MPL-2.0
//! Every save that the driver answers can be listed as a slot (#4130).
//!
//! The driver makes that so for any session, so a new family needs no row here.
use std::num::NonZeroU64;

use top_host_api::{FrameRef, PixelFormat, Ratio};

use super::*;
use crate::tests::VirtualClock;
use top_session::{Directory, SlotInfo, inspect_slot, slot_file, wrap_slot};

fn driver<S: RuntimeSession + 'static>(clock: &VirtualClock, session: S) -> Driver<'_> {
    let (_commands, inbox) = mpsc::channel();
    let (outbox, _events) = crate::events::channel();
    let (video, _frames) = crate::video::frames();
    let (driver, _) = setup(
        clock,
        Ok(None),
        |_| Ok(session),
        Endpoints {
            input: None,
            inbox,
            outbox,
            video,
            status: Arc::default(),
            playback: PlaybackConfig::default(),
            meganet_server: None,
            achievement_hook: None,
            content: Vec::new(),
        },
        Box::<crate::NullAudioDevice>::default(),
        AudioConfig::default(),
    )
    .unwrap();
    driver
}

fn save(driver: &mut Driver<'_>) -> Vec<u8> {
    let label = "Level 2".into();
    let Reply::State(slot) = driver.command(Command::Save { label }).unwrap() else {
        panic!("a save did not return bytes")
    };
    slot
}

/// Save after some fields, list the slot, and load it in both forms.
fn assert_listable<S: RuntimeSession + 'static>(family: &str, session: S) {
    let clock = VirtualClock::default();
    let mut driver = driver(&clock, session);
    for _ in 0..3 {
        driver.command(Command::RunField).unwrap();
    }
    let cut = driver.session.cut();
    let slot = save(&mut driver);
    let mut directory = Directory::new(128);
    let info = inspect_slot(&slot, &mut directory)
        .unwrap_or_else(|error| panic!("{family}: the slot cannot be listed: {error:?}"));
    assert_eq!(info.label, "Level 2", "{family}");
    // By the clock, so a picture without a sync counts as several fields.
    assert_ne!(info.field, 0, "{family}");
    let shown = driver.session.restored_picture();
    let shown = shown.unwrap_or_else(|| panic!("{family} has no picture"));
    let again = wrap_slot(0, [0; 32], "", Some(shown), &[]).unwrap();
    let mut directory = Directory::new(128);
    let expected = inspect_slot(&again, &mut directory).unwrap().thumbnail_rgb;
    assert!(info.thumbnail_rgb == expected, "{family}: another picture");

    // A file from before the envelope loads too.
    let plain = slot_file(&slot).unwrap().to_vec();
    assert!(plain == driver.session.save_user("").unwrap(), "{family}");
    // The defect: this file alone is what a save used to answer.
    let listed = inspect_slot(&plain, &mut Directory::new(128)).is_ok();
    assert!(!listed, "{family} needs no envelope");
    // As it is on disk when it is long.
    let packed = crate::slot::seal_above(0, &slot).into_owned();
    assert!(packed.starts_with(b"TOPZ"), "{family}");
    for file in [slot, plain, packed] {
        driver.command(Command::RunField).unwrap();
        assert_ne!(driver.session.cut(), cut, "{family}");
        driver.command(Command::Load(file)).unwrap();
        assert_eq!(driver.session.cut(), cut, "{family}");
    }
}

fn atari_2600() -> top_session::A2600Session {
    let mut rom = vec![0xea; 4096];
    rom[..3].copy_from_slice(&[0x4c, 0x00, 0xf0]);
    rom[0xffc..0xffe].copy_from_slice(&0xf000u16.to_le_bytes());
    let settings = top_session::A2600Settings::new(top_core::a2600::Config::default());
    top_session::A2600Session::new(settings, rom.into(), None, NonZeroU64::MIN).unwrap()
}

#[test]
fn an_atari_2600_save_can_be_listed() {
    assert_listable("Atari 2600", atari_2600());
}

fn colored_atari_2600() -> top_session::A2600Session {
    // 262-line NTSC frame with a bright non-zero COLUBK ($44) across 192 lines.
    const PROGRAM: &[u8] = &[
        0x78, 0xd8, 0xa2, 0xff, 0x9a, // SEI CLD LDX #$FF TXS
        0xa9, 0x02, 0x85, 0x00, 0x85, 0x02, 0x85, 0x02, 0x85, 0x02, // VSYNC x3
        0xa9, 0x00, 0x85, 0x00, // VSYNC off
        0xa2, 37, 0x85, 0x02, 0xca, 0xd0, 0xfb, // 37 VBLANK lines
        0x85, 0x01, // VBLANK off
        0xa9, 0x44, 0x85, 0x09, // COLUBK = $44
        0xa2, 192, 0x85, 0x02, 0xca, 0xd0, 0xfb, // 192 visible lines
        0xa9, 0x02, 0x85, 0x01, // VBLANK on
        0xa2, 30, 0x85, 0x02, 0xca, 0xd0, 0xfb, // 30 overscan lines
        0x4c, 0x05, 0xf0, // JMP $F005
    ];
    let mut rom = vec![0xea; 4096];
    rom[..PROGRAM.len()].copy_from_slice(PROGRAM);
    rom[0xffc..0xffe].copy_from_slice(&0xf000u16.to_le_bytes());
    let settings = top_session::A2600Settings::new(top_core::a2600::Config::default());
    top_session::A2600Session::new(settings, rom.into(), None, NonZeroU64::MIN).unwrap()
}

#[test]
fn saving_right_after_loading_a_slot_keeps_its_picture() {
    let clock = VirtualClock::default();
    let mut first = driver(&clock, colored_atari_2600());
    for _ in 0..3 {
        first.command(Command::RunField).unwrap();
    }
    let shown = first.session.restored_picture().expect("shown picture");
    let shown_slot = wrap_slot(0, [0; 32], "", Some(shown), &[]).unwrap();
    let expected = inspect_slot(&shown_slot, &mut Directory::new(128))
        .unwrap()
        .thumbnail_rgb
        .to_vec();
    assert!(
        expected.iter().any(|&b| b != 0),
        "picture must not be black"
    );
    let slot = save(&mut first);

    let mut second = driver(&clock, colored_atari_2600());
    second.command(Command::Load(slot.clone())).unwrap();
    // The raw load_state contract stays unchanged: no retained picture yet.
    assert!(second.session.restored_picture().is_none());
    let resaved = save(&mut second);
    assert_eq!(
        inspect_slot(&resaved, &mut Directory::new(128))
            .unwrap()
            .thumbnail_rgb,
        expected.as_slice()
    );
    // Saving again before running a field keeps the same picture.
    let resaved_again = save(&mut second);
    assert_eq!(
        inspect_slot(&resaved_again, &mut Directory::new(128))
            .unwrap()
            .thumbnail_rgb,
        expected.as_slice()
    );

    // Loading a plain file drops the previous slot's thumbnail.
    let plain = slot_file(&slot).unwrap().to_vec();
    second.command(Command::Load(plain)).unwrap();
    let after_plain = save(&mut second);
    assert!(
        inspect_slot(&after_plain, &mut Directory::new(128))
            .unwrap()
            .thumbnail_rgb
            .iter()
            .all(|&b| b == 0)
    );

    // Running a field drops the loaded slot's thumbnail.
    second.command(Command::Load(slot.clone())).unwrap();
    assert!(second.loaded_thumb.is_some());
    second.command(Command::RunField).unwrap();
    assert!(second.loaded_thumb.is_none());

    // Resetting drops the loaded slot's thumbnail.
    second.command(Command::Load(slot)).unwrap();
    assert!(second.loaded_thumb.is_some());
    second
        .command(Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::Reset(top_host_api::ResetKind::PowerOn),
        }))
        .unwrap();
    assert!(second.loaded_thumb.is_none());
}

#[test]
fn a_nes_save_can_be_listed() {
    // One 16 KiB bank that starts with a jump to itself.
    let mut rom = vec![0xea; 16 + 0x4000];
    rom[..16].fill(0);
    rom[..4].copy_from_slice(b"NES\x1a");
    rom[4] = 1;
    rom[16..19].copy_from_slice(&[0x4c, 0x00, 0xc0]);
    rom[16 + 0x3ffc..16 + 0x3ffe].copy_from_slice(&0xc000u16.to_le_bytes());
    let config = top_core::nes::NesConfig::ntsc();
    let session = top_session::NesSession::boot(config, &rom, NonZeroU64::MIN);
    assert_listable("NES", session.unwrap());
}

/// Its file starts with a magic of its own.
#[test]
fn a_virtual_boy_save_can_be_listed() {
    // A branch to itself at the reset vector.
    let mut rom = vec![0; 0x400];
    rom[0x3f0..0x3f2].copy_from_slice(&0x8a00_u16.to_le_bytes());
    let session = crate::launch::vb::open(rom.into(), None, []);
    assert_listable("Virtual Boy", session.unwrap());
}

#[test]
fn a_playstation_save_can_be_listed() {
    assert_listable("PlayStation", crate::launch::psx::tests::session());
}

#[test]
fn a_dreamcast_save_can_be_listed() {
    assert_listable("Dreamcast", crate::launch::dc::tests::session());
}

#[test]
fn a_save_that_the_session_can_list_itself_is_not_changed() {
    let clock = VirtualClock::default();
    let mut driver = driver(&clock, crate::tests::native(None));
    driver.command(Command::RunField).unwrap();
    let slot = save(&mut driver);
    let own = driver.session.save_user("Level 2").unwrap();
    assert!(slot == own, "the slot is not what the session gave");
    assert!(slot_file(&slot).unwrap() == own, "a slot without envelope");
}

#[test]
fn a_damaged_envelope_is_refused_and_changes_nothing() {
    let clock = VirtualClock::default();
    let mut driver = driver(&clock, atari_2600());
    driver.command(Command::RunField).unwrap();
    let slot = save(&mut driver);
    driver.command(Command::RunField).unwrap();
    let cut = driver.session.cut();
    let changed = |at: usize| {
        let mut slot = slot.clone();
        slot[at] ^= 1;
        slot
    };
    let mut packed = crate::slot::seal_above(0, &slot).into_owned();
    *packed.last_mut().unwrap() ^= 1;
    assert!(matches!(
        driver.command(Command::Load(packed)),
        Err(CommandError::Load(GuardError::Load(_)))
    ));
    assert_eq!(driver.session.cut(), cut);
    // The version, the label, the session's file and the checksum.
    let last = slot.len() - 1;
    let short = [9, 12, 60].map(|length| slot[..length].to_vec());
    let damaged = [9, 54, last - 100, last].map(changed);
    for damaged in damaged.into_iter().chain(short) {
        assert!(inspect_slot(&damaged, &mut Directory::new(128)).is_err());
        assert!(matches!(
            driver.command(Command::Load(damaged)),
            Err(CommandError::Load(GuardError::Load(_)))
        ));
        assert_eq!(driver.session.cut(), cut);
    }
}

#[test]
fn a_slot_shows_each_pixel_format_and_black_without_a_picture() {
    let (width, height) = SlotInfo::THUMBNAIL_SIZE;
    let square = Ratio {
        numerator: 1,
        denominator: NonZeroU64::MIN,
    };
    let first = |frame: Option<FrameRef<'_>>| {
        let slot = wrap_slot(7, [1; 32], "a", frame, b"file").unwrap();
        assert_eq!(slot_file(&slot).unwrap(), b"file");
        let mut directory = Directory::new(1);
        let info = inspect_slot(&slot, &mut directory).unwrap();
        assert_eq!((info.field, info.content), (7, [1; 32]));
        assert_eq!(info.thumbnail_rgb.len(), width * height * 3);
        [
            info.thumbnail_rgb[0],
            info.thumbnail_rgb[1],
            info.thumbnail_rgb[2],
        ]
    };
    let pixel = |pixels: &[u8], format| {
        let pitch = u32::try_from(pixels.len()).unwrap();
        first(Some(FrameRef {
            pixels,
            width: 1,
            height: 1,
            pitch,
            format,
            aspect: square,
            field: None,
        }))
    };
    let wide = 0xff12_3456_u32.to_ne_bytes();
    assert_eq!(pixel(&wide, PixelFormat::Xrgb8888), [0x12, 0x34, 0x56]);
    let orange = 0xfbe0_u16.to_ne_bytes();
    assert_eq!(pixel(&orange, PixelFormat::Rgb565), [255, 125, 0]);
    let red = 0x7c00_u16.to_ne_bytes();
    assert_eq!(pixel(&red, PixelFormat::Rgb1555), [255, 0, 0]);
    assert_eq!(first(None), [0; 3]);
}
