// SPDX-License-Identifier: MPL-2.0
//! Movies of one machine: recording, playing, and what is refused meanwhile.
use std::num::NonZeroU64;

use top_host_api::{CoreSession, ResetKind, Time, WorkspaceCommand};
use top_session::DebugSession;
use top_test_pattern::{EPOCH, SCHEMA, TestPatternSession};
use top_workbench::{
    ANCHOR_INTERVAL, BenchMovie, Console, Manifest, MovieStart, Outcome, Record, Recorder,
    ReplayLaw,
};

use super::*;
use crate::{
    events::EventReceiver,
    input::{Button, Control, ControlChange, Input, ScriptedInput, default_bindings},
    movie::{Mismatch, MovieCommand, MovieEvent, MovieMode, seat_identity},
    tests::{FIELD, VirtualClock, native_running},
};

mod a2600;
mod a5200;
mod a7800;
mod arcade;
mod attach;
mod channelf;
mod gb;
mod gb_link;
mod gba;
mod gba_link;
mod jag;
pub(crate) mod light;
mod lynx;
mod mcd;
mod md_compositions;
mod mixed;
mod neogeo;
mod nes;
mod ngp;
mod odyssey;
mod pce;
mod pcfx;
mod pippin;
mod registry;
mod roll;
mod sms;
mod snes;
mod verify;
mod x32;

struct Rig<'a> {
    driver: Driver<'a>,
    events: EventReceiver,
    commands: mpsc::Sender<Message>,
    _frames: crate::FrameReceiver,
}

fn rig<S: RuntimeSession + 'static>(
    clock: &VirtualClock,
    session: S,
    input: Option<Input>,
) -> Rig<'_> {
    let (commands, inbox) = mpsc::channel();
    let (outbox, events) = crate::events::channel();
    let (video, frames) = crate::video::frames();
    let (driver, _) = setup(
        clock,
        Ok(None),
        |_| Ok(session),
        Endpoints {
            input,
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
        events,
        commands,
        _frames: frames,
    }
}

impl Rig<'_> {
    fn movie(&mut self, command: MovieCommand) -> Result<Reply, CommandError> {
        self.driver.command(Command::Movie(command))
    }

    fn record(&mut self) {
        let system = "test".into();
        self.movie(MovieCommand::RecordFromPowerOn { system })
            .unwrap();
    }

    fn stop(&mut self) -> BenchMovie {
        match self.movie(MovieCommand::Stop).unwrap() {
            Reply::Movie(movie) => *movie,
            other => panic!("no movie: {other:?}"),
        }
    }

    fn play(&mut self, movie: &BenchMovie) -> Result<Reply, CommandError> {
        let movie = Box::new(movie.clone());
        let unchecked = false;
        self.movie(MovieCommand::Play { movie, unchecked })
    }

    fn run(&mut self, fields: usize) {
        for _ in 0..fields {
            self.driver.command(Command::RunField).unwrap();
        }
    }

    fn pad(&mut self, buttons: &[Button]) {
        self.driver.command(Command::Input(pad(buttons))).unwrap();
    }

    fn mode(&self) -> Option<MovieMode> {
        self.driver.movie.status().map(|status| status.mode)
    }

    /// Run until the playback pauses.
    fn paused_by(&mut self) -> MovieEvent {
        for _ in 0..3000 {
            self.run(1);
            while let Ok(event) = self.events.try_recv() {
                if let Event::Movie(event) = event {
                    return event;
                }
            }
        }
        panic!("the playback did not pause")
    }
}

fn pad(buttons: &[Button]) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Pad {
            port: 0,
            buttons: buttons.iter().fold(0, |mask, &b| mask | 1 << (b as u8)),
        },
    }
}

fn refusal(result: Result<Reply, CommandError>) -> MovieRefusal {
    match result {
        Err(CommandError::Movie(refusal)) => refusal,
        other => panic!("not refused by the movie: {other:?}"),
    }
}

/// A machine whose memory depends on when each button was held.
fn reader() -> DebugSession {
    native_running(&[
        0x13, 0xfc, 0x00, 0x40, 0x00, 0xa1, 0x00, 0x09, // move.b #$40,$a10009
        0x13, 0xfc, 0x00, 0x40, 0x00, 0xa1, 0x00, 0x03, // move.b #$40,$a10003
        0x70, 0x00, // moveq #0,d0
        0x72, 0x00, // moveq #0,d1
        0x10, 0x39, 0x00, 0xa1, 0x00, 0x03, // move.b $a10003,d0
        0xe3, 0x99, // rol.l #1,d1
        0xd2, 0x80, // add.l d0,d1
        0x23, 0xc1, 0x00, 0xff, 0x00, 0x00, // move.l d1,$ff0000
        0x60, 0xee, // bra.s to the move.b
    ])
}

