// SPDX-License-Identifier: MPL-2.0
//! The thread around the law: what the host's timing may not change, and what
//! the commands of the two handles do.
use top_host_api::{
    DebugError, DevicePath, EventError, FamilyCommand, HostEvent, HostEventKind, Rule, RuleId,
    RuleSelector, StateError, StepUnit, Time, WorkspaceCommand, Ym2610Command,
    clock::{ClockAct, ClockChoice, ClockReading, ClockValue},
};
use top_session::{DebugSession, GuardError};
use top_test_pattern::{SOURCE, TestPatternSession};

use super::*;
use crate::{
    Command, CommandError, Discontinuity, Event, FrameReceiver, Reply, RewindState, Runtime,
    RuntimeOptions,
    family::clock_tests::advance,
    input::{Button, Control, ControlChange, Input, ScriptedInput, default_bindings},
    launch::gba::GBA_FIXED_CLOCK,
    tests::{FIELD, Scratch, ScriptedPattern, VirtualClock},
};

const LEFT: SeatIndex = SeatIndex(0);
const RIGHT: SeatIndex = SeatIndex(1);
const START: Control = Control::Gamepad(0, Button::Start);
/// The machine at this rate has no rewind.
const NO_REWIND: u64 = 75;
/// The machine at this rate has a clock that refuses every change.
const STUBBORN_CLOCK: u64 = 90;
/// Fields a session can run. After that it stops inside one.
const FIELDS: usize = 2_000;

/// A machine that rewinds, with captures that take no time.
const NO_COST: Option<Duration> = Some(Duration::ZERO);

struct Player {
    runtime: Runtime,
    _frames: FrameReceiver,
    pads: mpsc::Receiver<(u64, HostEvent)>,
    digests: Arc<Mutex<Vec<u64>>>,
}

impl Player {
    fn place(
        bench: &BenchRuntime,
        clock: &VirtualClock,
        fps: u64,
        locked: bool,
        capture: Option<Duration>,
        cost: impl Fn(usize) -> Duration,
    ) -> io::Result<Self> {
        let (pad_events, pads) = mpsc::channel();
        // Without its sender the script ends instead of blocking the bench.
        let (costs, script) = mpsc::channel();
        for field in 0..FIELDS {
            costs.send(cost(field)).unwrap();
        }
        drop(costs);
        let digests = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&digests);
        let fixture_clock = clock.clone();
        let clock_reading = (fps == STUBBORN_CLOCK).then_some(ClockReading {
            path: DevicePath::CONSOLE,
            origin: None,
            value: ClockValue::Date(None),
        });
        let options = RuntimeOptions {
            input: Some(Input::new(ScriptedInput::default(), default_bindings())),
            bench: bench.place(format!("pattern-{fps}"), [1; 32], [2; 32]),
            ..RuntimeOptions::default()
        };
        let (runtime, frames) = Runtime::spawn_with(clock.clone(), None, options, move |_| {
            Ok(ScriptedPattern {
                fps,
                fps_divisor: std::num::NonZeroU64::MIN,
                samples: FIELD,
                fixture: TestPatternSession::new(),
                mark_audio: false,
                pad_color: None,
                pad_events,
                clock: fixture_clock,
                started: mpsc::channel().0,
                script,
                digests: kept,
                cadence: None,
                locked,
                clock_reading,
                ring: capture.map(|_| Vec::new()),
                capture_cost: capture.unwrap_or_default(),
            })
        })?;
        Ok(Self {
            runtime,
            _frames: frames,
            pads,
            digests,
        })
    }

    fn command(&self, command: Command) -> Result<Reply, CommandError> {
        self.runtime.send(7, command).unwrap();
        loop {
            if let Event::Command { tag: 7, result } = self.runtime.events().recv().unwrap() {
                return result;
            }
        }
    }

    fn stop_after(&self, field: u64) -> RuleId {
        let rule = Rule {
            source: SOURCE,
            selector: RuleSelector::Field { index: field },
        };
        let Reply::Rule(id) = self.command(Command::SetRule(rule)).unwrap() else {
            panic!("no rule")
        };
        id
    }

    fn wait_for_stop(&self) {
        while !matches!(self.runtime.events().recv().unwrap(), Event::Stopped(_)) {}
    }

    fn fields(&self) -> u64 {
        self.runtime.status().cut.edge / FIELD
    }

    /// What port one received, with the field that was about to run.
    fn port_one(&self) -> Vec<(u64, u16)> {
        self.pads
            .try_iter()
            .filter_map(|(field, event)| match event.kind {
                HostEventKind::Pad { port: 0, buttons } => Some((field, buttons)),
                _ => None,
            })
            .collect()
    }
}

struct Rig {
    // Dropped before the bench, as an application does.
    players: Vec<Player>,
    bench: BenchRuntime,
}

impl Rig {
    fn new(
        rates: &[u64],
        script: &[(u64, Control, bool)],
        router: InputRouter,
        cost: impl Fn(usize, usize) -> Duration,
    ) -> Self {
        Self::build(rates, script, router, cost, &[], Rejoin::default())
    }

    fn build(
        rates: &[u64],
        script: &[(u64, Control, bool)],
        router: InputRouter,
        cost: impl Fn(usize, usize) -> Duration,
        captures: &[Duration],
        rejoin: Rejoin,
    ) -> Self {
        let mut input = ScriptedInput::default();
        for &(poll, control, pressed) in script {
            input.push(poll, ControlChange { control, pressed });
        }
        let clock = VirtualClock::default();
        let options = BenchOptions {
            input: Some(Box::new(input)),
            record: true,
            ..BenchOptions::default()
        };
        let bench = BenchRuntime::start(clock.clone(), options).unwrap();
        let players = rates
            .iter()
            .enumerate()
            .map(|(seat, &fps)| {
                let capture = captures.get(seat).copied().unwrap_or_default();
                let capture = (fps != NO_REWIND).then_some(capture);
                Player::place(&bench, &clock, fps, false, capture, |field| {
                    cost(seat, field)
                })
                .unwrap()
            })
            .collect();
        bench
            .power_on_rejoining(Vec::new(), router, rejoin)
            .unwrap();
        Self { players, bench }
    }

    fn rejoining(rejoin: Rejoin) -> Self {
        Self::build(&[60, 60], &[], both(), |_, _| Duration::ZERO, &[], rejoin)
    }

    fn even() -> Self {
        Self::new(&[60, 60], &[], both(), |_, _| Duration::ZERO)
    }

    fn command(&self, command: BenchCommand) -> Result<BenchReply, BenchCommandError> {
        self.bench.send(3, command).unwrap();
        loop {
            if let BenchNotice::Command { tag: 3, result } = self.bench.notices().recv().unwrap() {
                return result;
            }
        }
    }

    fn run(&self, command: BenchCommand) {
        assert!(matches!(self.command(command), Ok(BenchReply::Done)));
    }

    fn save(&self) -> Vec<u8> {
        match self.command(BenchCommand::Save) {
            Ok(BenchReply::State(bytes)) => bytes,
            other => panic!("no state: {other:?}"),
        }
    }

    fn fields(&self) -> Vec<u64> {
        self.players.iter().map(Player::fields).collect()
    }

    fn held(&self) -> Vec<bool> {
        self.bench.state().seats.iter().map(|s| s.held).collect()
    }
}

/// The first player drives port one of both seats.
fn both() -> InputRouter {
    InputRouter::new(vec![Route::Mirror {
        seats: vec![(LEFT, 0), (RIGHT, 0)],
    }])
}

