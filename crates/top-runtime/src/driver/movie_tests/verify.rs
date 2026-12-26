// SPDX-License-Identifier: MPL-2.0
//! Playing under `IntegrityClaim::Verify` (ADR-0042 §2.11 V6): what is refused
//! before the first field, and what cannot reach the machine after it.
use top_core::{
    a5200::{Config as A5200Config, FirmwareRole},
    cartridge::{self, lynx::ResolveOptions},
    lynx::LynxConfig,
};
use top_host_api::{DebugError, EnhancementClass, wire};
use top_session::{A5200Seed, A5200Session, A7800Session, LynxInitialSaves, LynxSession};
use top_workbench::{BenchEvent, SeatImage, TaintReason};

use super::*;
use crate::movie::{SEAT, Verification, VerifyRefusal};

impl Rig<'_> {
    fn verify(&mut self, movie: &BenchMovie) -> Result<Reply, CommandError> {
        let movie = Box::new(movie.clone());
        self.movie(MovieCommand::Verify { movie })
    }

    fn verification(&self) -> Option<Verification> {
        self.driver.movie.status()?.verification
    }

    fn claimed(&mut self) -> bool {
        let gate = self.driver.session.verify_gate();
        gate.is_some_and(|gate| gate.holds_verify())
    }
}

/// Twenty turns with a pad change, a port change and a soft reset.
fn recorded() -> BenchMovie {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    rig.record();
    rig.run(4);
    rig.pad(&[Button::Left]);
    rig.run(4);
    rig.pad(&[]);
    let change = Command::SetPortDevice {
        port: 1,
        device: other_device(&mut rig),
    };
    rig.driver.command(change).unwrap();
    rig.run(4);
    let reset = HostEvent {
        at: None,
        kind: HostEventKind::Reset(ResetKind::Soft),
    };
    rig.driver.command(Command::Input(reset)).unwrap();
    rig.run(8);
    let movie = rig.stop();
    assert_eq!((movie.end, movie.log.records().len()), (20, 4));
    BenchMovie::decode(&movie.encode().unwrap()).unwrap()
}

/// What port 1 can hold and does not.
fn other_device(rig: &mut Rig<'_>) -> u32 {
    let ports = rig.driver.session.core().ports();
    let held = ports.device(1);
    let mut devices = ports.devices(1).iter().map(|device| device.id);
    devices.find(|&id| Some(id) != held).unwrap()
}

/// The movie with only the records that `keep` takes, by their index, after
/// what `add` puts at the start.
fn rewritten(
    movie: &BenchMovie,
    keep: impl Fn(usize) -> bool,
    add: impl FnOnce(&mut Recorder),
) -> BenchMovie {
    let (manifest, start) = (movie.manifest.clone(), movie.start.clone());
    let mut recorder = Recorder::new(manifest, start, ANCHOR_INTERVAL).unwrap();
    let first = movie.anchors[0].seats.clone();
    recorder.anchor(first, None).unwrap();
    add(&mut recorder);
    for turn in 0..movie.end {
        for (index, record) in movie.log.records().iter().enumerate() {
            if let Record::Input { seat, event, .. } = record
                && record.turn() == turn
                && keep(index)
            {
                recorder.input(*seat, Time::md(0), event.clone());
            }
        }
        recorder.end_turn();
    }
    let last = movie.anchors.last().unwrap().seats.clone();
    recorder.finish(Some(last)).unwrap()
}

/// The movie after a change of its manifest row, with the digest that belongs
/// to it.
fn relabelled(
    movie: &BenchMovie,
    change: impl FnOnce(&mut top_workbench::SeatManifest),
) -> BenchMovie {
    let mut movie = movie.clone();
    let Manifest::Bound { identity, seats } = &mut movie.manifest else {
        panic!("a recording is bound")
    };
    change(&mut seats[0]);
    identity.seats[0].seat = seat_identity(&seats[0]);
    movie
}

#[test]
fn a_verify_claim_refuses_the_input_roll_without_releasing_the_gate() {
    let clock = VirtualClock::default();
    let mut player = rig(&clock, reader(), None);
    player.verify(&recorded()).unwrap();
    let open = MovieCommand::Roll(crate::movie::RollCommand::Open);
    assert_eq!(refusal(player.movie(open)), MovieRefusal::Claim);
    assert!(player.claimed());
    assert_eq!(player.paused_by(), REPRODUCED);
}