fn held_left() -> Input {
    let mut script = ScriptedInput::default();
    let control = Control::Gamepad(0, Button::Left);
    for (field, pressed) in [(3, true), (9, false)] {
        script.push(field, ControlChange { control, pressed });
    }
    Input::new(script, default_bindings())
}

/// The outcome of a movie on a new machine, or what paused it before the end.
fn replay(movie: &BenchMovie, exact: bool) -> MovieEvent {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), Some(held_left()));
    if exact {
        let native = rig.driver.session.presenter_session().unwrap();
        native.benchmark_execution(true, Some(7));
    }
    rig.play(movie).unwrap();
    rig.paused_by()
}

const REPRODUCED: MovieEvent = MovieEvent::Ended(Outcome::Reproduced);

#[test]
fn a_recording_from_power_on_replays_under_play_and_exact() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), Some(held_left()));
    rig.record();
    rig.run(12);
    let reset = HostEvent {
        at: None,
        kind: HostEventKind::Reset(ResetKind::Soft),
    };
    rig.driver.command(Command::Input(reset.clone())).unwrap();
    rig.run(8);
    assert_eq!(rig.mode(), Some(MovieMode::Recording));
    let movie = rig.stop();
    assert_eq!(rig.mode(), None);
    assert_eq!(movie.end, 20);
    assert_eq!(movie.anchors.len(), 2);
    assert!(
        movie
            .log
            .records()
            .iter()
            .all(|record| { matches!(record, Record::Input { event, .. } if event.at.is_none()) })
    );
    assert!(movie.log.records().iter().any(|record| {
        matches!(record, Record::Input { turn: 12, event, .. } if *event == reset)
    }));

    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    assert_eq!(replay(&movie, false), REPRODUCED);
    assert_eq!(replay(&movie, true), REPRODUCED);
}

/// The turn on which a movie ends runs no field, so it makes up for none.
#[test]
fn the_end_of_a_movie_is_not_a_made_up_field() {
    let clock = VirtualClock::default();
    let mut first = rig(&clock, reader(), None);
    first.record();
    first.run(4);
    let movie = first.stop();

    let mut rig = rig(&clock, reader(), None);
    rig.play(&movie).unwrap();
    rig.run(4);
    let driver = &mut rig.driver;
    let refresh = top_host_api::Ratio {
        numerator: 60,
        denominator: NonZeroU64::MIN,
    };
    driver.refresh = Some(refresh);
    driver.command(Command::Resume).unwrap();
    assert_eq!(driver.status.pacing, PacingMode::Vsync);
    for _ in 0..16 {
        driver.vsync.ran(Duration::from_millis(2));
    }
    let content = driver.status.content_rate.unwrap();
    // The third present comes one refresh late.
    for refreshes in [1, 2, 4] {
        let at = Duration::from_nanos(refreshes * 1_000_000_000 / 60);
        let counts = &mut driver.io.video.refresh;
        driver.vsync.refreshed(at, refresh, content, counts);
    }
    assert!(driver.vsync.owes_field(clock.now()));
    let field = driver.field;
    assert!(!driver.make_up_field(clock.now()), "the machine paused");
    assert!(driver.status.paused);
    assert_eq!(driver.field, field);
    let counts = driver.io.video.refresh;
    assert_eq!((counts.missed, counts.made_up), (1, 0));
}

#[test]
fn a_dropped_or_reordered_record_diverges() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    rig.record();
    rig.run(4);
    rig.pad(&[Button::Up]);
    rig.pad(&[Button::Left]);
    rig.run(4);
    rig.pad(&[]);
    rig.run(4);
    let movie = rig.stop();
    assert_eq!(movie.log.records().len(), 3);
    assert_eq!(replay(&movie, false), REPRODUCED);

    // The same movie with these records, each at its own turn.
    let with = |order: &[usize]| {
        let (manifest, start) = (movie.manifest.clone(), movie.start.clone());
        let mut recorder = Recorder::new(manifest, start, ANCHOR_INTERVAL).unwrap();
        for turn in 0..movie.end {
            for &index in order {
                let record = &movie.log.records()[index];
                if let Record::Input { seat, event, .. } = record
                    && record.turn() == turn
                {
                    recorder.input(*seat, Time::md(0), event.clone());
                }
            }
            recorder.end_turn();
        }
        let last = movie.anchors.last().unwrap().seats.clone();
        recorder.finish(Some(last)).unwrap()
    };
    assert_eq!(replay(&with(&[0, 1, 2]), false), REPRODUCED);
    for order in [&[0, 1][..], &[1, 0, 2][..]] {
        assert!(matches!(
            replay(&with(order), false),
            MovieEvent::Diverged(divergence) if divergence.at.turns == 12
        ));
    }
}