#[test]
fn host_timing_changes_neither_states_nor_log() {
    let play = |cost: fn(usize, usize) -> Duration| {
        let script = [
            (3, START, true),
            (4, START, false),
            (9, Control::Gamepad(0, Button::A), true),
            (30, Control::Gamepad(0, Button::A), false),
        ];
        let rig = Rig::new(&[60, 50], &script, both(), cost);
        rig.players[0].stop_after(40);
        rig.run(BenchCommand::Resume);
        rig.players[0].wait_for_stop();
        // The last turn began at 39/60 s. The slower machine had begun its
        // field at 32/50 s by then and not the next one.
        assert_eq!(rig.fields(), [40, 33]);
        assert!(rig.bench.state().paused);
        let Ok(BenchReply::Log(log)) = rig.command(BenchCommand::TakeLog) else {
            panic!("no log")
        };
        assert!(!log.records().is_empty());
        let seats: Vec<_> = rig
            .players
            .iter()
            .map(|p| {
                let pads: Vec<_> = p.pads.try_iter().collect();
                let digests = p.digests.lock().unwrap().clone();
                (pads, digests)
            })
            .collect();
        (rig.save(), log, seats, rig.bench.state().slips)
    };
    let (state, log, seats, slips) = play(|_, _| Duration::ZERO);
    assert_eq!(slips, 0);
    // From no time at all to several fields too late.
    let jittery = play(|seat, field| {
        Duration::from_millis([0, 3, 21, 1, 130, 0, 17][(seat * 3 + field) % 7])
    });
    assert!(jittery.3 > 0);
    assert_eq!(jittery.0, state);
    assert_eq!(jittery.1, log);
    assert_eq!(jittery.2, seats);
}

fn assert_prefix<T: PartialEq + std::fmt::Debug>(short: &[T], long: &[T]) {
    assert!(short.len() <= long.len());
    assert_eq!(short, &long[..short.len()]);
}

#[test]
fn early_starts_change_neither_states_nor_log() {
    let play = |early: bool| {
        let script = [
            (3, START, true),
            (4, START, false),
            (9, Control::Gamepad(0, Button::A), true),
            (30, Control::Gamepad(0, Button::A), false),
        ];
        // Machines of one rate stand together at every instant.
        let rig = Rig::new(&[60, 60], &script, both(), |_, _| Duration::ZERO);
        rig.run(BenchCommand::SetEarlyStarts(early));
        rig.players[0].stop_after(40);
        rig.run(BenchCommand::Resume);
        rig.players[0].wait_for_stop();
        assert!(rig.bench.state().paused);
        let Ok(BenchReply::Log(log)) = rig.command(BenchCommand::TakeLog) else {
            panic!("no log")
        };
        let seats: Vec<_> = rig
            .players
            .iter()
            .map(|p| {
                let pads: Vec<_> = p.pads.try_iter().collect();
                let digests = p.digests.lock().unwrap().clone();
                (pads, digests)
            })
            .collect();
        (log, seats, rig.bench.state().turns)
    };
    let (log, seats, turns) = play(false);
    let (early_log, early_seats, early_turns) = play(true);
    // With early starts the stop pauses the bench behind the turns that
    // began beside the stopped one, so it may stand one turn further. Up to
    // where the one-thread run stands, the two are the same run.
    assert!(turns > 60, "{turns}");
    assert!(
        (turns..=turns + 1).contains(&early_turns),
        "{turns} {early_turns}"
    );
    assert_prefix(log.records(), early_log.records());
    assert!(!log.records().is_empty());
    for ((pads, digests), (early_pads, early_digests)) in seats.iter().zip(&early_seats) {
        assert_prefix(pads, early_pads);
        assert_prefix(digests, early_digests);
        assert!(digests.len() > 30);
    }
}

#[test]
fn a_tap_between_two_fields_of_a_slower_machine_is_kept_for_it() {
    // The polls are at the instants of the fast machine. The slow one is not
    // due at the second.
    let script = [(2, START, true), (2, START, false)];
    let left = InputRouter::new(vec![Route::Seat {
        seat: LEFT,
        port: 0,
    }]);
    let rig = Rig::new(&[60, 30], &script, left, |_, _| Duration::ZERO);
    rig.run(BenchCommand::Route {
        player: 0,
        route: Route::Seat {
            seat: RIGHT,
            port: 0,
        },
    });
    rig.players[1].stop_after(3);
    rig.run(BenchCommand::Resume);
    rig.players[1].wait_for_stop();
    assert_eq!(rig.players[1].port_one(), [(0, 0), (1, 8), (2, 0)]);
    let left = rig.players[0].port_one();
    assert!(left.iter().all(|&(_, buttons)| buttons == 0));
}

#[test]
fn a_hold_waits_and_an_advance_moves_one_machine() {
    let rig = Rig::even();
    rig.run(BenchCommand::Advance(LEFT));
    rig.run(BenchCommand::Advance(LEFT));
    rig.run(BenchCommand::Advance(RIGHT));
    assert_eq!(rig.fields(), [2, 1]);
    assert_eq!(rig.held(), [false, false]);

    rig.run(BenchCommand::Hold(LEFT));
    rig.run(BenchCommand::Step);
    rig.run(BenchCommand::Step);
    assert_eq!(rig.fields(), [2, 3]);
    // A held machine can be moved on its own and waits again.
    rig.run(BenchCommand::Advance(LEFT));
    assert_eq!(rig.fields(), [3, 3]);
    assert_eq!(rig.held(), [true, false]);
    // Holding the only one that runs changes their places.
    rig.run(BenchCommand::Hold(RIGHT));
    assert_eq!(rig.held(), [false, true]);
    rig.run(BenchCommand::Step);
    assert_eq!(rig.fields(), [4, 3]);
    rig.run(BenchCommand::Release(RIGHT));
    assert_eq!(rig.held(), [false, false]);
}

#[test]
fn a_load_puts_every_machine_back() {
    let rig = Rig::even();
    for _ in 0..3 {
        rig.run(BenchCommand::Step);
    }
    let kept = rig.save();
    assert_eq!(rig.fields(), [2, 1]);
    rig.run(BenchCommand::Hold(LEFT));
    for _ in 0..3 {
        rig.run(BenchCommand::Step);
    }
    assert_eq!(rig.fields(), [2, 4]);
    rig.run(BenchCommand::Load(kept.clone()));
    assert_eq!(rig.fields(), [2, 1]);
    assert_eq!(rig.held(), [false, false]);
    assert_eq!(rig.save(), kept);

    assert!(matches!(
        rig.command(BenchCommand::Load(vec![0; 40])),
        Err(BenchCommandError::File(_))
    ));
    assert_eq!(rig.save(), kept);
}

#[test]
fn a_seat_loads_its_own_state_and_keeps_its_place() {
    let rig = Rig::even();
    for _ in 0..4 {
        rig.run(BenchCommand::Step);
    }
    let image = 9_u64.to_be_bytes().to_vec();
    rig.players[1].command(Command::Load(image)).unwrap();
    assert_eq!(rig.fields(), [2, 9]);
    rig.run(BenchCommand::Step);
    rig.run(BenchCommand::Step);
    assert_eq!(rig.fields(), [3, 10]);
    // Frame advance of a debugger keeps the machines side by side.
    rig.players[1].command(Command::RunField).unwrap();
    assert_eq!(rig.fields(), [4, 11]);
}

#[test]
fn a_seat_answers_a_save_that_can_be_listed_and_loads_it() {
    let rig = Rig::even();
    for _ in 0..4 {
        rig.run(BenchCommand::Step);
    }
    let saved = rig.fields();
    let player = &rig.players[1];
    let label = "Level 2".into();
    let Ok(Reply::State(slot)) = player.command(Command::Save { label }) else {
        panic!("no save of a seat")
    };
    let mut directory = top_session::Directory::new(128);
    let info = top_session::inspect_slot(&slot, &mut directory).unwrap();
    assert_eq!((info.label, info.field), ("Level 2", saved[1] - 1));
    let packed = crate::slot::seal_above(0, &slot).into_owned();
    for file in [slot, packed] {
        for _ in 0..4 {
            rig.run(BenchCommand::Step);
        }
        assert_ne!(rig.fields()[1], saved[1]);
        player.command(Command::Load(file)).unwrap();
        assert_eq!(rig.fields()[1], saved[1]);
    }
}

