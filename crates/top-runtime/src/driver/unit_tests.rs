// SPDX-License-Identifier: MPL-2.0
//! A memory card that goes out and in while the game runs (ADR-0070 §2.4),
//! with the `PlayStation`.
use std::fs;

use top_host_api::DevicePath;
use top_session::{
    psx::card_id,
    save_set::{DetachReason, UnitTag},
};

use super::*;
use crate::{
    events::EventReceiver,
    launch::psx::{self, CARD_LEN, PsxStart},
    save_units::{Unit, stored},
    tests::{Scratch, VirtualClock},
};

struct Rig<'a> {
    driver: Driver<'a>,
    _events: EventReceiver,
    _commands: mpsc::Sender<Message>,
    _frames: crate::FrameReceiver,
}

fn rig<'a>(clock: &'a VirtualClock, start: &PsxStart) -> Rig<'a> {
    let (commands, inbox) = mpsc::channel();
    let (outbox, events) = crate::events::channel();
    let (video, frames) = crate::video::frames();
    let (driver, _) = setup(
        clock,
        Ok(None),
        |_| start.open(),
        Endpoints {
            input: None,
            inbox,
            outbox,
            video,
            status: Arc::default(),
            playback: PlaybackConfig::default(),
            meganet_server: None,
            content: Vec::new(),
            achievement_hook: None,
        },
        Box::<crate::NullAudioDevice>::default(),
        AudioConfig::default(),
    )
    .unwrap();
    Rig {
        driver,
        _events: events,
        _commands: commands,
        _frames: frames,
    }
}

impl Rig<'_> {
    fn insert(&mut self, unit: &Unit) -> Result<Reply, CommandError> {
        self.driver
            .command(Command::InsertUnit(Box::new(unit.clone())))
    }

    fn take(&mut self, slot: usize) {
        let event = HostEvent {
            at: None,
            kind: HostEventKind::Attach {
                path: card_id(slot).at,
                device: 0,
            },
        };
        self.driver.command(Command::Input(event)).unwrap();
    }

    /// Lets the driver write and close what is due.
    fn poll(&mut self) {
        for _ in 0..3 {
            self.driver.poll_save(Duration::ZERO).unwrap();
            self.driver.settle_save();
        }
    }

    fn in_slot(&mut self, slot: usize) -> Option<UnitTag> {
        self.driver.session.saves().unwrap().unit(card_id(slot))
    }

    /// What the guest saved last, as the end of a field reports it.
    fn write(&mut self, slot: usize, fill: u8) {
        let set = self.driver.session.saves().unwrap();
        set.confirm(card_id(slot), &vec![fill; CARD_LEN]);
    }
}

fn start(dir: &Path) -> PsxStart {
    PsxStart {
        saves: Some(dir.to_owned()),
        ..psx::tests::start()
    }
}

#[test]
fn a_card_goes_out_and_in_while_the_game_runs() {
    let dir = Scratch::new();
    let path = dir.0.join("psx-card-05050505050505050505050505050505.mcr");
    fs::write(&path, vec![1; CARD_LEN]).unwrap();
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, &start(&dir.0));
    let card = |slot| psx::card(slot, [5; 16]).unwrap();

    // The default card is in the slot, so the machine refuses this one, and its
    // file is free again.
    assert!(matches!(
        rig.insert(&card(0)),
        Err(CommandError::Input(EventError::Refused))
    ));
    rig.poll();
    rig.take(0);
    assert_eq!(rig.in_slot(0), None);
    rig.insert(&card(0)).unwrap();
    assert_eq!(rig.in_slot(0), Some(card(0).tag));
    let set = rig.driver.session.saves().unwrap();
    assert_eq!(set.image(card_id(0)), Some(&vec![1; CARD_LEN][..]));
    assert_eq!(set.detached(card_id(0)), None);
    let export = Command::ExportSave(card_id(0));
    let Reply::State(image) = rig.driver.command(export).unwrap() else {
        panic!("an export has the contents");
    };
    assert_eq!(image, vec![1; CARD_LEN]);

    // Out: the file has everything at once. In again, in the other slot.
    rig.driver.command(Command::RunField).unwrap();
    rig.take(0);
    rig.poll();
    assert_eq!(fs::read(&path).unwrap(), vec![1; CARD_LEN]);
    fs::write(&path, vec![2; CARD_LEN]).unwrap();
    rig.take(1);
    rig.insert(&card(1)).unwrap();
    let set = rig.driver.session.saves().unwrap();
    assert_eq!(set.image(card_id(1)), Some(&vec![2; CARD_LEN][..]));

    // The path is no slot.
    let elsewhere = Unit {
        at: top_host_api::SaveId {
            at: DevicePath::port(0),
            ..card_id(0)
        },
        ..psx::card(0, [6; 16]).unwrap()
    };
    assert!(matches!(
        rig.insert(&elsewhere),
        Err(CommandError::Input(EventError::Unsupported))
    ));
    rig.driver.close_saves(true).unwrap();
}