#[test]
fn a_recording_from_here_holds_its_start() {
    let clock = VirtualClock::default();
    let mut first = rig(&clock, reader(), None);
    first.pad(&[Button::Down]);
    first.run(5);
    let system = "test".into();
    first
        .movie(MovieCommand::RecordFromHere { system })
        .unwrap();
    first.run(3);
    first.pad(&[]);
    first.run(3);
    let movie = first.stop();
    assert!(matches!(&movie.start, MovieStart::Cut(file) if file.turns == 5));
    assert_eq!(movie.end, 11);
    assert_eq!(replay(&movie, false), REPRODUCED);
}

#[test]
fn going_back_rerecords_and_the_result_replays() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    rig.run(3);
    let system = "test".into();
    rig.movie(MovieCommand::RecordFromHere { system }).unwrap();
    let start = rig.driver.session.cut();
    // The fields before the movie are not on its timeline.
    assert!(rig.driver.command(Command::Rewind { fields: 1 }).is_err());
    assert_eq!(rig.driver.session.cut(), start);

    rig.pad(&[Button::Left]);
    rig.run(4);
    rig.pad(&[Button::Down]);
    rig.run(4);
    // One hold of several fields is one rerecord.
    rig.driver.command(Command::Rewind { fields: 1 }).unwrap();
    rig.driver.command(Command::Rewind { fields: 5 }).unwrap();
    let status = rig.driver.movie.status().unwrap();
    assert_eq!((status.turn, status.rerecords), (5, 1));
    rig.pad(&[Button::Up]);
    rig.run(6);

    let movie = rig.stop();
    assert_eq!(movie.end, 11);
    let input = |record: &&Record| matches!(record, Record::Input { .. });
    assert_eq!(movie.log.records().iter().filter(input).count(), 2);
    for exact in [false, true] {
        assert_eq!(replay(&movie, exact), REPRODUCED);
    }
}

#[test]
fn only_a_state_of_the_timeline_loads_during_a_recording() {
    let save = |rig: &mut Rig<'_>| {
        let label = "slot".into();
        match rig.driver.command(Command::Save { label }).unwrap() {
            Reply::State(bytes) => bytes,
            other => panic!("no state: {other:?}"),
        }
    };
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    rig.run(2);
    let foreign = save(&mut rig);
    let system = "test".into();
    rig.movie(MovieCommand::RecordFromHere { system }).unwrap();
    rig.pad(&[Button::Left]);
    rig.run(3);
    let own = save(&mut rig);
    rig.pad(&[Button::Down]);
    rig.run(3);

    let cut = rig.driver.session.cut();
    let refused = rig.driver.command(Command::Load(foreign));
    assert_eq!(refusal(refused), MovieRefusal::OffTimeline);
    assert_eq!(rig.driver.session.cut(), cut);

    rig.driver.command(Command::Load(own.clone())).unwrap();
    let status = rig.driver.movie.status().unwrap();
    assert_eq!((status.turn, status.rerecords), (5, 1));
    rig.pad(&[Button::Up]);
    rig.run(4);
    let movie = rig.stop();
    assert_eq!(movie.end, 9);
    assert_eq!(replay(&movie, false), REPRODUCED);

    // While playing, the same file and the rewind are seeks.
    let mut player = self::rig(&clock, reader(), None);
    player.play(&movie).unwrap();
    player.run(3);
    player
        .driver
        .command(Command::Rewind { fields: 2 })
        .unwrap();
    assert_eq!(player.driver.movie.status().unwrap().turn, 3);
    player.run(5);
    player.driver.command(Command::Load(own)).unwrap();
    assert_eq!(player.driver.movie.status().unwrap().turn, 5);
    assert_eq!(player.paused_by(), REPRODUCED);
}

/// The picture and the label of a save are not part of the movie. Either form
/// of the file goes back to its place.
#[test]
fn a_recording_knows_the_file_in_a_save_and_not_its_envelope() {
    let clock = VirtualClock::default();
    let mut rig = pattern(&clock);
    rig.record();
    rig.run(3);
    let label = "slot".into();
    let Reply::State(slot) = rig.driver.command(Command::Save { label }).unwrap() else {
        panic!("no state")
    };
    let file = top_session::slot_file(&slot).unwrap().to_vec();
    assert_ne!(file, slot);
    for bytes in [slot, file] {
        rig.run(2);
        rig.driver.command(Command::Load(bytes)).unwrap();
        assert_eq!(rig.driver.movie.status().unwrap().turn, 3);
    }
}

#[test]
fn a_take_over_cuts_the_movie_and_counts_a_rerecord() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    rig.record();
    rig.run(4);
    rig.pad(&[Button::Up]);
    rig.run(16);
    let movie = rig.stop();

    let mut second = self::rig(&clock, reader(), None);
    second.play(&movie).unwrap();
    second.run(10);
    second.movie(MovieCommand::TakeOver).unwrap();
    second.pad(&[Button::Left]);
    second.run(5);
    let extended = second.stop();
    assert_eq!(extended.end, 15);
    assert_eq!(extended.log.records().len(), 2);
    assert_eq!(extended.counters.as_ref().unwrap().rerecords, 1);
    assert_eq!(replay(&extended, false), REPRODUCED);
}

