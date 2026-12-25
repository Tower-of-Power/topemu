// SPDX-License-Identifier: MPL-2.0
//! The host's cheats after a load, an undone load and a rewind.
use super::*;
use crate::{
    launch::gba::{
        GBA_FIXED_CLOCK, GbaDesktop, GbaEntry, GbaFirmwareSource, GbaLaunchParams, GbaPresentation,
        resolve_firmware,
    },
    tests::VirtualClock,
};
use std::{cell::RefCell, num::NonZeroU64, rc::Rc};
use top_cheats::{Kind, Patch, Patches, Support, gba};
use top_content::gba::Overrides;
use top_host_api::CoreSession;

pub(super) fn driver<S: RuntimeSession + 'static>(clock: &VirtualClock, session: S) -> Driver<'_> {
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

/// A cartridge that jumps to itself.
fn advance_console() -> GbaDesktop {
    let mut rom = vec![0; 0x400];
    rom[..4].copy_from_slice(&0xeaff_fffe_u32.to_le_bytes());
    let bios = resolve_firmware(
        GbaFirmwareSource::Open,
        GbaEntry::DirectCart,
        None,
        Path::new("/nonexistent"),
    )
    .unwrap();
    let params = GbaLaunchParams {
        bios,
        overrides: Overrides::default(),
        clock: GBA_FIXED_CLOCK,
        presentation: GbaPresentation::default(),
        log_ports: false,
    };
    GbaDesktop::open(params, rom, None, None).unwrap()
}

fn save(driver: &mut Driver<'_>) -> Vec<u8> {
    let label = "slot".into();
    let Reply::State(bytes) = driver.command(Command::Save { label }).unwrap() else {
        panic!("a save did not return bytes")
    };
    bytes
}

/// The set a GBA state carries, read back in a console of its own.
fn carries_cheats(bytes: &[u8]) -> bool {
    let mut console = advance_console();
    console
        .load_user(top_session::slot_file(bytes).unwrap())
        .unwrap();
    console.session().live_cheats()
}

#[test]
fn a_restored_gba_state_runs_the_hosts_cheats_and_not_its_own() {
    let clock = VirtualClock::default();
    let mut driver = driver(&clock, advance_console());
    let on = gba::decode_list(Kind::Ram, "02000000:01").unwrap();
    let set = |driver: &mut Driver<'_>, program: &gba::Program| {
        let program = Box::new(program.clone());
        driver.command(Command::SetGbaCheats(program)).unwrap();
    };
    let field = |driver: &mut Driver<'_>| {
        driver.command(Command::RunField).unwrap();
    };

    field(&mut driver);
    let without = save(&mut driver);
    set(&mut driver, &on);
    field(&mut driver);
    let with = save(&mut driver);
    assert!(!carries_cheats(&without) && carries_cheats(&with));

    // On in the panel, off in the state.
    driver.command(Command::Load(without)).unwrap();
    field(&mut driver);
    assert!(carries_cheats(&save(&mut driver)));

    // Off in the panel, on in the state.
    set(&mut driver, &gba::Program::default());
    field(&mut driver);
    driver.command(Command::Load(with)).unwrap();
    field(&mut driver);
    assert!(!carries_cheats(&save(&mut driver)));

    // Off in the panel, on in the field a rewind goes back to.
    set(&mut driver, &on);
    for _ in 0..3 {
        field(&mut driver);
    }
    set(&mut driver, &gba::Program::default());
    field(&mut driver);
    driver.command(Command::Rewind { fields: 2 }).unwrap();
    field(&mut driver);
    assert!(!carries_cheats(&save(&mut driver)));
}

/// A session that only notes the patches it is given.
struct Noted {
    core: top_test_pattern::TestPatternSession,
    support: Support,
    sets: Rc<RefCell<Vec<Patches>>>,
}

impl RuntimeSession for Noted {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.core
    }

    fn cut(&self) -> top_host_api::Time {
        top_host_api::Time::md(0)
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::MIN
    }

    fn set_cheats(&mut self, patches: Patches) -> Support {
        self.sets.borrow_mut().push(patches);
        self.support
    }

    fn load_user(&mut self, _: &[u8]) -> Result<(), GuardError> {
        Ok(())
    }

    fn undo_user_load(&mut self) -> Result<(), StateError> {
        Ok(())
    }
}

#[test]
fn a_load_and_its_undo_send_the_accepted_patches_again() {
    let patches = Patches::from_patches([Patch::RamByte {
        address: 0x10,
        value: 5,
    }]);
    for (support, sent) in [(Support::FULL, 3), (Support::NONE, 1)] {
        let sets = Rc::default();
        let noted = Noted {
            core: top_test_pattern::TestPatternSession::new(),
            support,
            sets: Rc::clone(&sets),
        };
        let clock = VirtualClock::default();
        let mut driver = driver(&clock, noted);
        driver.command(Command::SetCheats(patches.clone())).unwrap();
        driver.command(Command::Load(Vec::new())).unwrap();
        driver.command(Command::UndoLoad).unwrap();
        assert_eq!(*sets.borrow(), vec![patches.clone(); sent]);
    }
}