/// Keep the bench inside a read of this seat until the sender is used.
fn occupy(player: &Player) -> mpsc::Sender<()> {
    let (go, stay) = mpsc::channel();
    let (stopped, busy) = mpsc::channel();
    // Nobody reads the answer, which the runtime allows.
    drop(player.runtime.inspect(move |_, _| {
        stopped.send(()).unwrap();
        let _ = stay.recv();
    }));
    busy.recv().unwrap();
    go
}

fn state_at(field: u64) -> Command {
    Command::Load(field.to_be_bytes().to_vec())
}

fn rejoin(resume: bool) -> Rejoin {
    Rejoin {
        seats: vec![LEFT, RIGHT],
        resume,
    }
}

/// Both machines take up the states they had elsewhere. What the player asks of
/// the bench before that must not reach the machines as they were powered on.
#[test]
fn nothing_acts_on_the_power_on_machines_before_both_loads() {
    let rig = Rig::rejoining(rejoin(false));
    let elsewhere = Rig::even().save();
    assert!(rig.bench.state().rejoining);
    // The seats are read in order, so the left one is past its turn while the
    // bench is busy with the right one. Its load is answered last.
    let go = occupy(&rig.players[1]);
    rig.players[0].runtime.send(7, state_at(9)).unwrap();
    rig.players[1].runtime.send(7, state_at(20)).unwrap();
    let asked = [
        BenchCommand::Advance(LEFT),
        BenchCommand::Save,
        BenchCommand::Resume,
        BenchCommand::Step,
        BenchCommand::Hold(LEFT),
        BenchCommand::Release(LEFT),
        BenchCommand::Reset {
            seat: LEFT,
            kind: ResetKind::Soft,
        },
        BenchCommand::RewindHold(true),
        BenchCommand::StepBack,
        BenchCommand::Load(elsewhere),
        BenchCommand::Route {
            player: 0,
            route: Route::DISCONNECTED,
        },
    ];
    let count = asked.len();
    for command in asked {
        rig.bench.send(3, command).unwrap();
    }
    // The other handle may not run the bench either.
    rig.players[1].runtime.send(8, Command::RunField).unwrap();
    rig.players[1].runtime.send(9, Command::Resume).unwrap();
    assert_eq!(
        rig.bench.state().rewind,
        None,
        "no way back to the power-on"
    );
    go.send(()).unwrap();
    for _ in 0..count {
        let notice = rig.bench.notices().recv().unwrap();
        assert!(
            matches!(
                notice,
                BenchNotice::Command {
                    result: Err(BenchCommandError::Rejoining),
                    ..
                }
            ),
            "{notice:?}"
        );
    }
    let answer = |player: &Player, asked: u64| {
        loop {
            if let Event::Command { tag, result } = player.runtime.events().recv().unwrap()
                && tag == asked
            {
                return result;
            }
        }
    };
    answer(&rig.players[0], 7).unwrap();
    answer(&rig.players[1], 7).unwrap();
    answer(&rig.players[1], 8).unwrap_err();
    answer(&rig.players[1], 9).unwrap_err();
    let ran = |rig: &Rig| -> Vec<_> {
        let digests = rig.players.iter().map(|player| &player.digests);
        digests.map(|d| d.lock().unwrap().len()).collect()
    };
    assert_eq!(ran(&rig), [0, 0]);
    assert_eq!(rig.held(), [false, false]);
    assert_eq!(rig.fields(), [9, 20]);

    // From here on everything acts on the states that were taken up.
    let kept = rig.save();
    let state = rig.bench.state();
    assert!(!state.rejoining && state.paused);
    rig.run(BenchCommand::Advance(LEFT));
    assert_eq!(rig.fields(), [10, 20]);
    assert_eq!(ran(&rig), [1, 0]);
    rig.run(BenchCommand::Load(kept.clone()));
    assert_eq!(rig.fields(), [9, 20]);
    assert_eq!(rig.save(), kept);
}

/// The handle of a seat changes no machine either, whether that seat still
/// waits for its state or already has it.
#[test]
fn no_handle_changes_a_machine_before_both_loads() {
    let rig = Rig::rejoining(rejoin(false));
    let power = |kind| Command::Input(HostEvent { at: None, kind });
    let refused = |player: &Player| {
        let option = HostEventKind::Option {
            key: "power".into(),
            value: "press".into(),
        };
        let pad = HostEventKind::Pad {
            port: 0,
            buttons: 1,
        };
        let changes = [
            power(option),
            power(pad),
            power(HostEventKind::Reset(ResetKind::Soft)),
            Command::Workspace(WorkspaceCommand::Undo),
            Command::Workspace(WorkspaceCommand::Family(FamilyCommand::Ym2610(
                Ym2610Command::ResetSound,
            ))),
            Command::Step(StepUnit::Field),
            Command::RunField,
            Command::Resume,
        ];
        for command in changes {
            let asked = format!("{command:?}");
            let answer = player.command(command);
            assert!(
                matches!(
                    answer,
                    Err(CommandError::Input(EventError::Refused)
                        | CommandError::Debug(DebugError::Refused)
                        | CommandError::State(StateError::Refused))
                ),
                "{asked}: {answer:?}"
            );
        }
        assert!(player.port_one().is_empty());
    };
    rig.run(BenchCommand::SetRewind {
        seconds: 10,
        bytes: PlaybackConfig::REWIND_BYTES,
    });
    assert_eq!(rig.bench.state().rewind, None);
    rig.players.iter().for_each(refused);
    rig.players[0].command(state_at(9)).unwrap();
    rig.players.iter().for_each(refused);
    // A second load would be the player's.
    rig.players[0].command(state_at(30)).unwrap_err();
    assert_eq!(rig.fields(), [9, 0]);
    rig.players[1].command(state_at(20)).unwrap();
    rig.save();
    assert_eq!(rig.fields(), [9, 20]);
    assert_eq!(rig.bench.state().rewind, Some(0));
    rig.players[0].command(Command::RunField).unwrap();
}

/// A machine that could not take up its state stands at its power-on. Nothing
/// may set it going but the player.
#[test]
fn a_failed_load_leaves_the_bench_paused() {
    for bad in [0, 1] {
        let rig = Rig::rejoining(rejoin(true));
        for (seat, player) in rig.players.iter().enumerate() {
            let load = if seat == bad {
                Command::Load(vec![0; 3])
            } else {
                state_at(9)
            };
            assert_eq!(player.command(load).is_err(), seat == bad);
        }
        rig.save();
        let state = rig.bench.state();
        assert!(state.paused && !state.rejoining);
        let mut stands = [9, 9];
        stands[bad] = 0;
        assert_eq!(rig.fields(), stands);
    }
}

#[test]
fn the_last_load_is_answered_before_the_bench_goes_on() {
    let rig = Rig::rejoining(rejoin(true));
    rig.players[0].command(state_at(9)).unwrap();
    rig.players[1].runtime.send(7, state_at(20)).unwrap();
    let mut answered = false;
    loop {
        match rig.players[1].runtime.events().recv().unwrap() {
            Event::Command { tag: 7, result } => {
                result.unwrap();
                answered = true;
            }
            Event::Discontinuity(Discontinuity::Resume) => break,
            _ => {}
        }
    }
    assert!(answered);
}

#[test]
fn the_bench_goes_on_by_itself_after_the_last_load() {
    let rig = Rig::rejoining(rejoin(true));
    rig.players[1].command(state_at(20)).unwrap();
    let state = rig.bench.state();
    assert!(state.rejoining && state.paused);
    assert_eq!(rig.fields(), [0, 20]);
    rig.players[0].stop_after(12);
    rig.players[0].command(state_at(9)).unwrap();
    rig.players[0].wait_for_stop();
    assert!(!rig.bench.state().rejoining);
    assert_eq!(rig.fields()[0], 12);
    assert!(rig.fields()[1] > 20);
}

