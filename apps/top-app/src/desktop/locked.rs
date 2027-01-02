// SPDX-License-Identifier: MPL-2.0
//! Locked time in the compare view (ADR-0040 §2.11): both games on one bench,
//! hence on one timeline.
//!
//! A machine cannot move from its own thread to the bench or back. The switch
//! therefore writes the saves of both games, takes a state of each, starts both
//! again on the other side and loads the states. A player sees both games go on
//! where they were. Whatever can refuse is asked before the running games stop.
//!
//! While time is locked, [`Desktop::game`](super::Desktop) and the compare
//! view's screen 2 stay the handles of their machines, so the tools that work
//! on one game go on working. The bench takes what concerns both: pause,
//! rewind, fast-forward, slots, the controllers and the sound.
//!
//! The controllers and the sound slider are remembered in the settings. Whether
//! time is locked is not: it always starts unlocked.
use std::{
    collections::HashMap,
    io,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use sha2::{Digest as _, Sha256};
use top_content::Locator;
use top_host_api::clock::is_start_key;
use top_i18n::t;
use top_platform_sdl::SdlAudio;
use top_runtime::{
    AudioConfig, Balance, Command, Event, Reply, RuntimeOptions,
    bench::{
        BenchCommand, BenchCommandError, BenchError, BenchNotice, BenchOptions, BenchReply,
        BenchRuntime, BenchSlots, BenchState, InputRouter, Place, Rejoin as SeatsRejoin, Route,
        SeatIndex,
    },
    config::Config,
    input,
};
use top_ui::{
    settings::DataFolder,
    shell::{CompareCommand, Controllers, LockedTime, Screen, ShellCommand, SlotNumber},
};

use super::{
    Desktop, Dialog, Running, SLOT_COUNT,
    compare::{Compare, Gated, open_gate},
    leaving, playback, slots,
    starting::After,
    starting_two,
};
use crate::launch;

const BALANCE: &str = "bench_balance";
const CONTROLLERS: &str = "bench_controllers";

/// Host players that are routed. No seat has more ports.
const PLAYERS: u8 = 8;
/// A game answers within a field. This only ends the wait for a broken one.
const PATIENCE: Duration = Duration::from_secs(10);

/// What is left of a move between locked and unlocked time once screen 1's
/// game has been asked to start again.
#[allow(clippy::struct_excessive_bools)] // Independent facts about one move.
pub(super) struct Rejoin {
    /// The bench the games were on. Screen 1's old game stays held on it
    /// until its successor is installed.
    old_bench: Option<Box<Bench>>,
    locator: Locator,
    /// The states the games stopped in.
    first: Vec<u8>,
    second: Option<Vec<u8>>,
    running: bool,
    /// Screen 2's game, when it goes on.
    two: Option<launch::Staged>,
    /// Whether the games are to share a bench.
    lock: bool,
    /// Whether to say so when both go on.
    tell: bool,
    was_locked: bool,
    active: Screen,
    controllers: Controllers,
}

fn input_field(field: top_runtime::bench::InputField) -> top_ui::input_roll::Field {
    let pads = field
        .pads
        .into_iter()
        .map(|(port, mask, profile)| {
            let names = profile.map(|p| {
                p.actions()
                    .into_iter()
                    .filter_map(|(bit, name, _)| {
                        (bit < 16 && mask & (1 << bit) != 0).then_some(name)
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            let value = names
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("{mask:04X}"));
            (port, value)
        })
        .collect();
    top_ui::input_roll::Field {
        seat: field.seat.0,
        field: field.field,
        turn: field.turn,
        others: field.others,
        pads,
    }
}

const fn seat(screen: Screen) -> SeatIndex {
    match screen {
        Screen::One => SeatIndex(0),
        Screen::Two => SeatIndex(1),
    }
}

/// A bench that still takes seats.
pub(super) struct Forming {
    bench: BenchRuntime,
    /// The bench has one sound stream. The first seat's game owns it, as every
    /// running game owns its own, so a change of the output device finds it.
    audio: Option<SdlAudio>,
}

impl Forming {
    /// The place of the next game.
    ///
    /// The options that make another machine of the same game are those chosen
    /// for the game itself, so they are part of its name. A general option
    /// that changes the machine is checked by the state of the machine when it
    /// is loaded, as in the slots of a single game. The bench uses these names
    /// only for a machine that gives no manifest.
    ///
    /// A state holds its running clock, so the start of the clock is no part of
    /// the name (ADR-0069 M2).
    pub(super) fn place(&self, config: &Config, staged: &launch::Staged) -> Option<Place> {
        let mut options = Sha256::new();
        let chosen = config.game_options.get(&staged.key).into_iter().flatten();
        let board = config.game_boards.get(&staged.key);
        for (name, value) in chosen.filter(|(name, _)| !is_start_key(name)) {
            for text in [name, value] {
                options.update(text);
                options.update([0]);
            }
        }
        options.update(board.map_or("", String::as_str));
        self.bench.place(
            staged.hardware_family().label().into(),
            Sha256::digest(&staged.key).into(),
            options.finalize().into(),
        )
    }

    pub(super) const fn take_audio(&mut self) -> Option<SdlAudio> {
        self.audio.take()
    }
}

#[cfg(test)]
pub(super) type BeforeRejoinLoads = Box<dyn FnOnce(&top_runtime::Runtime)>;

#[derive(Clone, Copy)]
enum Asked {
    Pause,
    Save(SlotNumber),
    Load(SlotNumber),
    Clock,
}

/// The powered bench of a compare view.
pub(super) struct Bench {
    runtime: BenchRuntime,
    tag: u64,
    asked: HashMap<u64, Asked>,
    /// The newest pause or resume still on its way, and what it leaves.
    pause_intent: Option<(u64, bool)>,
    pub(super) playback: playback::Buttons,
    routed: Option<InputRouter>,
    /// The controllers changed hands while the bench would refuse it.
    pub(super) route_waits: bool,
    files: BenchSlots,
    slots: [Option<slots::Slot>; SLOT_COUNT],
}

impl Bench {
    pub(super) fn observe_fields(&mut self, on: bool) -> io::Result<()> {
        self.send(BenchCommand::ObserveFields(on)).map(drop)
    }

    fn send(&mut self, command: BenchCommand) -> io::Result<u64> {
        self.tag += 1;
        self.runtime.send(self.tag, command)?;
        Ok(self.tag)
    }

    fn paused(&self) -> bool {
        self.pause_intent
            .map_or_else(|| self.runtime.state().paused, |(_, paused)| paused)
    }

    fn set_paused(&mut self, paused: bool) -> io::Result<()> {
        let command = if paused {
            BenchCommand::Pause
        } else {
            BenchCommand::Resume
        };
        let tag = self.send(command)?;
        self.asked.insert(tag, Asked::Pause);
        self.pause_intent = Some((tag, paused));
        Ok(())
    }

    /// Give the controllers to the screens as `controllers` says.
    pub(super) fn route(&mut self, active: Screen, controllers: Controllers) -> io::Result<()> {
        let router = InputRouter::new(routes(active, controllers));
        self.route_waits = false;
        if self.routed.as_ref() == Some(&router) {
            return Ok(());
        }
        if self.state().rejoining {
            self.route_waits = true;
            return Ok(());
        }
        // Let go of every port first: a port may not have two players, not
        // even between two of these commands.
        for player in 0..PLAYERS {
            let route = Route::DISCONNECTED;
            self.send(BenchCommand::Route { player, route })?;
        }
        for (player, route) in (0..PLAYERS).zip(router.routes()) {
            let route = route.clone();
            self.send(BenchCommand::Route { player, route })?;
        }
        self.routed = Some(router);
        Ok(())
    }

    pub(super) fn set_master_volume(&self, volume: top_runtime::MasterVolume) {
        self.runtime.set_master_volume(volume);
    }

    /// Forward a change of the held Rewind and Fast-forward.
    pub(super) fn hold(
        &mut self,
        config: &Config,
        change: impl FnOnce(&mut playback::Buttons),
    ) -> io::Result<()> {
        let speed = playback::config(config).fast_forward_speed;
        let mut buttons = std::mem::take(&mut self.playback);
        let result = buttons.update(change, |command| match command {
            Command::RewindHold(held) => self.send(BenchCommand::RewindHold(held)),
            Command::FastForward(held) => {
                self.send(BenchCommand::FastForward(held.then_some(speed)))
            }
            _ => Ok(0),
        });
        self.playback = buttons;
        result
    }

    pub(super) fn state(&self) -> BenchState {
        self.runtime.state()
    }

    pub(super) const fn slots(&self) -> &[Option<slots::Slot>; SLOT_COUNT] {
        &self.slots
    }

    pub(super) fn model(state: &BenchState, saved: bool) -> LockedTime {
        LockedTime {
            paused: state.paused,
            rejoining: state.rejoining,
            rewinding: state.rewinding,
            can_rewind: state.rewind.is_some_and(|turns| turns > 0),
            slot_saved: saved,
            balance: state.balance.percent(),
            same_clock: state.same_clock,
        }
    }

    fn close(self) -> io::Result<()> {
        #[cfg(test)]
        let limit = leaving::TEST_PATIENCE;
        #[cfg(not(test))]
        let limit = leaving::PATIENCE;
        self.runtime.shutdown_within(limit)
    }
}

/// Who plays where, by host player.
fn routes(active: Screen, controllers: Controllers) -> Vec<Route> {
    (0..PLAYERS)
        .map(|player| match controllers {
            Controllers::Active => Route::Seat {
                seat: seat(active),
                port: player,
            },
            Controllers::Both => Route::Mirror {
                seats: Screen::BOTH.map(|screen| (seat(screen), player)).into(),
            },
            Controllers::Each => Route::Seat {
                seat: SeatIndex(player % 2),
                port: player / 2,
            },
        })
        .collect()
}

fn saved_controllers(config: &Config) -> Option<Controllers> {
    match config.options.get(CONTROLLERS)?.as_str() {
        "active" => Some(Controllers::Active),
        "both" => Some(Controllers::Both),
        "each" => Some(Controllers::Each),
        _ => None,
    }
}

const fn controllers_name(controllers: Controllers) -> &'static str {
    match controllers {
        Controllers::Active => "active",
        Controllers::Both => "both",
        Controllers::Each => "each",
    }
}

fn saved_balance(config: &Config) -> Balance {
    let saved = config.options.get(BALANCE);
    Balance::new(saved.and_then(|text| text.parse().ok()).unwrap_or(0))
}

/// What becomes of screen 2 when both games start again.
pub(super) enum Second {
    Keep,
    Replace(Box<launch::Staged>),
    Close,
}

/// Where a game was when it stopped.
struct Kept {
    image: Vec<u8>,
    /// It ran until it was held.
    running: bool,
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn bench(&self) -> Option<&Bench> {
        self.compare.as_ref()?.bench.as_deref()
    }

    pub(super) fn bench_mut(&mut self) -> Option<&mut Bench> {
        self.compare.as_mut()?.bench.as_deref_mut()
    }

    fn lock_refused(&mut self, reason: String) {
        self.dialog = Some(Dialog::plain(
            &t!("shell-notice-lock-refused-title"),
            vec![reason],
        ));
    }

    /// The Lock time switch.
    fn lock_time(&mut self, lock: bool) {
        let Some(compare) = &self.compare else {
            return;
        };
        if compare.bench.is_some() == lock {
            return;
        }
        let strict = |running: &Running| running.core.runtime.status().integrity;
        if lock
            && (self.achievements.is_hardcore_active()
                || self.game.as_ref().is_some_and(strict)
                || strict(&compare.running))
        {
            self.lock_refused(t!("shell-notice-lock-hardcore"));
            return;
        }
        self.regroup(lock, Second::Keep, true);
    }

    /// Stage a running game again, if that gives the same game back.
    pub(super) fn restage(&self, running: &Running) -> Result<launch::Staged, String> {
        if running.companion.is_some() || running.lighter_execution() {
            return Err(t!("shell-notice-lock-media", title = running.title.clone()));
        }
        self.restage_file(running)
    }

    /// [`Self::restage`] for a caller that attaches the companion disc again
    /// and checks the profile.
    pub(super) fn restage_file(&self, running: &Running) -> Result<launch::Staged, String> {
        let other = || t!("shell-notice-lock-media", title = running.title.clone());
        if running.hosted.is_some()
            || running.linked
            || running.xband.is_some()
            || running.live_m92
            || running.pcb_path.is_some()
        {
            return Err(other());
        }
        let mut staged = self
            .stage(&running.locator)
            .map_err(|refusal| refusal.problem.message_in(self.bridge.locale()))?;
        // It runs, so the player has left out a save that does not fit.
        staged.leave_unfit_save();
        let same = staged.key == running.key
            && staged
                .staged_profile()
                .is_none_or(|profile| profile == top_host_api::ExecutionProfile::Exact)
            && !staged.is_libretro()
            && super::game_switch::staged_disc(&staged).is_some()
                == (running.cd.is_some() && running.companion.is_none())
            && super::game_switch::staged_mdplus(&staged).is_some() == running.mdplus.is_some();
        if same { Ok(staged) } else { Err(other()) }
    }

    fn on_screen(&mut self, screen: Screen) -> Option<&mut Running> {
        match screen {
            Screen::One => self.game.as_mut(),
            Screen::Two => self.compare.as_mut().map(Compare::running_mut),
        }
    }

    /// Wait for an answer of a game while both screens keep being drained: on
    /// a bench, a full queue of either would stop the other.
    fn wait_for_screens<T>(
        &mut self,
        mut answer: impl FnMut(&mut [Vec<Event>; 2]) -> Option<io::Result<T>>,
    ) -> io::Result<T> {
        #[cfg(test)]
        let deadline = self.patience.map(|_| Instant::now() + PATIENCE);
        #[cfg(not(test))]
        let deadline = Some(Instant::now() + PATIENCE);
        let mut events = [Vec::new(), Vec::new()];
        let result = loop {
            for (screen, events) in Screen::BOTH.into_iter().zip(&mut events) {
                if let Some(running) = self.on_screen(screen) {
                    running.core.drain(events);
                }
            }
            if let Some(result) = answer(&mut events) {
                break result;
            }
            if deadline.is_some_and(|until| Instant::now() > until) {
                break Err(io::ErrorKind::TimedOut.into());
            }
            thread::sleep(Duration::from_millis(1));
        };
        let [one, two] = events;
        for event in one {
            self.event(event);
        }
        for event in two {
            self.compare_event(event);
        }
        result
    }

    /// Pause a game, write its save and take its state.
    fn keep(&mut self, screen: Screen) -> io::Result<Kept> {
        let gone = || io::Error::from(io::ErrorKind::BrokenPipe);
        let held = self.on_screen(screen).ok_or_else(gone)?;
        let reply = held.core.runtime.hold()?;
        let running = self.wait_for_screens(|_| match reply.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(gone())),
        })?;
        let state = self.state_of(screen);
        if state.is_err() && running {
            self.go_on(screen);
        }
        state.map(|image| Kept { image, running })
    }

    fn state_of(&mut self, screen: Screen) -> io::Result<Vec<u8>> {
        let held = self.on_screen(screen).ok_or(io::ErrorKind::BrokenPipe)?;
        let label = String::new();
        let asked = held.core.send(Command::Save { label })?;
        self.wait_for_screens(|events| {
            let events = &mut events[screen.index()];
            let at = events
                .iter()
                .position(|event| matches!(event, Event::Command { tag, .. } if *tag == asked))?;
            let Event::Command { result, .. } = events.remove(at) else {
                return None;
            };
            Some(match result {
                Ok(Reply::State(image)) => Ok(image),
                other => Err(io::Error::other(format!("{other:?}"))),
            })
        })
    }

    fn go_on(&mut self, screen: Screen) {
        if let Some(running) = self.on_screen(screen)
            && let Err(error) = running.send_pause(Command::Resume, false)
        {
            self.report(error);
        }
    }

    /// Start both games again, on one bench or each on its own, where they
    /// are now. Whatever goes wrong before they stop leaves them as they were.
    /// `tell` says that both go on, when the player asked for the move.
    #[allow(clippy::too_many_lines)] // One path from the running games to their successors.
    pub(super) fn regroup(&mut self, lock: bool, second: Second, tell: bool) {
        let (Some(game), Some(compare)) = (&self.game, &self.compare) else {
            return;
        };
        self.load_trace = crate::load_trace::Trace::start();
        let locator = game.locator.clone();
        let titles = [game.title.clone(), compare.running.title.clone()];
        let keeps = matches!(second, Second::Keep);
        let staged = self.restage(game).and_then(|one| {
            Ok(match second {
                Second::Keep => (one, Some(self.restage(&compare.running)?)),
                Second::Replace(staged) => (one, Some(*staged)),
                Second::Close => (one, None),
            })
        });
        let (one, two) = match staged {
            Ok(staged) => staged,
            Err(reason) => {
                self.lock_refused(reason);
                return;
            }
        };
        // A replacement on a locked bench must meet the same Exact
        // requirement as the two retained seats checked by restage.
        if let Some(refusal) = two
            .as_ref()
            .and_then(|staged| self.profile_conflict(staged))
        {
            self.lock_refused(refusal.problem.message_in(self.bridge.locale()));
            return;
        }
        if lock
            && two
                .as_ref()
                .and_then(launch::Staged::staged_profile)
                .is_some_and(|profile| profile != top_host_api::ExecutionProfile::Exact)
        {
            self.lock_refused(self.bridge.locale().t("execution-locked"));
            return;
        }
        let mut kept = Vec::new();
        for (screen, title) in Screen::BOTH.into_iter().zip(titles) {
            if screen == Screen::Two && !keeps {
                continue;
            }
            match self.keep(screen) {
                Ok(state) => kept.push(state),
                Err(error) => {
                    self.diagnostic(format_args!("No state of {title}: {error}"));
                    if kept.iter().any(|state| state.running) {
                        self.go_on(Screen::One);
                    }
                    self.lock_refused(t!("shell-notice-lock-no-state", title = title));
                    return;
                }
            }
        }
        // Both stop at the same moment and go on together.
        let running = kept.iter().any(|state| state.running);
        let mut kept = kept.into_iter().map(|state| state.image);
        let (Some(first), second) = (kept.next(), kept.next()) else {
            return;
        };

        // The games are safe in memory and on disk. From here on they stop.
        let Some(compare) = self.compare.take() else {
            return;
        };
        self.presenter.compare.set(None);
        let Compare {
            running: old,
            active,
            controllers,
            bench: old_bench,
        } = compare;
        let Running { core, files, .. } = old;
        if let (_, Err(error)) = self.stop_game(core.runtime, &files.save) {
            self.report(error);
        }
        if lock {
            match self.form_bench(&one) {
                Ok(forming) => self.forming = Some(forming),
                Err(error) => self.report(error),
            }
        }
        let was_locked = old_bench.is_some();
        let started = self.launch_id;
        // This starts a game that was already chosen, so it is not the answer
        // to an archive opened as a whole.
        self.opened_whole = None;
        if let Err(error) = self.switch(one, None, None) {
            self.report(error);
        }
        let rejoin = Rejoin {
            old_bench,
            locator,
            first,
            second,
            running,
            two,
            lock,
            tell,
            was_locked,
            active,
            controllers,
        };
        if let Some(starting) = &mut self.starting {
            starting.then = After::Rejoin(Box::new(rejoin));
        } else {
            self.rejoin(rejoin, self.launch_id != started);
        }
    }

    /// The rest of [`Self::regroup`], once screen 1's game has started again
    /// or has failed to.
    pub(super) fn rejoin(&mut self, rejoin: Rejoin, started: bool) {
        let Rejoin {
            old_bench,
            locator,
            first,
            second,
            running,
            two,
            lock,
            tell,
            was_locked,
            active,
            controllers,
        } = rejoin;
        if let Some(bench) = old_bench
            && let Err(error) = bench.close()
        {
            self.report(error);
        }
        if !started {
            // `switch` said why. Without its bench the old game cannot go on.
            self.forming = None;
            if was_locked {
                self.restart_alone(&locator, first, running);
            } else if running {
                self.go_on(Screen::One);
            }
            return;
        }
        let Some(two) = two else {
            self.put_back(Screen::One, first, running);
            return;
        };
        let on_bench = self.forming.is_some();
        let first = if on_bench {
            first
        } else {
            // On its own it goes on now, not when screen 2 is ready.
            self.put_back(Screen::One, first, running);
            Vec::new()
        };
        let controllers = if self.forming.is_some() {
            saved_controllers(&self.config.settings).unwrap_or(controllers)
        } else if controllers == Controllers::Each {
            Controllers::Active
        } else {
            controllers
        };
        let rest = Rejoin {
            old_bench: None,
            locator,
            first,
            second,
            running,
            two: None,
            lock: on_bench,
            // Without its bench, a lock did not happen.
            tell: tell && on_bench == lock,
            was_locked,
            active,
            controllers,
        };
        self.start_screen_two(
            two,
            (false, false),
            starting_two::Asked::Rejoin(Box::new(rest)),
        );
    }

    /// The end of [`Self::rejoin`], once screen 2's game has been built.
    pub(super) fn rejoined(
        &mut self,
        rejoin: Rejoin,
        title: &str,
        result: Result<Running, crate::load_error::Problem>,
    ) {
        let Rejoin {
            locator,
            first,
            second,
            running,
            lock: on_bench,
            tell,
            active,
            controllers,
            ..
        } = rejoin;
        // The bench holds back everything else until these loads are answered,
        // and then goes on by itself.
        let waits = SeatsRejoin {
            seats: [Some(Screen::One), second.as_ref().map(|_| Screen::Two)]
                .into_iter()
                .flatten()
                .map(seat)
                .collect(),
            resume: running,
        };
        let second_started = match result {
            Ok(running) => self
                .power_on(active, controllers, waits)
                .map(|bench| Compare {
                    running,
                    active,
                    controllers,
                    bench,
                }),
            Err(problem) => Err(io::Error::other(format!(
                "{} {}",
                problem.summary, problem.detail
            ))),
        };
        match second_started {
            Ok(compare) => self.compare = Some(compare),
            Err(error) => {
                if on_bench {
                    self.restart_alone(&locator, first, running);
                }
                self.dialog = Some(Dialog::plain(
                    &format!("\u{201c}{title}\u{201d} did not start on screen 2"),
                    vec![error.to_string()],
                ));
                return;
            }
        }
        self.apply_compare_focus();
        if tell {
            let notice = if on_bench {
                t!("shell-notice-lock-on")
            } else {
                t!("shell-notice-lock-off")
            };
            self.notify(notice, 4.);
        }
        #[cfg(test)]
        if let Some(before) = self.before_rejoin_loads.take()
            && let Some(running) = self.on_screen(Screen::Two)
        {
            before(&running.core.runtime);
        }
        if self.bench().is_some() {
            for (screen, image) in [(Screen::One, Some(first)), (Screen::Two, second)] {
                if let (Some(running), Some(image)) = (self.on_screen(screen), image)
                    && let Err(error) = running.core.send(Command::Load(image))
                {
                    self.report(error);
                }
            }
            return;
        }
        if let Some(image) = second {
            self.put_back(Screen::Two, image, running);
        }
    }

    /// Continue a game that has just started on its own where it was before.
    pub(super) fn put_back(&mut self, screen: Screen, image: Vec<u8>, running: bool) {
        let Some(game) = self.on_screen(screen) else {
            return;
        };
        let result = game.core.send(Command::Load(image)).and_then(|_| {
            if running {
                return Ok(());
            }
            game.send_pause(Command::UserPause, true).map(drop)
        });
        if let Err(error) = result {
            self.report(error);
        }
    }

    /// Bring screen 1's game back without a bench after one failed.
    fn restart_alone(&mut self, locator: &Locator, image: Vec<u8>, running: bool) {
        self.abandon_bench();
        self.opened_whole = None;
        if let Err(error) = self.close() {
            self.report(error);
        }
        match self.stage(locator) {
            Ok(mut staged) => {
                staged.leave_unfit_save();
                let before = self.launch_id;
                if let Err(error) = self.switch(staged, None, None) {
                    self.report(error);
                }
                let then = After::PutBack { image, running };
                if let Some(starting) = &mut self.starting {
                    starting.then = then;
                } else {
                    self.after_start(then, self.launch_id != before);
                }
            }
            Err(refusal) => self.refused(refusal),
        }
    }

    fn form_bench(&mut self, staged: &launch::Staged) -> io::Result<Forming> {
        let mut sound = RuntimeOptions::default();
        let audio = self.start_game_audio(staged, &mut sound);
        let config = &self.config.settings;
        let rewind = playback::config(config);
        let input = Gated::new(self.input.clone(), open_gate(), self.gates.clone());
        let bench = BenchRuntime::start(
            self.clock.clone(),
            BenchOptions {
                input: Some(Box::new(input)),
                audio_device: sound.audio_device,
                audio: AudioConfig {
                    output: config.master_volume,
                    ..self.audio_config
                },
                balance: saved_balance(config),
                record: false,
                early_starts: false,
                rewind_seconds: if rewind.may_rewind() {
                    rewind.rewind_seconds
                } else {
                    0
                },
                rewind_bytes: rewind.rewind_bytes,
            },
        )?;
        Ok(Forming { bench, audio })
    }

    /// End a bench that was forming for a start that is given up.
    pub(super) fn abandon_bench(&mut self) {
        if let Some(Forming { bench, .. }) = self.forming.take() {
            #[cfg(test)]
            let limit = leaving::TEST_PATIENCE;
            #[cfg(not(test))]
            let limit = leaving::PATIENCE;
            let _ = bench.shutdown_within(limit);
        }
    }

    /// Put the games of the forming bench on one timeline. `None` without one.
    fn power_on(
        &mut self,
        active: Screen,
        controllers: Controllers,
        rejoin: SeatsRejoin,
    ) -> io::Result<Option<Box<Bench>>> {
        let Some(Forming { bench, .. }) = self.forming.take() else {
            return Ok(None);
        };
        let router = InputRouter::new(routes(active, controllers));
        bench.power_on_rejoining(Vec::new(), router.clone(), rejoin)?;
        let identity = bench.state().identity.unwrap_or_default();
        let states = self.folders.path(DataFolder::States, &self.config.settings);
        let files = BenchSlots::new(&states.join("bench"), identity);
        let mut bench = Bench {
            runtime: bench,
            tag: 0,
            asked: HashMap::new(),
            pause_intent: None,
            playback: playback::Buttons::default(),
            routed: Some(router),
            route_waits: false,
            files,
            slots: std::array::from_fn(|_| None),
        };
        for number in 1..=10 {
            let slot = SlotNumber::new(number).expect("ten slots");
            match slots::Slot::read_bench(&bench.files.path(number)) {
                Ok(saved) => bench.slots[slot.index()] = saved,
                Err(error) => self.report(error),
            }
        }
        Ok(Some(Box::new(bench)))
    }

    /// End the comparison at the player's wish. Screen 1 plays on.
    pub(super) fn close_screen_two(&mut self) -> io::Result<()> {
        if self.bench().is_some() {
            self.regroup(false, Second::Close, false);
            return Ok(());
        }
        self.leave_compare()
    }

    /// Whether both games are still on their way to where they were, and say
    /// so. The controls are dimmed then, and the bench would refuse as well.
    fn still_rejoining(&mut self) -> bool {
        let rejoining = self.bench_rejoining();
        if rejoining {
            self.notify(t!("shell-compare-rejoining"), 2.);
        }
        rejoining
    }

    pub(super) fn bench_rejoining(&self) -> bool {
        self.bench().is_some_and(|bench| bench.state().rejoining)
    }

    /// Whether a change of the clock is for both games while one of them waits.
    pub(super) fn clock_waits(&self) -> bool {
        self.bench().is_some_and(|bench| {
            let state = bench.state();
            state.same_clock == Some(true) && state.seats.iter().any(|seat| seat.held)
        })
    }

    /// The commands of the locked column, and what the menus, the toolbar and
    /// the hotkeys ask of the game while both share one timeline.
    pub(super) fn bench_command(
        &mut self,
        command: CompareCommand,
        slot: SlotNumber,
    ) -> io::Result<()> {
        if let CompareCommand::LockTime(lock) = command {
            self.lock_time(lock);
            return Ok(());
        }
        if !matches!(command, CompareCommand::Balance(_)) && self.still_rejoining() {
            return Ok(());
        }
        let Some(bench) = self.bench_mut() else {
            return Ok(());
        };
        match command {
            CompareCommand::Wait(screen, true) => {
                bench.send(BenchCommand::Hold(seat(screen)))?;
            }
            CompareCommand::Wait(screen, false) => {
                bench.send(BenchCommand::Release(seat(screen)))?;
            }
            CompareCommand::AdvanceOnly(screen) => {
                bench.send(BenchCommand::Advance(seat(screen)))?;
            }
            CompareCommand::TogglePauseBoth => {
                let paused = bench.paused();
                bench.set_paused(!paused)?;
            }
            CompareCommand::RewindBoth => {
                if !bench.paused() {
                    bench.set_paused(true)?;
                }
                bench.send(BenchCommand::StepBack)?;
            }
            CompareCommand::SaveBoth => {
                let tag = bench.send(BenchCommand::Save)?;
                bench.asked.insert(tag, Asked::Save(slot));
            }
            CompareCommand::LoadBoth => match bench.files.read(slot.get())? {
                Some(bytes) => {
                    let tag = bench.send(BenchCommand::Load(bytes))?;
                    bench.asked.insert(tag, Asked::Load(slot));
                }
                None => self.notify(t!("shell-compare-slot-empty"), 3.),
            },
            CompareCommand::SameClock(on) => {
                // One reading of the host for both.
                let date = if on {
                    Some(crate::launch::clock::host_now()?.civil())
                } else {
                    None
                };
                let tag = bench.send(BenchCommand::SetSameClock(date))?;
                bench.asked.insert(tag, Asked::Clock);
            }
            CompareCommand::Balance(percent) => {
                bench.send(BenchCommand::SetBalance(Balance::new(percent)))?;
                let options = &mut self.config.settings.options;
                options.insert(BALANCE.into(), percent.to_string());
                self.defer_config_save();
            }
            _ => {}
        }
        Ok(())
    }

    /// Store who plays where, for the next time.
    pub(super) fn remember_controllers(&mut self, controllers: Controllers) {
        self.config
            .settings
            .options
            .insert(CONTROLLERS.into(), controllers_name(controllers).into());
        self.defer_config_save();
    }

    /// Whether a playback command from the menus, the toolbar or a hotkey
    /// belongs to both games.
    pub(super) fn routes_to_bench(&self, command: ShellCommand) -> bool {
        self.bench().is_some()
            && matches!(
                command,
                ShellCommand::TogglePause
                    | ShellCommand::Continue
                    | ShellCommand::AdvanceFrame
                    | ShellCommand::RewindField
                    | ShellCommand::ToggleFastForward
                    | ShellCommand::SaveSlot(_)
                    | ShellCommand::LoadSlot(_)
            )
    }

    pub(super) fn bench_shell_command(&mut self, command: ShellCommand) -> io::Result<()> {
        if command != ShellCommand::ToggleFastForward && self.still_rejoining() {
            return Ok(());
        }
        let selected = self.shell.selected_slot();
        let (command, slot) = match command {
            ShellCommand::TogglePause => (CompareCommand::TogglePauseBoth, selected),
            ShellCommand::RewindField => (CompareCommand::RewindBoth, selected),
            ShellCommand::SaveSlot(slot) => (CompareCommand::SaveBoth, slot),
            ShellCommand::LoadSlot(slot) => (CompareCommand::LoadBoth, slot),
            ShellCommand::Continue => {
                if let Some(bench) = self.bench_mut()
                    && bench.paused()
                {
                    bench.set_paused(false)?;
                }
                return Ok(());
            }
            ShellCommand::AdvanceFrame => {
                // Both run a field. One that waits cannot set the pace.
                let active = self.compare_active().unwrap_or_default();
                let Some(bench) = self.bench_mut() else {
                    return Ok(());
                };
                if !bench.paused() {
                    bench.set_paused(true)?;
                }
                let seats = bench.state().seats;
                let waits =
                    |screen: Screen| seats.get(screen.index()).is_some_and(|seat| seat.held);
                let pace = Screen::BOTH.into_iter().find(|&screen| !waits(screen));
                let pace = if waits(active) { pace } else { Some(active) };
                if let Some(running) = pace.and_then(|screen| self.on_screen(screen)) {
                    running.core.send(Command::RunField)?;
                }
                return Ok(());
            }
            ShellCommand::ToggleFastForward => {
                return self.bench_holds(|buttons| {
                    buttons.fast_forward_latched = !buttons.fast_forward_latched;
                });
            }
            _ => return Ok(()),
        };
        self.bench_command(command, slot)
    }

    /// Change what is held of Rewind and Fast-forward.
    pub(super) fn bench_holds(
        &mut self,
        change: impl FnOnce(&mut playback::Buttons),
    ) -> io::Result<()> {
        // A Rewind held since before the games are back starts once they are.
        let rejoining = self.bench_rejoining();
        let config = &self.config.settings;
        let bench = self.compare.as_mut().and_then(|c| c.bench.as_deref_mut());
        bench.map_or(Ok(()), |bench| {
            bench.hold(config, |buttons| {
                change(buttons);
                if rejoining {
                    buttons.shell.rewind = false;
                    buttons.pad_rewind = false;
                }
            })
        })
    }

    /// The playback settings changed.
    pub(super) fn bench_playback_edit(&mut self) -> io::Result<()> {
        let playback = playback::config(&self.config.settings);
        let seconds = if playback.may_rewind() {
            playback.rewind_seconds
        } else {
            0
        };
        if let Some(bench) = self.bench_mut() {
            let bytes = playback.rewind_bytes;
            bench.send(BenchCommand::SetRewind { seconds, bytes })?;
        }
        Ok(())
    }

    /// Take what the bench has to say. Returns whether anything changed.
    pub(super) fn refresh_bench(&mut self) -> bool {
        let Some(bench) = self.bench() else {
            return false;
        };
        let route = bench.route_waits && !bench.state().rejoining;
        let notices: Vec<_> = bench.runtime.notices().try_iter().collect();
        if route {
            self.apply_compare_focus();
        }
        let changed = !notices.is_empty();
        for notice in notices {
            match notice {
                BenchNotice::FieldsReset => self.bench_fields.clear(),
                BenchNotice::Field(field) => self.bench_fields.push(input_field(field)),
                BenchNotice::Command { tag, result } => self.bench_reply(tag, result),
                BenchNotice::Fault { seat, fault } => {
                    let screen = Screen::BOTH.get(usize::from(seat.0)).copied();
                    let game = screen.and_then(|screen| self.on_screen(screen));
                    let title = game.map(|game| game.title.clone()).unwrap_or_default();
                    self.report(t!(
                        "shell-notice-both-failed",
                        error = format!("{title}: {fault:?}")
                    ));
                }
                BenchNotice::ClocksApart(seat) => self.clocks_apart(seat),
                BenchNotice::Refused(error) => {
                    self.report(t!("shell-notice-both-failed", error = format!("{error:?}")));
                }
                // The events of the game say why it stopped, and no log is
                // kept here.
                BenchNotice::Stopped(_) | BenchNotice::LogShortened(_) => {}
            }
        }
        changed
    }

    fn clocks_apart(&mut self, seat: SeatIndex) {
        let screen = usize::from(seat.0) + 1;
        self.report(t!("shell-compare-clock-apart", screen = screen));
    }

    fn bench_reply(&mut self, tag: u64, result: Result<BenchReply, BenchCommandError>) {
        let Some(bench) = self.bench_mut() else {
            return;
        };
        if bench.pause_intent.is_some_and(|(sent, _)| sent == tag) {
            bench.pause_intent = None;
        }
        let asked = bench.asked.remove(&tag);
        let failed = |error: String| t!("shell-notice-both-failed", error = error);
        match (asked, result) {
            (Some(Asked::Save(slot)), Ok(BenchReply::State(bytes))) => {
                let written = bench
                    .files
                    .write(slot.get(), &bytes)
                    .and_then(|()| slots::Slot::read_bench(&bench.files.path(slot.get())));
                match written {
                    Ok(saved) => {
                        bench.slots[slot.index()] = saved;
                        self.notify(t!("shell-notice-both-saved", slot = slot.get()), 2.);
                    }
                    Err(error) => self.report(failed(error.to_string())),
                }
            }
            (Some(Asked::Load(slot)), Ok(_)) => {
                self.notify(t!("shell-notice-both-loaded", slot = slot.get()), 2.);
            }
            (_, Err(BenchCommandError::NoHistory)) => {
                self.notify(t!("shell-compare-no-rewind"), 2.);
            }
            (_, Err(BenchCommandError::Rejoining)) => {
                self.notify(t!("shell-compare-rejoining"), 2.);
            }
            // Between the click and the command the other screen began to wait.
            (Some(Asked::Clock), Err(BenchCommandError::Bench(BenchError::Held(_)))) => {
                self.notify(t!("shell-compare-clock-waits"), 3.);
            }
            (Some(Asked::Clock), Err(BenchCommandError::Clock(seat, _))) => {
                self.clocks_apart(seat);
            }
            (Some(Asked::Clock), Ok(_)) => self.clocks.due = None,
            (_, Err(error)) => self.report(failed(format!("{error:?}"))),
            (_, Ok(_)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every port has one player at most, or the bench refuses the route.
    #[test]
    fn no_port_has_two_players() {
        for controllers in [Controllers::Active, Controllers::Both, Controllers::Each] {
            let mut ports = Vec::new();
            for route in routes(Screen::Two, controllers) {
                match route {
                    Route::Seat { seat, port } | Route::Mapped { seat, port, .. } => {
                        ports.push((seat, port));
                    }
                    Route::Mirror { seats } => ports.extend(seats),
                }
            }
            let players = ports.len();
            ports.sort_unstable();
            ports.dedup();
            assert_eq!(ports.len(), players, "{controllers:?}");
        }
        assert_eq!(
            routes(Screen::One, Controllers::Each)[..3],
            [(0, 0), (1, 0), (0, 1)].map(|(seat, port)| Route::Seat {
                seat: SeatIndex(seat),
                port,
            })
        );
    }

    #[test]
    fn the_choices_come_back_from_the_settings() {
        let mut config = Config::default();
        assert_eq!(saved_controllers(&config), None);
        assert_eq!(saved_balance(&config), Balance::SPLIT);
        for controllers in [Controllers::Active, Controllers::Both, Controllers::Each] {
            let name = controllers_name(controllers).to_owned();
            config.options.insert(CONTROLLERS.into(), name);
            assert_eq!(saved_controllers(&config), Some(controllers));
        }
        config.options.insert(BALANCE.into(), "-100".into());
        assert_eq!(saved_balance(&config), Balance::LEFT);
        config.options.insert(BALANCE.into(), "loud".into());
        assert_eq!(saved_balance(&config), Balance::SPLIT);
    }
}