#[test]
fn a_clean_movie_is_verified_and_the_claim_ends_with_it() {
    let movie = recorded();
    let clock = VirtualClock::default();
    let mut player = rig(&clock, reader(), None);
    player.verify(&movie).unwrap();
    assert!(player.claimed());
    assert_eq!(player.verification(), Some(Verification::Held));
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(player.verification(), Some(Verification::Verified));
    assert!(player.claimed());

    // Going on is live play, and the claim does not come back.
    player.run(1);
    assert_eq!((player.mode(), player.claimed()), (None, false));
    player.pad(&[Button::Up]);
    let gate = player.driver.session.verify_gate().unwrap();
    assert_eq!(
        gate.enter_verify().unwrap_err(),
        DebugError::IntegrityRequiresColdBoot
    );

    // The same movie without the claim says nothing about one.
    let mut player = rig(&clock, reader(), None);
    player.play(&movie).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!((player.verification(), player.claimed()), (None, false));
}

#[test]
fn a_2600_movie_is_verified() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, a2600::reader(), None);
    rig.record();
    rig.run(2);
    rig.pad(&[Button::Left]);
    rig.run(4);
    let movie = rig.stop();

    let mut player = self::rig(&clock, a2600::reader(), None);
    player.verify(&movie).unwrap();
    assert!(player.claimed());
    let event = Command::Input(pad(&[]));
    assert_eq!(refusal(player.driver.command(event)), MovieRefusal::Active);
    let live = player.driver.session.core().push_event(pad(&[]));
    assert_eq!(live, Err(EventError::Refused));
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(player.verification(), Some(Verification::Verified));
}

#[test]
fn each_precondition_has_its_own_refusal() {
    let movie = recorded();
    let all = |_: usize| true;
    let from_here = {
        let clock = VirtualClock::default();
        let mut rig = rig(&clock, reader(), None);
        rig.run(2);
        let system = "test".into();
        rig.movie(MovieCommand::RecordFromHere { system }).unwrap();
        rig.run(2);
        rig.stop()
    };
    let zero_turns = {
        let clock = VirtualClock::default();
        let mut rig = rig(&clock, reader(), None);
        rig.record();
        rig.stop()
    };
    let mut no_first = movie.clone();
    no_first.anchors.remove(0);
    let tainted = rewritten(&movie, all, |recorder| {
        recorder.taint(SEAT, TaintReason::DEBUGGER);
    });
    let importing = rewritten(&movie, all, |recorder| {
        recorder.bench(BenchEvent::Import {
            seat: SEAT,
            image: SeatImage(vec![1, 2, 3]),
        });
    });
    let cheating = rewritten(&movie, all, |recorder| {
        let codes = vec!["not even a code".into()];
        let kind = HostEventKind::Cheats { codes };
        recorder.input(SEAT, Time::md(0), HostEvent { at: None, kind });
    });
    let altered = relabelled(&movie, |row| {
        row.entries.push(wire::Entry {
            id: "test.overclock".into(),
            kind: wire::EntryKind::Option,
            class: EnhancementClass::MachineAltering,
            value: "2".into(),
            default: false,
            digests: Vec::new(),
        });
    });
    let other_profile = relabelled(&movie, |row| row.law.profile = "play".into());
    let mut epoch = 0;
    let other_epoch = relabelled(&movie, |row| {
        row.law.epoch += 1;
        epoch = row.law.epoch;
    });

    for (movie, expected) in [
        (from_here, MovieRefusal::Verify(VerifyRefusal::Start)),
        (
            zero_turns.clone(),
            MovieRefusal::Verify(VerifyRefusal::Empty),
        ),
        (no_first, MovieRefusal::Verify(VerifyRefusal::FirstAnchor)),
        (tainted, MovieRefusal::Verify(VerifyRefusal::Taint)),
        (importing, MovieRefusal::Verify(VerifyRefusal::Import)),
        (cheating, MovieRefusal::Verify(VerifyRefusal::Cheats)),
        (altered, MovieRefusal::Verify(VerifyRefusal::Altered)),
        (
            other_profile,
            MovieRefusal::Verify(VerifyRefusal::Profile("play".into())),
        ),
        (other_epoch, MovieRefusal::Mismatch(Mismatch::Epoch(epoch))),
    ] {
        let clock = VirtualClock::default();
        let mut player = rig(&clock, reader(), None);
        assert_eq!(refusal(player.verify(&movie)), expected);
        // Nothing was entered, and it does not play unclaimed instead.
        assert_eq!((player.mode(), player.claimed()), (None, false));
        assert_eq!(player.driver.session.cut().edge, 0);
        player.pad(&[Button::Up]);
    }

    let clock = VirtualClock::default();
    let mut late = rig(&clock, reader(), None);
    late.run(1);
    assert_eq!(refusal(late.verify(&movie)), MovieRefusal::NotAtPowerOn);

    // Zero-turn refusal carries its named reason, and the movie still plays outside the claim.
    assert_eq!(VerifyRefusal::Empty.to_string(), "nothing to verify");
    let mut player = rig(&clock, reader(), None);
    player.play(&zero_turns).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!((player.verification(), player.claimed()), (None, false));
}