#[test]
fn a_port_change_is_recorded_and_played() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    let port = 0;
    let ports = rig.driver.session.core().ports();
    let before = ports.device(port);
    let other = ports
        .devices(port)
        .iter()
        .map(|entry| entry.id)
        .find(|id| Some(*id) != before)
        .unwrap();
    let change = || Command::SetPortDevice {
        port,
        device: other,
    };
    rig.record();
    rig.run(3);
    rig.driver.command(change()).unwrap();
    rig.run(3);
    let movie = rig.stop();
    assert_eq!(movie.log.records().len(), 1);
    assert_eq!(replay(&movie, false), REPRODUCED);

    let mut player = self::rig(&clock, reader(), None);
    player.play(&movie).unwrap();
    player.run(1);
    assert_eq!(
        refusal(player.driver.command(change())),
        MovieRefusal::Active
    );
    assert_eq!(player.paused_by(), REPRODUCED);
    let ports = player.driver.session.core().ports();
    assert_eq!(ports.device(port), Some(other));
}

#[test]
fn cheats_are_recorded_and_follow_the_place_in_the_log() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    let patches = top_cheats::Patches::from_patches([top_cheats::Patch::RamByte {
        address: 0xff_0010,
        value: 5,
    }]);
    let change = || Command::SetCheats(patches.clone());
    rig.record();
    rig.run(3);
    let label = "slot".into();
    let Reply::State(before) = rig.driver.command(Command::Save { label }).unwrap() else {
        panic!("no state")
    };
    rig.driver.command(change()).unwrap();
    rig.run(3);
    let list = crate::movie::Cheats::Patches(patches.clone());
    assert_eq!(rig.driver.movie.cheats(), Some(list));

    rig.driver.load_state(&before).unwrap();
    assert_eq!(
        rig.driver.session.enabled_cheats(),
        Some(&top_cheats::Patches::default())
    );
    rig.driver.command(change()).unwrap();
    rig.run(3);
    let movie = rig.stop();
    assert_eq!(movie.log.records().len(), 1);
    assert_eq!(replay(&movie, false), REPRODUCED);

    let mut player = self::rig(&clock, reader(), None);
    player.play(&movie).unwrap();
    player.run(1);
    assert_eq!(
        refusal(player.driver.command(change())),
        MovieRefusal::Active
    );
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(player.driver.session.enabled_cheats(), Some(&patches));
}

#[test]
fn commands_that_the_log_cannot_hold_are_refused() {
    let closed = || {
        [
            Command::UndoLoad,
            Command::ImportCdBram(Vec::new()),
            Command::SetIntegrityMode(true),
        ]
    };
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    rig.record();
    rig.run(2);
    for command in closed() {
        assert_eq!(refusal(rig.driver.command(command)), MovieRefusal::Active);
    }
    // A saved state is not a change.
    let label = "slot".into();
    rig.driver.command(Command::Save { label }).unwrap();
    rig.driver.movie.turn = crate::movie::Turn::Open;
    let event = Command::Input(pad(&[]));
    assert_eq!(
        refusal(rig.driver.command(event)),
        MovieRefusal::InsideField
    );
    rig.driver.movie.turn = crate::movie::Turn::Complete;
    rig.run(2);
    let movie = rig.stop();
    assert_eq!(replay(&movie, false), REPRODUCED);
    // This machine has run.
    assert_eq!(refusal(rig.play(&movie)), MovieRefusal::NotAtPowerOn);

    let mut player = self::rig(&clock, reader(), None);
    player.play(&movie).unwrap();
    player.run(1);
    for command in closed().into_iter().chain([Command::Input(pad(&[]))]) {
        assert_eq!(
            refusal(player.driver.command(command)),
            MovieRefusal::Active
        );
    }
    assert_eq!(player.paused_by(), REPRODUCED);
    assert_eq!(player.mode(), Some(MovieMode::Ended));
    // Going on ends the playback.
    player.run(1);
    assert_eq!(player.mode(), None);
}