#[test]
fn a_pause_before_the_last_load_stays() {
    let pauses: [fn(&Rig); 3] = [
        |rig| rig.run(BenchCommand::Pause),
        |rig| {
            let reply = rig.players[1].command(Command::NoticePause);
            // It would have run, so whoever paused it knows to resume it.
            assert!(matches!(reply, Ok(Reply::NoticePaused(true))));
        },
        |rig| {
            let held = rig.players[1].runtime.hold().unwrap();
            assert!(held.recv().unwrap().unwrap());
        },
    ];
    for pause in pauses {
        let rig = Rig::rejoining(rejoin(true));
        pause(&rig);
        rig.players[0].command(state_at(9)).unwrap();
        rig.players[1].command(state_at(20)).unwrap();
        // A round trip through the bench: it had its chance to run.
        rig.save();
        let state = rig.bench.state();
        assert!(state.paused && !state.rejoining);
        assert_eq!(rig.fields(), [9, 20]);
        rig.run(BenchCommand::Resume);
    }
}

/// A load that fails is answered too, and a seat that leaves is not waited
/// for. Otherwise the bench would refuse everything for good.
#[test]
fn a_failed_load_and_a_closed_seat_end_the_wait() {
    let mut rig = Rig::rejoining(rejoin(false));
    let bad = Command::Load(vec![0; 3]);
    rig.players[0].command(bad).unwrap_err();
    assert!(rig.bench.state().rejoining);
    rig.players.remove(1).runtime.shutdown().unwrap();
    rig.run(BenchCommand::Step);
    assert!(!rig.bench.state().rejoining);

    let nobody = Rejoin {
        seats: vec![SeatIndex(5)],
        resume: false,
    };
    let clock = VirtualClock::default();
    let bench = BenchRuntime::start(clock.clone(), BenchOptions::default()).unwrap();
    let _player = Player::place(&bench, &clock, 60, false, NO_COST, |_| Duration::ZERO).unwrap();
    let router = InputRouter::default();
    assert!(
        bench
            .power_on_rejoining(Vec::new(), router, nobody)
            .is_err()
    );
}