#[test]
fn a_changed_log_diverges_and_ends_the_claim() {
    let movie = recorded();
    let same = rewritten(&movie, |_| true, |_| ());
    let dropped = rewritten(&movie, |index| index != 1, |_| ());
    for (movie, verified) in [(same, true), (dropped, false)] {
        let clock = VirtualClock::default();
        let mut player = rig(&clock, reader(), None);
        player.verify(&movie).unwrap();
        let event = player.paused_by();
        if verified {
            assert_eq!(event, REPRODUCED);
            continue;
        }
        assert!(matches!(event, MovieEvent::Diverged(_)), "{event:?}");
        assert_eq!(player.verification(), Some(Verification::Failed));
        assert!(!player.claimed());
        // Going on to the end does not mend it.
        let ended = player.paused_by();
        assert!(matches!(ended, MovieEvent::Ended(Outcome::Diverged { .. })));
        assert_eq!(player.verification(), Some(Verification::Failed));
    }
}

/// Without an anchor at the end nothing confirms the whole movie.
#[test]
fn an_unconfirmed_end_is_not_verified() {
    let mut movie = recorded();
    movie.anchors.pop();
    let clock = VirtualClock::default();
    let mut player = rig(&clock, reader(), None);
    player.verify(&movie).unwrap();
    assert_eq!(player.paused_by(), MovieEvent::Ended(Outcome::Unchecked));
    assert_eq!(player.verification(), Some(Verification::Failed));
    assert!(!player.claimed());
}

#[test]
fn nothing_but_the_movie_reaches_the_machine_under_the_claim() {
    let movie = recorded();
    let clock = VirtualClock::default();
    let save = |rig: &mut Rig<'_>| {
        let label = "slot".into();
        match rig.driver.command(Command::Save { label }).unwrap() {
            Reply::State(bytes) => bytes,
            other => panic!("no state: {other:?}"),
        }
    };
    let mut other = rig(&clock, reader(), None);
    other.run(2);
    let foreign = save(&mut other);

    let mut player = rig(&clock, reader(), None);
    player.verify(&movie).unwrap();
    player.run(3);
    let own = save(&mut player);
    let before = player.driver.session.state_hash().unwrap();
    let device = other_device(&mut player);

    // The driver closes its doors.
    let write = WorkspaceCommand::Write(top_host_api::AddressSpace(3), 0x1000, vec![1]);
    for command in [
        Command::Input(pad(&[Button::Up])),
        Command::SetPortDevice { port: 1, device },
        Command::Workspace(write),
        Command::UndoLoad,
    ] {
        assert_eq!(
            refusal(player.driver.command(command)),
            MovieRefusal::Active
        );
    }
    for command in [
        Command::Load(own),
        Command::Load(foreign.clone()),
        Command::Rewind { fields: 1 },
        Command::RewindHold(true),
        Command::Movie(MovieCommand::TakeOver),
    ] {
        assert_eq!(refusal(player.driver.command(command)), MovieRefusal::Claim);
    }

    // So does the session, for whoever goes past the driver.
    let session = &mut player.driver.session;
    let live = session.core().push_event(pad(&[Button::Up]));
    assert_eq!(live, Err(EventError::Refused));
    assert!(session.core().reset(ResetKind::Soft).is_err());
    assert!(session.core().ports().set_device(1, device).is_err());
    assert!(session.load_user(&foreign).is_err());

    assert_eq!(player.driver.session.state_hash().unwrap(), before);
    assert_eq!(player.verification(), Some(Verification::Held));
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(player.verification(), Some(Verification::Verified));
}