#[test]
fn a_refused_command_leaves_the_playback_where_it_was() {
    let event = |kind| Command::Input(HostEvent { at: None, kind });
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), Some(held_left()));
    rig.record();
    rig.run(12);
    let movie = rig.stop();

    let mut player = self::rig(&clock, reader(), Some(held_left()));
    player.play(&movie).unwrap();
    player.run(5);
    let seen = |player: &mut Rig<'_>| {
        let turn = player.driver.movie.status().unwrap().turn;
        (turn, gb::state(player))
    };
    let before = seen(&mut player);
    for command in [
        Command::Input(pad(&[Button::Start])),
        event(HostEventKind::Reset(ResetKind::Soft)),
        event(HostEventKind::Reset(ResetKind::PowerOn)),
        event(HostEventKind::Option {
            key: "a".into(),
            value: "b".into(),
        }),
        event(HostEventKind::DiscEjected(true)),
        event(HostEventKind::DiscIndex(0)),
        Command::SetPortDevice { port: 0, device: 1 },
        Command::Palette(top_session::PaletteEdit::ResetLocks),
        Command::SwipeGbaCards(Vec::new()),
        Command::ImportPceSave(top_session::pce::PceSaveStore::Bram, Vec::new()),
        Command::NeoGeoCabinet(crate::NeoGeoCabinetAction::Coin1),
    ] {
        let name = format!("{command:?}");
        assert_eq!(
            refusal(player.driver.command(command)),
            MovieRefusal::Active,
            "{name}"
        );
        assert_eq!(seen(&mut player), before, "{name}");
    }
    // The controls of the desk are taken, but the log feeds the machine.
    let desk = Command::Console(crate::input::ConsoleAction::GameReset);
    player.driver.command(desk).unwrap();
    assert_eq!(seen(&mut player), before);
    assert_eq!(player.paused_by(), REPRODUCED);
}

#[test]
fn the_status_says_whether_a_recording_can_start() {
    use crate::movie::RecordOffer;

    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    let mut offer = |command: Option<Command>| {
        if let Some(command) = command {
            rig.driver.command(command).unwrap();
        }
        rig.driver.debug_status();
        rig.driver.publish_status();
        rig.driver.status.record_offer
    };
    assert_eq!(offer(None), RecordOffer::Ready);
    let patch = top_cheats::Patch::RamByte {
        address: 0xff_0010,
        value: 5,
    };
    let cheats = top_cheats::Patches::from_patches([patch]);
    assert_eq!(offer(Some(Command::SetCheats(cheats))), RecordOffer::Cheats);
    let none = top_cheats::Patches::default();
    // What the cheat wrote stays, so the machine is not the stock one again.
    let off = Command::SetCheats(none);
    assert_eq!(offer(Some(off)), RecordOffer::Modified);
    let system = "test".into();
    assert_eq!(
        refusal(rig.movie(MovieCommand::RecordFromHere { system })),
        MovieRefusal::Modified
    );
}

#[test]
fn a_session_under_a_claim_records_from_power_on() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    rig.driver.command(Command::SetIntegrityMode(true)).unwrap();
    rig.record();
    // A claim refuses single fields, so they run as in a game that plays.
    rig.driver.run(false);
    rig.driver.run(false);
    assert_eq!(replay(&rig.stop(), false), REPRODUCED);
}

#[test]
fn a_debugger_write_taints_the_recording_and_is_refused_while_playing() {
    let write = || {
        Command::Workspace(WorkspaceCommand::Write(
            // Work RAM.
            top_host_api::AddressSpace(3),
            0x1000,
            vec![1],
        ))
    };
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    rig.record();
    rig.run(3);
    rig.driver.command(write()).unwrap();
    rig.driver.debug_status();
    rig.run(3);
    assert!(rig.driver.movie.status().unwrap().tainted);
    let movie = rig.stop();
    assert!(matches!(
        movie.log.records(),
        [Record::Taint { turn: 3, .. }]
    ));
    let system = "test".into();
    assert_eq!(
        refusal(rig.movie(MovieCommand::RecordFromHere { system })),
        MovieRefusal::Modified
    );
    assert_eq!(replay(&movie, false), MovieEvent::Ended(Outcome::Unchecked));

    let mut player = self::rig(&clock, reader(), None);
    player.play(&movie).unwrap();
    assert_eq!(
        refusal(player.driver.command(write())),
        MovieRefusal::Active
    );
}

/// The test pattern, which ignores its input and is fast.
struct Pattern(TestPatternSession, Option<Box<DebugSession>>);

impl RuntimeSession for Pattern {
    fn verify_gate(&mut self) -> Option<&mut dyn top_session::VerifyGate> {
        self.1.as_deref_mut()?.verify_gate()
    }
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.0
    }
    fn cut(&self) -> Time {
        let fields = self.0.memory().view(0).unwrap().try_into().unwrap();
        Time::md(u64::from_be_bytes(fields) * FIELD)
    }
    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(60 * FIELD).unwrap()
    }
    fn state_hash(&mut self) -> Result<u64, StateError> {
        Ok(self.0.state_hash())
    }
    fn replay_law(&mut self) -> Option<ReplayLaw> {
        Some(ReplayLaw {
            core: "pattern".into(),
            profile: self.0.execution()?.identity.tag().into(),
            epoch: EPOCH,
            schema: SCHEMA,
            field_cut: 0,
        })
    }
    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        Some(vec![Console::default()])
    }
}