/// Why the first card has no way to its file, after everything is written.
fn detached(rig: &mut Rig<'_>) -> Option<DetachReason> {
    rig.driver.commit_saves().unwrap();
    rig.driver.session.saves().unwrap().detached(card_id(0))
}

#[test]
fn a_card_that_another_game_had_is_kept_on_the_players_word() {
    let dir = Scratch::new();
    let path = dir.0.join("psx-card-05050505050505050505050505050505.mcr");
    fs::write(&path, vec![1; CARD_LEN]).unwrap();
    let (first_clock, second_clock) = (VirtualClock::default(), VirtualClock::default());
    let mut first = rig(&first_clock, &start(&dir.0));
    let mut second = rig(&second_clock, &start(&dir.0));
    let card = psx::card(0, [5; 16]).unwrap();
    for rig in [&mut first, &mut second] {
        rig.take(0);
        rig.insert(&card).unwrap();
    }
    let keep = || Command::KeepSave(card_id(0));
    second.write(0, 3);
    second.driver.command(keep()).unwrap();
    assert_eq!(detached(&mut second), Some(DetachReason::Locked));

    first.driver.command(keep()).unwrap();
    first.driver.close_saves(true).unwrap();
    assert_eq!(fs::read(&path).unwrap(), vec![1; CARD_LEN]);
    assert!(!dir.0.join("backups").exists(), "an attached card stays");
    second.driver.command(keep()).unwrap();
    assert_eq!(detached(&mut second), None);
    assert_eq!(fs::read(&path).unwrap(), vec![3; CARD_LEN]);
    assert_eq!(fs::read_dir(dir.0.join("backups")).unwrap().count(), 1);

    let elsewhere = top_host_api::SaveId {
        at: DevicePath::port(0),
        ..card_id(0)
    };
    assert!(second.driver.command(Command::KeepSave(elsewhere)).is_err());
    second.driver.close_saves(true).unwrap();
}

/// Two games with the card in turn, and one that has it already.
#[test]
fn two_games_share_a_card() {
    let dir = Scratch::new();
    let (first_clock, second_clock) = (VirtualClock::default(), VirtualClock::default());
    let mut first = rig(&first_clock, &start(&dir.0));
    // The default cards are with the first game. The second one gets its own.
    let mut second = rig(&second_clock, &start(&dir.0));
    second.take(0);
    second.take(1);
    let card = psx::card(0, [5; 16]).unwrap();
    first.take(0);
    first.insert(&card).unwrap();
    first.write(0, 3);
    second.insert(&card).unwrap();
    let set = second.driver.session.saves().unwrap();
    assert_eq!(set.detached(card_id(0)), Some(DetachReason::Locked));
    second.take(0);
    second.driver.close_saves(true).unwrap();

    first.driver.commit_saves().unwrap();
    first.take(0);
    first.poll();
    let cards = stored(&dir.0, "psx", &crate::family::PSX_SAVES[0]).unwrap();
    assert!(cards.contains(&[5; 16]));
    let third_clock = VirtualClock::default();
    let mut third = rig(&third_clock, &start(&dir.0));
    third.take(0);
    third.insert(&card).unwrap();
    let set = third.driver.session.saves().unwrap();
    assert_eq!(
        set.detached(card_id(0)),
        None,
        "the first game let go of it"
    );
    first.driver.close_saves(true).unwrap();
    third.driver.close_saves(true).unwrap();
}