/// A Mega Drive that counts in a loop.
fn mega_drive() -> DebugSession {
    use top_core::{Board, MdOptions, System, cartridge::Format};
    let mut rom = vec![0; 0x400];
    rom[..4].copy_from_slice(&0x00ff_fff0_u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    // addq.l #1,d0; bra.s back
    rom[0x200..0x204].copy_from_slice(&[0x52, 0x80, 0x60, 0xfc]);
    let system = System::load_image(
        Board::EARLY_NTSC,
        &rom,
        Format::Raw,
        Box::new([]),
        &[],
        MdOptions::default(),
        std::num::NonZeroU64::MIN,
    );
    DebugSession::new(system.unwrap())
}

fn mega_drive_rig() -> Rig {
    let clock = VirtualClock::default();
    let bench = BenchRuntime::start(clock.clone(), BenchOptions::default()).unwrap();
    let options = RuntimeOptions {
        bench: bench.place("md".into(), [1; 32], [2; 32]),
        ..RuntimeOptions::default()
    };
    let (runtime, frames) =
        Runtime::spawn_with(clock, None, options, |_| Ok(mega_drive())).unwrap();
    bench.power_on(Vec::new(), InputRouter::default()).unwrap();
    let player = Player {
        runtime,
        _frames: frames,
        pads: mpsc::channel().1,
        digests: Arc::default(),
    };
    Rig {
        players: vec![player],
        bench,
    }
}

/// The machine captures nothing inside a field, so that stop is no cut.
#[test]
fn a_step_back_after_a_stop_inside_a_field_goes_back_one_field() {
    let rig = mega_drive_rig();
    let player = &rig.players[0];
    for _ in 0..2 {
        rig.run(BenchCommand::Step);
    }
    let cut = player.runtime.status().cut;
    let step = StepUnit::Instruction {
        master: top_session::M68K,
    };
    player.command(Command::Step(step)).unwrap();
    player.wait_for_stop();
    assert!(matches!(
        rig.bench.state().status,
        top_workbench::BenchStatus::Interrupted(_)
    ));
    rig.run(BenchCommand::Step);
    assert!(player.runtime.status().cut.edge > cut.edge);
    rig.run(BenchCommand::StepBack);
    assert_eq!(player.runtime.status().cut, cut);
}

/// A native session writes no user save before its first picture. The bench
/// still needs its state there: to save, and to undo a load that fails.
#[test]
fn a_native_machine_loads_and_refuses_states_before_its_first_field() {
    let rig = mega_drive_rig();
    let player = &rig.players[0];
    let edge = || player.runtime.status().cut.edge;
    let fresh = rig.save();
    let start = edge();
    let refuse = || {
        assert!(matches!(
            player.command(Command::Load(vec![0; 40])),
            Err(CommandError::Load(GuardError::Load(_)))
        ));
        assert_eq!(rig.bench.state().status, top_workbench::BenchStatus::Ready);
        assert_eq!(rig.save(), fresh);
    };
    refuse();

    for _ in 0..3 {
        rig.run(BenchCommand::Step);
    }
    let later = edge();
    assert_ne!(later, start);
    let label = String::new();
    let Ok(Reply::State(image)) = player.command(Command::Save { label }) else {
        panic!("no user save after a field")
    };
    rig.run(BenchCommand::Load(fresh.clone()));
    assert_eq!(edge(), start);
    refuse();
    player.command(Command::Load(image)).unwrap();
    assert_eq!(edge(), later);
}

#[test]
fn a_closed_seat_leaves_and_the_others_go_on() {
    let mut rig = Rig::even();
    rig.run(BenchCommand::Hold(RIGHT));
    let left = rig.players.remove(0);
    left.runtime.shutdown().unwrap();
    rig.run(BenchCommand::Step);
    let seats = rig.bench.state().seats;
    assert_eq!(
        seats.iter().map(|s| s.present).collect::<Vec<_>>(),
        [false, true]
    );
    assert_eq!(rig.held(), [false, false]);
    assert_eq!(rig.fields(), [1]);

    let Rig { players, bench } = rig;
    bench.shutdown().unwrap();
    for player in players {
        player.runtime.shutdown().unwrap();
    }
}

#[test]
fn a_refused_power_on_retires_the_bench() {
    let clock = VirtualClock::default();
    let bench = BenchRuntime::start(clock.clone(), BenchOptions::default()).unwrap();
    let place = || Player::place(&bench, &clock, 60, false, NO_COST, |_| Duration::ZERO);
    let _player = place().unwrap();
    let nowhere = InputRouter::new(vec![Route::Seat {
        seat: SeatIndex(5),
        port: 0,
    }]);
    assert!(bench.power_on(Vec::new(), nowhere).is_err());
    assert!(place().is_err(), "a late seat would take a wrong number");
    assert!(bench.power_on(Vec::new(), InputRouter::default()).is_err());
}

#[test]
fn a_bench_refuses_integrity_mode_and_late_seats() {
    let clock = VirtualClock::default();
    let bench = BenchRuntime::start(clock.clone(), BenchOptions::default()).unwrap();
    let place = |locked| Player::place(&bench, &clock, 60, locked, NO_COST, |_| Duration::ZERO);
    let refused = place(true).err().map(|error| error.kind());
    assert_eq!(refused, Some(io::ErrorKind::Unsupported));
    bench.send(1, BenchCommand::Resume).unwrap();
    assert!(matches!(
        bench.notices().recv().unwrap(),
        BenchNotice::Command {
            tag: 1,
            result: Err(BenchCommandError::PoweredOff)
        }
    ));
    let player = place(false).unwrap();
    bench.power_on(Vec::new(), InputRouter::default()).unwrap();
    assert!(place(false).is_err());
    assert!(bench.power_on(Vec::new(), InputRouter::default()).is_err());
    assert_eq!(player.runtime.status().cut, Time::md(0));
    assert_eq!(bench.state().seats.len(), 1);
}

#[test]
fn a_step_back_undoes_one_turn_of_the_whole_bench() {
    let rig = Rig::even();
    for _ in 0..3 {
        rig.run(BenchCommand::Step);
    }
    let kept = rig.save();
    rig.run(BenchCommand::Hold(LEFT));
    rig.run(BenchCommand::Step);
    rig.run(BenchCommand::Step);
    assert_eq!(rig.fields(), [2, 3]);
    assert_eq!(rig.bench.state().rewind, Some(5));

    rig.run(BenchCommand::StepBack);
    assert_eq!(rig.fields(), [2, 2]);
    assert_eq!(rig.held(), [true, false]);
    rig.run(BenchCommand::StepBack);
    assert_eq!(rig.fields(), [2, 1]);
    // The hold came after the cut.
    assert_eq!(rig.held(), [false, false]);
    assert_eq!(rig.save(), kept);
    for _ in 0..3 {
        rig.run(BenchCommand::StepBack);
    }
    assert_eq!(rig.fields(), [0, 0]);
    assert!(matches!(
        rig.command(BenchCommand::StepBack),
        Err(BenchCommandError::NoHistory)
    ));
}

#[test]
fn a_held_rewind_goes_to_the_start_and_the_same_run_follows() {
    let rig = Rig::new(&[60, 50], &[], both(), |_, _| Duration::ZERO);
    rig.players[0].stop_after(30);
    rig.run(BenchCommand::Resume);
    rig.players[0].wait_for_stop();
    let first = rig.save();
    let Ok(BenchReply::Log(log)) = rig.command(BenchCommand::TakeLog) else {
        panic!("no log")
    };

    // Both machines ran for half a second, and so far the history goes back.
    let span = rig.bench.state().rewind_span.unwrap();
    let half = Duration::from_millis(500);
    assert!(span.abs_diff(half) < Duration::from_millis(50), "{span:?}");

    rig.run(BenchCommand::RewindHold(true));
    while rig.bench.state().rewind != Some(0) {
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(rig.bench.state().rewind_span, Some(Duration::ZERO));
    rig.run(BenchCommand::RewindHold(false));
    assert_eq!(rig.fields(), [0, 0]);
    assert!(rig.bench.state().paused);

    rig.run(BenchCommand::Resume);
    rig.players[0].wait_for_stop();
    assert_eq!(rig.save(), first);
    let Ok(BenchReply::Log(again)) = rig.command(BenchCommand::TakeLog) else {
        panic!("no log")
    };
    assert_eq!(again, log);
}

#[test]
fn slow_captures_of_one_machine_space_the_cuts_of_the_whole_bench() {
    // A capture of the first machine takes longer than its field.
    let slow = Duration::from_millis(20);
    let captures = [slow, Duration::ZERO];
    let free = |_, _| Duration::ZERO;
    let rig = Rig::build(&[60, 60], &[], both(), free, &captures, Rejoin::default());
    let left = &rig.players[0];
    let mut rule = None;
    let mut play = |field| {
        // The machine takes one such rule at a time.
        if let Some(last) = rule.take() {
            left.command(Command::ClearRule(last)).unwrap();
        }
        rule = Some(left.stop_after(field));
        rig.run(BenchCommand::Resume);
        left.wait_for_stop();
        assert_eq!(rig.fields(), [field, field - 1]);
        rig.bench.state().slips
    };
    let mut slips = Vec::new();
    for (field, spacing) in [(100, 1), (251, 2), (260, 2), (735, 4), (1_000, 4)] {
        slips.push(play(field));
        for player in &rig.players {
            assert_eq!(player.runtime.status().rewind_spacing, spacing);
        }
        // A step back meets the machines at a cut, and the same run follows.
        let end = rig.save();
        let cuts = rig.bench.state().rewind.unwrap();
        rig.run(BenchCommand::StepBack);
        assert_eq!(rig.bench.state().rewind, Some(cuts - 1));
        let back = rig.fields();
        assert!((1..=u64::from(spacing)).contains(&(field - back[0])));
        assert!(back[0] - back[1] <= 1);
        rig.run(BenchCommand::Resume);
        left.wait_for_stop();
        assert_eq!(rig.save(), end);
    }
    // The bench fell behind until the cuts were spaced, and not again.
    assert!(slips[0] > 0);
    assert!(slips[1..].iter().all(|&count| count == slips[1]));

    assert_eq!(play(1_750), slips[1]);
    let status = left.runtime.status();
    assert_eq!(status.rewind_state, RewindState::StoppedForTime);
    assert_eq!(status.rewind_spacing, 0);
    assert_eq!(rig.bench.state().rewind, None);
    assert!(matches!(
        rig.command(BenchCommand::StepBack),
        Err(BenchCommandError::NoHistory)
    ));

    // A load does not start it again. A setting does.
    let state = rig.save();
    rig.run(BenchCommand::Load(state));
    assert_eq!(rig.bench.state().rewind, None);
    let (seconds, bytes) = (10, PlaybackConfig::REWIND_BYTES);
    rig.run(BenchCommand::SetRewind { seconds, bytes });
    rig.run(BenchCommand::Step);
    assert_eq!(rig.bench.state().rewind, Some(1));
    assert_eq!(left.runtime.status().rewind_spacing, 1);
}

#[test]
fn a_rewind_says_how_much_of_a_taken_log_is_void() {
    let rig = Rig::even();
    for _ in 0..4 {
        rig.run(BenchCommand::Step);
    }
    let Ok(BenchReply::Log(log)) = rig.command(BenchCommand::TakeLog) else {
        panic!("no log")
    };
    let last = log.records().iter().filter(|r| r.turn() == 3).count();
    assert!(last > 0);
    rig.bench.send(3, BenchCommand::StepBack).unwrap();
    let BenchNotice::LogShortened(void) = rig.bench.notices().recv().unwrap() else {
        panic!("no notice")
    };
    assert_eq!(void, last as u64);
}

#[test]
fn one_machine_without_rewind_leaves_the_bench_without() {
    let rig = Rig::new(&[60, NO_REWIND], &[], both(), |_, _| Duration::ZERO);
    rig.run(BenchCommand::Step);
    assert_eq!(rig.bench.state().rewind, None);
    assert!(matches!(
        rig.command(BenchCommand::RewindHold(true)),
        Err(BenchCommandError::NoHistory)
    ));
    assert_eq!(rig.fields(), [1, 0]);
}

#[test]
fn slots_belong_to_one_bench() {
    let scratch = Scratch::new();
    let rig = Rig::even();
    let slots = BenchSlots::new(
        &scratch.0.join("bench"),
        rig.bench.state().identity.unwrap(),
    );
    assert!(slots.read(1).unwrap().is_none());
    rig.run(BenchCommand::Step);
    let state = rig.save();
    slots.write(1, &state).unwrap();
    assert_eq!(slots.read(1).unwrap(), Some(state.clone()));
    assert!(slots.read(2).unwrap().is_none());
    rig.run(BenchCommand::Step);
    rig.run(BenchCommand::Load(slots.read(1).unwrap().unwrap()));
    assert_eq!(rig.save(), state);

    let other = Rig::new(&[60, 50], &[], both(), |_, _| Duration::ZERO);
    let identity = other.bench.state().identity.unwrap();
    assert_ne!(BenchSlots::new(&scratch.0, identity).path(1), slots.path(1));
    assert!(matches!(
        other.command(BenchCommand::Load(state)),
        Err(BenchCommandError::Load(LoadError::Identity(_)))
    ));
}

/// A cartridge with a clock that starts at this date.
fn dated(bench: &BenchRuntime, name: &str, clock: Option<ClockChoice>) -> (Runtime, FrameReceiver) {
    let options = RuntimeOptions {
        bench: bench.place(name.into(), [1; 32], [2; 32]),
        ..RuntimeOptions::default()
    };
    Runtime::spawn_with(VirtualClock::default(), None, options, move |_| {
        Ok(match clock {
            Some(clock) => advance("on", clock),
            None => advance("off", GBA_FIXED_CLOCK),
        })
    })
    .unwrap()
}

fn seat_answer(seat: &Runtime, command: Command) -> Result<Reply, CommandError> {
    seat.send(7, command).unwrap();
    loop {
        if let Event::Command { tag: 7, result } = seat.events().recv().unwrap() {
            return result;
        }
    }
}

fn date(seat: &Runtime) -> CivilTime {
    let Ok(Reply::Clocks(clocks)) = seat_answer(seat, Command::ReadClocks) else {
        panic!("no clocks in the answer")
    };
    match clocks[..] {
        [
            ClockReading {
                value: ClockValue::Date(Some(date)),
                ..
            },
        ] => date,
        _ => panic!("no date: {clocks:?}"),
    }
}

fn civil(seconds: u64) -> CivilTime {
    CivilTime::new(seconds).unwrap()
}

#[test]
fn the_same_clock_gives_two_seats_one_date_and_every_later_change() {
    const NOON: u64 = 1_709_211_600;
    const DAY: u64 = 86_400;
    let options = BenchOptions {
        record: true,
        ..BenchOptions::default()
    };
    let bench = BenchRuntime::start(VirtualClock::default(), options).unwrap();
    let later = CivilTime::new(CivilTime::Y2000.seconds() + 5 * DAY).unwrap();
    let left = dated(&bench, "left", Some(GBA_FIXED_CLOCK)).0;
    let right = dated(&bench, "right", Some(ClockChoice::Fixed(later))).0;
    bench.power_on(Vec::new(), both()).unwrap();
    let rig = Rig {
        players: Vec::new(),
        bench,
    };
    let dates = || [date(&left), date(&right)];
    let change = |seat: &Runtime, act| {
        let kind = HostEventKind::Clock {
            path: DevicePath::CONSOLE,
            act,
        };
        seat_answer(seat, Command::Input(HostEvent { at: None, kind }))
    };

    // Off by default: each seat has its own date, and its own changes.
    assert_eq!(rig.bench.state().same_clock, Some(false));
    assert!(change(&right, ClockAct::Advance(DAY)).is_ok());
    let own = [CivilTime::Y2000, civil(later.seconds() + DAY)];
    assert_eq!(dates(), own);

    // Refused while a seat is held, whichever it is. Nothing changed.
    for seat in [LEFT, RIGHT] {
        rig.run(BenchCommand::Hold(seat));
        assert!(matches!(
            rig.command(BenchCommand::SetSameClock(Some(civil(NOON)))),
            Err(BenchCommandError::Bench(BenchError::Held(held))) if held == seat
        ));
        assert_eq!(rig.bench.state().same_clock, Some(false));
        assert_eq!(dates(), own);
        rig.run(BenchCommand::Release(seat));
    }

    let _ = rig.command(BenchCommand::TakeLog);
    rig.run(BenchCommand::SetSameClock(Some(civil(NOON))));
    assert_eq!(rig.bench.state().same_clock, Some(true));
    assert_eq!(dates(), [civil(NOON); 2]);
    // The change of one seat goes to the other.
    assert!(change(&right, ClockAct::Advance(DAY)).is_ok());
    assert_eq!(dates(), [civil(NOON + DAY); 2]);
    // The log has the events of each seat, so a replay needs no bench rule.
    let Ok(BenchReply::Log(log)) = rig.command(BenchCommand::TakeLog) else {
        panic!("no log")
    };
    assert_eq!(log.records().len(), 4);

    rig.run(BenchCommand::Hold(RIGHT));
    assert!(matches!(
        change(&left, ClockAct::Set(civil(NOON))),
        Err(CommandError::Input(EventError::Refused))
    ));
    assert_eq!(dates(), [civil(NOON + DAY); 2]);

    // Ending it needs nobody, and changes no clock.
    rig.run(BenchCommand::SetSameClock(None));
    assert!(change(&left, ClockAct::Advance(DAY)).is_ok());
    assert_eq!(dates(), [civil(NOON + 2 * DAY), civil(NOON + DAY)]);
    drop((left, right));
}

#[test]
fn a_refusal_of_one_clock_ends_the_sharing_and_says_whose_it_is() {
    let time = VirtualClock::default();
    let bench = BenchRuntime::start(time.clone(), BenchOptions::default()).unwrap();
    let left = dated(&bench, "left", Some(GBA_FIXED_CLOCK)).0;
    let right = Player::place(&bench, &time, STUBBORN_CLOCK, false, NO_COST, |_| {
        Duration::ZERO
    });
    bench.power_on(Vec::new(), both()).unwrap();
    let rig = Rig {
        players: vec![right.unwrap()],
        bench,
    };
    assert_eq!(rig.bench.state().same_clock, Some(false));
    let noon = civil(1_709_211_600);
    assert!(matches!(
        rig.command(BenchCommand::SetSameClock(Some(noon))),
        Err(BenchCommandError::Clock(RIGHT, _))
    ));
    assert_eq!(rig.bench.state().same_clock, Some(false));
    // The one that could has the date, as the answer says.
    assert_eq!(date(&left), noon);
    drop(left);
}

#[test]
fn one_clock_alone_has_nothing_to_share() {
    let bench = BenchRuntime::start(VirtualClock::default(), BenchOptions::default()).unwrap();
    let left = dated(&bench, "left", Some(GBA_FIXED_CLOCK)).0;
    let right = dated(&bench, "right", None).0;
    bench.power_on(Vec::new(), both()).unwrap();
    let rig = Rig {
        players: Vec::new(),
        bench,
    };
    assert_eq!(rig.bench.state().same_clock, None);
    assert!(matches!(
        rig.command(BenchCommand::SetSameClock(Some(CivilTime::Y2000))),
        Err(BenchCommandError::NoClocks)
    ));
    assert_eq!(date(&left), CivilTime::Y2000);
    drop((left, right));
}

fn native_seat(save: Option<&[u8]>) -> FieldSeat {
    let opened = driver::Opened {
        session: Box::new(crate::tests::native(save)),
        saves: Vec::new(),
        pce_save_dir: None,
        refused: Vec::new(),
        content: Vec::new(),
    };
    let (seat, _) = FieldSeat::open(opened, "md".into(), [1; 32], [2; 32]).unwrap();
    seat
}

#[test]
fn a_mega_drive_seat_names_its_cartridge_save_and_straps() {
    use top_workbench::Seat;

    let mut session = crate::tests::native(None);
    let fresh = session.persisted_save().to_vec();
    assert!(!fresh.is_empty(), "the fixture has a battery");
    let mut played = fresh.clone();
    played[0] ^= 0xff;

    let seat = native_seat(Some(&played));
    let row = seat.manifest().unwrap();
    assert_eq!(row.law.epoch, session.behaviour_epoch());
    assert_eq!(row.law.schema, session.schema_digest());
    let [console] = &row.consoles[..] else {
        panic!("one console")
    };
    assert_eq!(console.media[0].size, 0x800);
    assert_eq!(console.durable[0].bytes, played);
    let keys: Vec<_> = console.boot.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, ["cartridge_board", "straps"]);
    // The list has the whole schema, not only what the report names.
    for option in top_host_api::CoreSession::options(&mut session).schema() {
        assert!(row.entries.iter().any(|entry| entry.id == option.key));
    }

    // Another save is another machine to replay, with the same law.
    let other = native_seat(None);
    assert_ne!(other.identity().media, seat.identity().media);
    assert_eq!(other.identity().options, seat.identity().options);
    assert_eq!(other.identity().law, seat.identity().law);
}

#[test]
fn a_mega_drive_hash_follows_the_state() {
    let mut session = crate::tests::native(None);
    let start = RuntimeSession::state_hash(&mut session).unwrap();
    assert_eq!(RuntimeSession::state_hash(&mut session), Ok(start));
    let mut save = session.persisted_save().to_vec();
    save[0] ^= 0xff;
    let mut other = crate::tests::native(Some(&save));
    assert_ne!(RuntimeSession::state_hash(&mut other), Ok(start));
}

mod keyed_bench_fixture {
    use std::collections::BTreeMap;

    use top_host_api::{
        AudioSink, AvInfo, ControlError, CoreInfo, CoreSession, DeviceInput, DeviceKeys, Effect,
        EffectSink, FrameOutputs, IntegrityReport, KeySet, LayerTap, Level, MediaControl,
        MemoryMap, OptionSet, PcmBatch, PortDevice, PortSet, Probe, Ratio, ResetKind, RunControl,
        RunOutcome, SessionCaps, StateContext, StateSink, StateSource, StateToken, VideoOut,
        controls::{Axis, ControlKind, ControlSpec, DeviceControls, Hint, Rest},
    };
    use top_workbench::{BenchHost, HostSample, SeatOutputs, SeatSink};

    use super::*;

    pub(super) const REST_AXIS: i32 = 100;

    static BENCH_CONTROLS: DeviceControls = DeviceControls {
        key: "bench-pad",
        controls: &[
            ControlSpec {
                key: "fire",
                label: "Fire",
                kind: ControlKind::Action {
                    bit: 0,
                    latching: false,
                },
                hint: Hint::Pad(0),
            },
            ControlSpec {
                key: "stick",
                label: "Stick",
                kind: ControlKind::Absolute {
                    slot: 0,
                    low: 0,
                    high: 200,
                    rest: Rest::Springs(REST_AXIS),
                    travel: None,
                },
                hint: Hint::Stick {
                    index: 0,
                    axis: Axis::X,
                },
            },
        ],
        motors: &[],
    };

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(super) enum SeenEvent {
        Device(DevicePath, DeviceInput),
        Keys(DevicePath, KeySet),
    }

    pub(super) struct KeyedSession {
        fixture: TestPatternSession,
        keys_decl: &'static DeviceKeys,
        held: BTreeMap<DevicePath, KeySet>,
        devices: BTreeMap<DevicePath, DeviceInput>,
        seen: Arc<Mutex<Vec<SeenEvent>>>,
    }

    impl KeyedSession {
        pub(super) fn new(
            keys_decl: &'static DeviceKeys,
            seen: Arc<Mutex<Vec<SeenEvent>>>,
        ) -> Self {
            Self {
                fixture: TestPatternSession::new(),
                keys_decl,
                held: BTreeMap::new(),
                devices: BTreeMap::new(),
                seen,
            }
        }

        fn fields(&self) -> u64 {
            u64::from_be_bytes(self.fixture.memory().view(0).unwrap().try_into().unwrap())
        }
    }

    impl RuntimeSession for KeyedSession {
        fn core(&mut self) -> &mut dyn CoreSession {
            self
        }

        fn cut(&self) -> Time {
            Time::md(self.fields() * FIELD)
        }

        fn ticks_per_second(&self) -> std::num::NonZeroU64 {
            std::num::NonZeroU64::new(60 * FIELD).unwrap()
        }

        fn ticks_per_second_ratio(&self) -> Ratio {
            Ratio {
                numerator: 60 * FIELD,
                denominator: std::num::NonZeroU64::MIN,
            }
        }
    }

    impl PortSet for KeyedSession {
        fn devices(&self, _: u32) -> &[PortDevice] {
            &[]
        }

        fn device(&self, port: u32) -> Option<u32> {
            (port < 2).then_some(1)
        }

        fn set_device(&mut self, _: u32, _: u32) -> Result<(), ControlError> {
            Err(ControlError::Unsupported)
        }

        fn controls(&self, path: DevicePath) -> Option<&'static DeviceControls> {
            (path == DevicePath::port(0) || path == DevicePath::port(1)).then_some(&BENCH_CONTROLS)
        }

        fn device_state(&self, path: DevicePath) -> Option<DeviceInput> {
            self.controls(path).map(|_| {
                self.devices.get(&path).copied().unwrap_or_else(|| {
                    let mut input = DeviceInput::default();
                    input.axes[0] = REST_AXIS;
                    input
                })
            })
        }

        fn keys(&self, path: DevicePath) -> Option<&'static DeviceKeys> {
            (path == DevicePath::port(0) || path == DevicePath::port(1)).then_some(self.keys_decl)
        }

        fn key_state(&self, path: DevicePath) -> Option<KeySet> {
            self.keys(path)
                .map(|_| self.held.get(&path).copied().unwrap_or(KeySet::EMPTY))
        }
    }

    impl CoreSession for KeyedSession {
        fn info(&self) -> &CoreInfo {
            self.fixture.info()
        }
        fn caps(&self) -> &SessionCaps {
            self.fixture.caps()
        }
        fn av_info(&self) -> AvInfo {
            self.fixture.av_info()
        }
        fn options(&mut self) -> &mut dyn OptionSet {
            self.fixture.options()
        }
        fn ports(&mut self) -> &mut dyn PortSet {
            self
        }
        fn media(&mut self) -> Option<&mut dyn MediaControl> {
            self.fixture.media()
        }
        fn memory(&self) -> &dyn MemoryMap {
            self.fixture.memory()
        }
        fn levels(&self) -> Option<&[Level]> {
            None
        }
        fn push_event(&mut self, event: HostEvent) -> Result<(), EventError> {
            match event.kind {
                HostEventKind::Device { path, input } if self.controls(path).is_some() => {
                    self.devices.insert(path, input);
                    self.seen
                        .lock()
                        .unwrap()
                        .push(SeenEvent::Device(path, input));
                    Ok(())
                }
                HostEventKind::Keys { path, down } if self.keys(path).is_some() => {
                    self.held.insert(path, down);
                    self.seen.lock().unwrap().push(SeenEvent::Keys(path, down));
                    Ok(())
                }
                HostEventKind::Reset(kind) => self.reset(kind),
                _ => Err(EventError::Unsupported),
            }
        }
        fn run_frame<'frame>(
            &'frame mut self,
            ctl: RunControl,
            out: &mut FrameOutputs<'_, 'frame>,
        ) -> RunOutcome {
            self.fixture.run_frame(ctl, out)
        }
        fn save_state(
            &mut self,
            ctx: StateContext,
            dst: &mut dyn StateSink,
        ) -> Result<StateToken, StateError> {
            self.fixture.save_state(ctx, dst)
        }
        fn release_state(&mut self, token: StateToken) {
            self.fixture.release_state(token);
        }
        fn load_state(
            &mut self,
            ctx: StateContext,
            src: StateSource<'_>,
        ) -> Result<(), StateError> {
            self.fixture.load_state(ctx, src)
        }
        fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
            self.held.clear();
            self.devices.clear();
            self.fixture.reset(kind)
        }
        fn integrity(&self) -> IntegrityReport {
            self.fixture.integrity()
        }
        fn probe(&mut self) -> Option<&mut dyn Probe> {
            self.fixture.probe()
        }
        fn layers(&mut self) -> Option<&mut dyn LayerTap> {
            self.fixture.layers()
        }
    }

    #[derive(Default)]
    struct Quiet;

    impl AudioSink for Quiet {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }

    impl EffectSink for Quiet {
        fn stage(&mut self, _: Effect) {}
    }

    #[derive(Default)]
    struct NullSink {
        audio: Quiet,
        effects: Quiet,
    }

    impl SeatSink for NullSink {
        fn outputs(&mut self) -> SeatOutputs<'_> {
            SeatOutputs {
                audio: &mut self.audio,
                effects: &mut self.effects,
            }
        }
        fn video(&mut self, _: VideoOut<'_>) {}
        fn mark(&mut self) {}
        fn take_back(&mut self) {}
    }

    #[derive(Default)]
    pub(super) struct ReplayHost {
        sinks: [NullSink; 2],
    }

    impl BenchHost for ReplayHost {
        fn sample(&mut self, _: top_workbench::Instant, _: &[SeatIndex]) -> HostSample {
            HostSample::default()
        }
        fn sink(&mut self, seat: SeatIndex) -> &mut dyn SeatSink {
            &mut self.sinks[usize::from(seat.0)]
        }
    }

    pub(super) fn spawn_seat(
        bench: &BenchRuntime,
        clock: &VirtualClock,
        name: &str,
        decl: &'static DeviceKeys,
        seen: Arc<Mutex<Vec<SeenEvent>>>,
    ) -> (Runtime, FrameReceiver) {
        let input = Input::for_layout(
            ScriptedInput::default(),
            default_bindings(),
            crate::input::Layout::Declared,
        );
        let options = RuntimeOptions {
            input: Some(input),
            bench: bench.place(name.into(), [1; 32], [2; 32]),
            ..RuntimeOptions::default()
        };
        Runtime::spawn_with(clock.clone(), None, options, move |_| {
            Ok(KeyedSession::new(decl, seen))
        })
        .unwrap()
    }

    pub(super) fn make_seat(
        name: &str,
        decl: &'static DeviceKeys,
        seen: Arc<Mutex<Vec<SeenEvent>>>,
    ) -> FieldSeat {
        let opened = driver::Opened {
            session: Box::new(KeyedSession::new(decl, seen)),
            saves: Vec::new(),
            pce_save_dir: None,
            refused: Vec::new(),
            content: Vec::new(),
        };
        FieldSeat::open(opened, name.into(), [1; 32], [2; 32])
            .unwrap()
            .0
    }
    pub(super) fn replay_log(
        log: &BenchLog,
        router: InputRouter,
        left_decl: &'static DeviceKeys,
        right_decl: &'static DeviceKeys,
    ) -> (Vec<SeenEvent>, Vec<SeenEvent>) {
        use top_workbench::{Bench, Replay};

        let left = Arc::new(Mutex::new(Vec::new()));
        let right = Arc::new(Mutex::new(Vec::new()));
        let mut bench = Bench::power_on(
            vec![
                (make_seat("coleco", left_decl, Arc::clone(&left)), 0),
                (make_seat("intv", right_decl, Arc::clone(&right)), 0),
            ],
            router,
        )
        .unwrap();
        let mut host = ReplayHost::default();
        let mut replay = Replay::new(log);
        replay.step(&mut bench, &mut host).unwrap();
        replay.step(&mut bench, &mut host).unwrap();
        replay.finish(&mut bench).unwrap();
        let left_seen = left.lock().unwrap().clone();
        let right_seen = right.lock().unwrap().clone();
        (left_seen, right_seen)
    }
}