fn pattern(clock: &VirtualClock) -> Rig<'_> {
    rig(clock, Pattern(TestPatternSession::new(), None), None)
}

#[test]
fn a_playback_stops_at_the_first_anchor_that_differs() {
    let clock = VirtualClock::default();
    let mut rig = pattern(&clock);
    rig.record();
    rig.run(1205);
    let mut movie = rig.stop();
    let turns: Vec<_> = movie.anchors.iter().map(|anchor| anchor.at.turns).collect();
    assert_eq!(turns, [0, 600, 1200, 1205]);

    let mut player = pattern(&clock);
    player.play(&movie).unwrap();
    assert_eq!(player.paused_by(), REPRODUCED);

    movie.anchors[1].seats[0].as_mut().unwrap().state ^= 1;
    let mut player = pattern(&clock);
    player.play(&movie).unwrap();
    let MovieEvent::Diverged(divergence) = player.paused_by() else {
        panic!("no divergence")
    };
    assert_eq!(divergence.at.turns, 600);
    assert_eq!(divergence.last_match, Some(movie.anchors[0].at));
    assert_eq!(player.driver.field, 600);
    // The user goes on without comparing.
    let diverged = Outcome::Diverged { turn: 600 };
    assert_eq!(player.paused_by(), MovieEvent::Ended(diverged));
}

fn fast_tdo(clock: &VirtualClock) -> Rig<'_> {
    use top_core::tdo::{ROM_LEN, TdoConfig, TdoExecutionProfile, TdoFirmware};

    let board = top_session::TdoSession::boot(
        TdoConfig::default().with_execution(TdoExecutionProfile::Play),
        TdoFirmware::synthetic(vec![0; ROM_LEN].into_boxed_slice(), None).unwrap(),
        None,
        NonZeroU64::MIN,
        None,
    )
    .unwrap();
    rig(clock, crate::TdoRuntimeSession::from(board), None)
}

#[test]
fn fast_board_refuses_debugger_and_gdb_but_allows_user_pause() {
    let clock = VirtualClock::default();
    let mut player = fast_tdo(&clock);
    let driver = &mut player.driver;
    let before = driver.session.cut();
    driver.command(Command::UserPause).unwrap();
    assert!(matches!(
        driver.probe(),
        Err(CommandError::Debug(DebugError::Refused))
    ));
    assert!(matches!(
        driver.start_gdb(([127, 0, 0, 1], 0).into(), crate::gdb::GdbConfig::default()),
        Err(CommandError::Debug(DebugError::Refused))
    ));
    assert!(driver.live_gdb.is_none());
    assert_eq!(driver.session.cut(), before);
}

#[test]
fn fast_board_refuses_record_checked_and_unchecked_playback_before_mutation() {
    let clock = VirtualClock::default();
    let mut recorder = pattern(&clock);
    recorder.record();
    recorder.run(1);
    let movie = recorder.stop();
    let mut player = fast_tdo(&clock);
    let before = player.driver.session.cut();
    let record = MovieCommand::RecordFromPowerOn {
        system: "tdo".into(),
    };
    assert_eq!(refusal(player.movie(record)), MovieRefusal::CannotRecord);
    let roll = MovieCommand::Roll(crate::movie::RollCommand::Open);
    assert_eq!(refusal(player.movie(roll)), MovieRefusal::CannotRecord);
    let bind = MovieCommand::Bind {
        movie: Box::new(movie.clone()),
        system: "tdo".into(),
    };
    assert_eq!(refusal(player.movie(bind)), MovieRefusal::CannotRecord);
    for unchecked in [false, true] {
        let play = MovieCommand::Play {
            movie: Box::new(movie.clone()),
            unchecked,
        };
        assert_eq!(refusal(player.movie(play)), MovieRefusal::CannotRecord);
        assert_eq!(player.mode(), None);
        assert_eq!(player.driver.session.cut(), before);
    }
}

#[test]
fn another_law_plays_only_unchecked() {
    let clock = VirtualClock::default();
    let mut rig = pattern(&clock);
    rig.record();
    rig.run(3);
    let mut movie = rig.stop();
    let Manifest::Bound { identity, seats } = &mut movie.manifest else {
        panic!("a recording is bound")
    };
    seats[0].law.epoch += 1;
    identity.seats[0].seat = seat_identity(&seats[0]);

    let mut player = pattern(&clock);
    assert_eq!(
        refusal(player.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Epoch(EPOCH + 1))
    );
    let movie = Box::new(movie);
    let unchecked = true;
    player
        .movie(MovieCommand::Play { movie, unchecked })
        .unwrap();
    assert_eq!(player.paused_by(), MovieEvent::Ended(Outcome::Unchecked));
}