#[test]
fn stopping_a_verification_ends_the_claim() {
    let movie = recorded();
    let clock = VirtualClock::default();
    let mut player = rig(&clock, reader(), None);
    player.verify(&movie).unwrap();
    player.run(3);
    player.movie(MovieCommand::Stop).unwrap();
    assert_eq!((player.mode(), player.claimed()), (None, false));
    player.pad(&[Button::Up]);
}

/// Record a field on one machine and ask another one to verify it.
fn asked<S: RuntimeSession + 'static>(boot: impl Fn() -> S) -> MovieRefusal {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, boot(), None);
    recorder.record();
    recorder.run(1);
    let movie = recorder.stop();
    let mut player = rig(&clock, boot(), None);
    let refused = refusal(player.verify(&movie));
    assert_eq!((player.mode(), player.claimed()), (None, false));
    refused
}

#[test]
fn a_machine_without_a_gate_verifies_nothing() {
    let refused = asked(|| Pattern(TestPatternSession::new(), None));
    assert_eq!(refused, MovieRefusal::Verify(VerifyRefusal::NoGate));
}

/// These gates admit catalogued media or stock firmware only, which no test
/// here can have. Their refusal reaches the user, and nothing plays.
#[test]
fn a_machine_that_does_not_qualify_gives_the_reason_of_its_gate() {
    let refused = |refusal| match refusal {
        MovieRefusal::Verify(VerifyRefusal::Session(error)) => error,
        other => panic!("not refused by the session: {other:?}"),
    };
    let a5200 = asked(|| {
        let image = [0xea; 4096];
        let cart = cartridge::a5200::resolve(&image, None).unwrap();
        let (config, role) = (A5200Config::default(), FirmwareRole::Open);
        let seed = A5200Seed::Default;
        A5200Session::boot(&cart, config, role, None, seed, NonZeroU64::MIN).unwrap()
    });
    assert_eq!(refused(a5200), DebugError::Refused);
    let a7800 = asked(|| {
        let config = top_core::a7800::Config::default();
        A7800Session::dma_fixture(config, NonZeroU64::MIN).unwrap()
    });
    assert!(matches!(refused(a7800), DebugError::IntegrityOption(_)));
}

/// A start without the official boot ROM alters the machine, and the list of
/// the machine says so before its gate is asked.
#[test]
fn a_start_without_the_boot_rom_is_not_standard() {
    let altered = MovieRefusal::Verify(VerifyRefusal::Altered);
    let lynx = asked(|| {
        // A program of one instruction that branches to itself.
        let image = [0x80, 8, 2, 0, 0, 12, b'B', b'S', b'9', b'3', 0x80, 0xfe];
        let cart = cartridge::lynx::resolve(&image, ResolveOptions::default()).unwrap();
        let (config, saves) = (LynxConfig::default(), LynxInitialSaves::default());
        LynxSession::boot(&cart, config, None, saves, None, NonZeroU64::MIN).unwrap()
    });
    assert_eq!(lynx, altered);
    let gb = asked(|| gb::boot_dmg(&gb::rom(0, 0, 0, &[0x18, 0xfe])));
    assert_eq!(gb, altered);
}

/// Only the selection and schedule change. With an empty log the native
/// verification gate supplies a real hold without needing to route any input.
fn seat(report: top_host_api::ExecutionReport) -> Pattern {
    Pattern(
        TestPatternSession::new().with_execution(Some(report)),
        Some(Box::new(reader())),
    )
}