/// Full-bench proof for ADR-0067 step 9 (§8 B2, B3, B5 + acceptance test 9):
/// two different keypad machines, two host players, one host keyboard; a route
/// change releases keys and declared controls on a held seat; `SetTypingSeat`
/// is a host setting (not a bench event); and the recorded bench log replays
/// without a keyboard.
#[test]
fn two_keypads_one_keyboard_held_route_release_and_log_replay() {
    use keyed_bench_fixture::{REST_AXIS, SeenEvent, replay_log, spawn_seat};
    use top_host_api::{DeviceInput, KeySet};
    use top_session::{coleco::HAND_KEYS, intv::KEYS as INTV_KEYS};

    let mut script = ScriptedInput::default();
    for usage in [0x1e, 0x16, 0x59] {
        script.push(
            1,
            ControlChange {
                control: Control::Key(usage),
                pressed: true,
            },
        );
    }
    let clock = VirtualClock::default();
    let bench = BenchRuntime::start(
        clock.clone(),
        BenchOptions {
            input: Some(Box::new(script)),
            record: true,
            ..BenchOptions::default()
        },
    )
    .unwrap();
    let seen_left = Arc::new(Mutex::new(Vec::new()));
    let seen_right = Arc::new(Mutex::new(Vec::new()));
    let (left_rt, _lf) = spawn_seat(&bench, &clock, "coleco", &HAND_KEYS, Arc::clone(&seen_left));
    let (right_rt, _rf) = spawn_seat(&bench, &clock, "intv", &INTV_KEYS, Arc::clone(&seen_right));
    let router = InputRouter::new(vec![
        Route::Seat {
            seat: LEFT,
            port: 0,
        },
        Route::Seat {
            seat: RIGHT,
            port: 0,
        },
    ]);
    bench.power_on(Vec::new(), router.clone()).unwrap();
    let rig = Rig {
        players: Vec::new(),
        bench,
    };

    // Host setting: not logged as a BenchEvent (B2).
    rig.run(BenchCommand::SetTypingSeat(Some(LEFT)));
    assert_eq!(rig.bench.state().typing_seat, Some(LEFT));
    rig.run(BenchCommand::SetTypingSeat(None));
    assert_eq!(rig.bench.state().typing_seat, None);

    rig.run(BenchCommand::Step);
    rig.run(BenchCommand::Step);
    let mut fired = DeviceInput {
        actions: 1,
        ..DeviceInput::default()
    };
    fired.axes[0] = REST_AXIS;
    let mut neutral = DeviceInput::default();
    neutral.axes[0] = REST_AXIS;
    let left_events = seen_left.lock().unwrap().clone();
    let right_events = seen_right.lock().unwrap().clone();
    assert!(left_events.contains(&SeenEvent::Device(DevicePath::port(0), fired)));
    assert!(left_events.contains(&SeenEvent::Keys(DevicePath::port(0), KeySet::EMPTY.with(1))));
    assert!(right_events.contains(&SeenEvent::Keys(DevicePath::port(0), KeySet::EMPTY.with(0))));
    assert!(!right_events.contains(&SeenEvent::Device(DevicePath::port(0), fired)));

    // B5: hold seat 0, then take player 0's route away — held seat 0 receives
    // both a neutral Device sample and an empty KeySet immediately (ADR-0040 H3).
    rig.run(BenchCommand::Hold(LEFT));
    rig.run(BenchCommand::Route {
        player: 0,
        route: Route::DISCONNECTED,
    });
    let left_all = seen_left.lock().unwrap().clone();
    assert_eq!(
        &left_all[left_all.len().saturating_sub(2)..],
        [
            SeenEvent::Device(DevicePath::port(0), neutral),
            SeenEvent::Keys(DevicePath::port(0), KeySet::EMPTY),
        ]
    );

    // Replay the recorded bench log with NO keyboard at all (acceptance test 9).
    let Ok(BenchReply::Log(log)) = rig.command(BenchCommand::TakeLog) else {
        panic!("expected bench log")
    };
    let (replayed_left, replayed_right) = replay_log(&log, router, &HAND_KEYS, &INTV_KEYS);
    assert_eq!(replayed_left, left_all);
    assert_eq!(replayed_right, *seen_right.lock().unwrap());
    drop((left_rt, right_rt));
}

#[test]
fn input_roll_reports_real_fields_of_each_seat_without_consuming_the_log() {
    let rig = Rig::new(&[60, 50], &[], both(), |_, _| Duration::ZERO);
    rig.run(BenchCommand::ObserveFields(true));
    let mut next = [0_u64; 2];
    for turn in 0..12 {
        rig.bench.send(4, BenchCommand::Step).unwrap();
        let mut observed = false;
        loop {
            match rig.bench.notices().recv().unwrap() {
                BenchNotice::Field(row) => {
                    let seat = usize::from(row.seat.0);
                    assert_eq!((row.turn, row.field), (turn, next[seat]));
                    next[seat] += 1;
                    observed = true;
                }
                BenchNotice::Command { tag: 4, result } => {
                    assert!(result.is_ok());
                    break;
                }
                _ => {}
            }
        }
        assert!(observed);
    }
    assert_eq!(next.as_slice(), rig.fields());
    rig.run(BenchCommand::ObserveFields(false));
    let Ok(BenchReply::Log(log)) = rig.command(BenchCommand::TakeLog) else {
        panic!("no log");
    };
    assert!(!log.records().is_empty());
}

#[cfg(all(unix, target_endian = "little"))]
mod reference;