#[test]
fn an_unbound_movie_plays_after_it_was_bound() {
    let clock = VirtualClock::default();
    let mut rig = pattern(&clock);
    rig.record();
    rig.run(3);
    let recorded = rig.stop();
    let mut unbound = BenchMovie::new(Manifest::Unbound, recorded.start.clone());
    unbound.end = recorded.end;

    let mut player = pattern(&clock);
    assert_eq!(refusal(player.play(&unbound)), MovieRefusal::Binding);
    let command = MovieCommand::Bind {
        movie: Box::new(unbound),
        system: "test".into(),
    };
    let Reply::Movie(bound) = player.movie(command).unwrap() else {
        panic!("no movie")
    };
    assert_eq!(bound.manifest, recorded.manifest);
    player.play(&bound).unwrap();
    assert_eq!(player.paused_by(), MovieEvent::Ended(Outcome::Unchecked));
}

/// ADR-0068 section 2.3, F3: the way back is the newest capture from before
/// the run, and the movie ends at the last cut without the input of the run.
#[test]
fn a_run_under_a_wrong_float_mode_leaves_no_trace() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    rig.record();
    rig.pad(&[Button::Left]);
    rig.run(5);
    let good = rig.driver.session.cut();
    let fields = rig.driver.status.rewind_fields;
    assert!(fields > 0);
    let posted = rig.driver.status.pictures.posted;
    assert!(posted > 0);
    assert!(!rig.driver.pcm.is_empty());
    while rig.events.try_recv().is_ok() {}

    rig.pad(&[Button::Down]);
    rig.driver.spoiled_run = Some(super::wrong_float_mode_stop(false));
    rig.run(1);
    let stopped = |event| matches!(event, Event::Stopped(stop) if stop.wrong_float_mode());
    assert!(std::iter::from_fn(|| rig.events.try_recv().ok()).any(stopped));
    assert!(rig.driver.status.paused);
    assert_eq!(rig.driver.status.rewind_fields, fields);
    assert_eq!(rig.driver.status.pictures.posted, posted);
    assert!(rig.driver.pcm.is_empty());
    assert!(rig.driver.status.digests.is_none());
    assert_eq!(rig.driver.movie.status().unwrap().turn, 5);

    rig.driver.command(Command::Rewind { fields: 1 }).unwrap();
    assert!(rig.driver.session.cut().edge <= good.edge);
    rig.run(2);
    let movie = rig.stop();
    let input = |record: &&Record| matches!(record, Record::Input { .. });
    assert_eq!(movie.log.records().iter().filter(input).count(), 1);
    assert_eq!(replay(&movie, false), REPRODUCED);
}

#[test]
fn a_movie_stopped_after_a_wrong_float_mode_is_a_shorter_valid_one() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    rig.record();
    rig.pad(&[Button::Left]);
    rig.run(5);
    rig.pad(&[Button::Down]);
    rig.driver.spoiled_run = Some(super::wrong_float_mode_stop(true));
    rig.run(1);
    let movie = rig.stop();
    assert_eq!(movie.end, 5);
    let input = |record: &&Record| matches!(record, Record::Input { .. });
    assert_eq!(movie.log.records().iter().filter(input).count(), 1);
    // The machine cannot be trusted to give the hash of the last cut, so the
    // movie has no anchor there and its playback claims nothing.
    assert_eq!(replay(&movie, false), MovieEvent::Ended(Outcome::Unchecked));
}

/// A refusal at the entry of a run leaves a good machine that already has the
/// input of the turn, and the movie does not.
#[test]
fn a_movie_that_goes_on_after_a_wrong_float_mode_claims_nothing() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    rig.record();
    rig.run(5);
    rig.pad(&[Button::Down]);
    rig.driver.spoiled_run = Some(super::wrong_float_mode_stop(false));
    rig.run(1);
    assert!(!rig.driver.movie.status().unwrap().tainted);
    rig.run(2);
    assert!(rig.driver.movie.status().unwrap().tainted);
    let movie = rig.stop();
    assert_eq!(replay(&movie, false), MovieEvent::Ended(Outcome::Unchecked));
}

/// `with_probe` on a paused rig.
fn probe<T: Send + 'static>(
    rig: &mut Rig<'_>,
    operation: impl FnOnce(&mut dyn top_host_api::Probe) -> T + Send + 'static,
) -> Result<T, CommandError> {
    let (send, receive) = mpsc::channel();
    let operation = Box::new(move |probe: Result<&mut dyn top_host_api::Probe, _>| {
        send.send(probe.map(operation)).unwrap();
    });
    rig.commands.send(Message::Debug(operation)).unwrap();
    rig.driver.admit_commands();
    receive.recv().unwrap()
}