#[test]
fn verify_checks_live_exact_even_when_play_has_the_same_law() {
    use top_host_api::{ExecutionIdentity, ExecutionProfile, ExecutionReport};
    let clock = VirtualClock::default();
    let proved = ExecutionReport {
        selected: ExecutionProfile::Play,
        identity: ExecutionIdentity::Exact,
    };
    for recording in [ExecutionReport::EXACT, proved.clone()] {
        let mut writer = rig(&clock, seat(recording), None);
        writer.record();
        writer.run(3);
        let movie = BenchMovie::decode(&writer.stop().encode().unwrap()).unwrap();

        let mut exact = rig(&clock, seat(ExecutionReport::EXACT), None);
        exact.verify(&movie).unwrap();
        assert!(exact.claimed());
        assert_eq!(exact.paused_by(), REPRODUCED);
        assert_eq!(exact.verification(), Some(Verification::Verified));

        let mut play = rig(&clock, seat(proved.clone()), None);
        let before = play.driver.session.state_hash().unwrap();
        assert_eq!(
            refusal(play.verify(&movie)),
            MovieRefusal::Verify(VerifyRefusal::Session(DebugError::IntegrityOption(
                top_session::execution::EXACT_REQUIRED
            )))
        );
        assert_eq!((play.mode(), play.claimed()), (None, false));
        assert_eq!(play.driver.session.cut().edge, 0);
        assert_eq!(play.driver.session.state_hash().unwrap(), before);
        assert!(play.driver.movie.fresh);
        play.play(&movie).unwrap();
        assert_eq!(play.paused_by(), REPRODUCED);
    }
    assert!(crate::movie::live_seat(None, &[]).is_err());
}

#[test]
fn checked_movies_bind_schedule_data_before_the_first_turn() {
    use top_host_api::{ExecutionData, ExecutionIdentity, ExecutionProfile, ExecutionReport};
    let clock = VirtualClock::default();
    for selected in [ExecutionProfile::Play, ExecutionProfile::Fast] {
        let boot = |digest| {
            seat(ExecutionReport {
                selected,
                identity: ExecutionIdentity::Scheduled {
                    tag: "fixture-schedule",
                    version: 1,
                    parameters: vec![12],
                    data: vec![ExecutionData {
                        key: "timings",
                        version: 1,
                        sha256: [digest; 32],
                    }],
                },
            })
        };
        let mut writer = rig(&clock, boot(7), None);
        writer.record();
        writer.run(2);
        let movie = BenchMovie::decode(&writer.stop().encode().unwrap()).unwrap();
        let mut matched = rig(&clock, boot(7), None);
        assert_eq!(
            refusal(matched.verify(&movie)),
            MovieRefusal::Verify(VerifyRefusal::Profile("fixture-schedule".into()))
        );
        matched.play(&movie).unwrap();
        assert_eq!(matched.paused_by(), REPRODUCED);

        let mut changed = rig(&clock, boot(8), None);
        let before = changed.driver.session.state_hash().unwrap();
        assert_eq!(
            refusal(changed.play(&movie)),
            MovieRefusal::Mismatch(Mismatch::Entry("execution.schedule".into()))
        );
        assert_eq!(changed.driver.session.state_hash().unwrap(), before);
        assert_eq!(changed.mode(), None);
        assert!(changed.driver.movie.fresh);
    }
}

#[test]
fn unchecked_viewing_cannot_import_a_foreign_checkpoint() {
    let clock = VirtualClock::default();
    let mut writer = rig(&clock, reader(), None);
    writer.run(2);
    writer
        .movie(MovieCommand::RecordFromHere {
            system: "test".into(),
        })
        .unwrap();
    writer.run(1);
    let movie = relabelled(&writer.stop(), |seat| seat.law.epoch += 1);
    let mut player = rig(&clock, reader(), None);
    let before = player.driver.session.state_hash().unwrap();
    assert_eq!(
        refusal(player.movie(MovieCommand::Play {
            movie: Box::new(movie),
            unchecked: true,
        })),
        MovieRefusal::Unchecked
    );
    assert_eq!(player.driver.session.state_hash().unwrap(), before);
    assert_eq!(player.mode(), None);
    assert!(player.driver.movie.fresh);
}
