// SPDX-License-Identifier: MPL-2.0
//! Every save that the driver answers can be listed as a slot (#4130).
use std::num::NonZeroU64;

use super::*;
use crate::tests::VirtualClock;
use top_session::{Directory, inspect_slot};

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

/// Save after some fields, list the slot and load it again.
fn assert_listable<S: RuntimeSession + 'static>(family: &str, session: S) {
    let clock = VirtualClock::default();
    let mut driver = driver(&clock, session);
    for _ in 0..3 {
        driver.command(Command::RunField).unwrap();
    }
    let slot = save(&mut driver);
    let mut directory = Directory::new(128);
    let info = inspect_slot(&slot, &mut directory)
        .unwrap_or_else(|error| panic!("{family}: the slot cannot be listed: {error:?}"));
    assert_eq!(info.label, "Level 2", "{family}");
    let cut = driver.session.cut();
    driver.command(Command::RunField).unwrap();
    driver.command(Command::Load(slot)).unwrap();
    assert_eq!(driver.session.cut(), cut, "{family}");
}

#[test]
fn an_atari_2600_save_can_be_listed() {
    let mut rom = vec![0xea; 4096];
    rom[..3].copy_from_slice(&[0x4c, 0x00, 0xf0]);
    rom[0xffc..0xffe].copy_from_slice(&0xf000u16.to_le_bytes());
    let settings = top_session::A2600Settings::new(top_core::a2600::Config::default());
    let session = top_session::A2600Session::new(settings, rom.into(), None, NonZeroU64::MIN);
    assert_listable("Atari 2600", session.unwrap());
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