#[test]
fn a_state_saved_during_a_playback_seeks_and_a_stop_inside_a_field_is_not_a_turn() {
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), Some(held_left()));
    rig.record();
    rig.run(12);
    let movie = rig.stop();

    let mut player = self::rig(&clock, reader(), None);
    player.play(&movie).unwrap();
    // Between two inputs of the movie.
    player.run(5);
    let label = "slot".into();
    let Reply::State(saved) = player.driver.command(Command::Save { label }).unwrap() else {
        panic!("no state")
    };
    let cut = player.driver.session.cut();
    player.run(5);

    // An instruction into the field, which the next run completes.
    let turn = |rig: &Rig<'_>| rig.driver.movie.status().unwrap().turn;
    let master = top_session::M68K;
    let step = Command::Step(top_host_api::StepUnit::Instruction { master });
    player.driver.command(step).unwrap();
    player.driver.run(true);
    assert!(player.driver.movie.turn_open());
    assert_eq!(turn(&player), 10);
    let load = |rig: &mut Rig<'_>| rig.driver.command(Command::Load(saved.clone()));
    assert_eq!(refusal(load(&mut player)), MovieRefusal::InsideField);
    player.run(1);
    assert_eq!(turn(&player), 11);

    load(&mut player).unwrap();
    assert_eq!((turn(&player), player.driver.session.cut()), (5, cut));
    assert_eq!(player.paused_by(), REPRODUCED);

    // Another playback did not save it.
    let mut player = self::rig(&clock, reader(), None);
    player.play(&movie).unwrap();
    player.run(1);
    assert_eq!(refusal(load(&mut player)), MovieRefusal::OffTimeline);
}

#[test]
fn a_probe_reads_a_playback_and_its_write_ends_the_comparison() {
    // Work RAM, where `reader` keeps its sum.
    let ram = top_host_api::AddressSpace(3);
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), Some(held_left()));
    rig.record();
    rig.run(12);
    let movie = rig.stop();

    let mut player = self::rig(&clock, reader(), None);
    player.play(&movie).unwrap();
    player.run(5);
    let read = |rig: &mut Rig<'_>| {
        probe(rig, move |probe| {
            let mut bytes = [0; 4];
            probe.peek(ram, 0, &mut bytes).unwrap();
            bytes
        })
        .unwrap()
    };
    let before = read(&mut player);
    assert_ne!(before, [0; 4]);
    player.run(1);
    assert_ne!(read(&mut player), before);
    let status = player.driver.movie.status().unwrap();
    assert_eq!((status.turn, status.last_match), (6, Some(0)));
    assert!(!status.unchecked);
    assert_eq!(player.paused_by(), REPRODUCED);
    // A write after the end is of the live game, and takes nothing back.
    probe(&mut player, move |probe| {
        probe.edit_memory(ram, 0x1000, &[1])
    })
    .unwrap()
    .unwrap();
    let status = player.driver.movie.status().unwrap();
    assert_eq!(status.outcome, Some(Outcome::Reproduced));
    assert_eq!(status.last_match, Some(12));

    let mut player = self::rig(&clock, reader(), None);
    player.play(&movie).unwrap();
    player.run(5);
    probe(&mut player, move |probe| {
        probe.edit_memory(ram, 0x1000, &[1])
    })
    .unwrap()
    .unwrap();
    assert!(player.driver.movie.status().unwrap().unchecked);
    assert_eq!(player.paused_by(), MovieEvent::Ended(Outcome::Unchecked));
}

#[test]
fn a_write_counts_after_a_cheat_of_the_movie_and_so_does_a_freeze() {
    const RAM: top_host_api::AddressSpace = top_host_api::AddressSpace(3);
    let clock = VirtualClock::default();
    let mut rig = rig(&clock, reader(), None);
    let cheats = top_cheats::Patches::from_patches([top_cheats::Patch::RamByte {
        address: 0xff_0010,
        value: 5,
    }]);
    rig.record();
    rig.driver.command(Command::SetCheats(cheats)).unwrap();
    rig.run(6);
    let movie = rig.stop();

    let changes: [fn(&mut dyn top_host_api::Probe); 2] = [
        |probe| probe.edit_memory(RAM, 0x1000, &[1]).unwrap(),
        |probe| {
            probe.add_freeze(RAM, 0x1000, 1).unwrap();
        },
    ];
    for change in changes {
        let mut player = self::rig(&clock, reader(), None);
        player.play(&movie).unwrap();
        player.run(3);
        for _ in 0..2 {
            probe(&mut player, |probe| probe.peek(RAM, 0, &mut [0; 4]))
                .unwrap()
                .unwrap();
            assert!(!player.driver.movie.status().unwrap().unchecked);
        }
        probe(&mut player, change).unwrap();
        assert!(player.driver.movie.status().unwrap().unchecked);
        assert_eq!(player.paused_by(), MovieEvent::Ended(Outcome::Unchecked));
    }
}
