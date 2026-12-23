// SPDX-License-Identifier: MPL-2.0
//! The compare view's host side (issue #291): a second session, screen 2,
//! running beside the ordinary game, screen 1.
//!
//! Screen 1 stays `Desktop::game`, so every tool keeps working on it.
//! Screen 2 is a [`Running`] built by the same staging and spawn path
//! (`assemble_running`), driven only by the compare column: load and
//! save state, rewind, step and pause.
//!
//! Controllers reach a session through its [`Gated`] provider. Without
//! sync only the active screen's gate is open; with sync both are, and
//! each screen maps the same physical pad through its own system's
//! bindings. The inactive screen is muted through its runtime's output
//! gain, so its audio pacing keeps running. Both pictures are drawn plain,
//! paced by each core's own timer.
//!
//! Screen 2 refuses media that would share a file or a device with
//! screen 1: the same game, a disc system's shared backup store, a
//! physical cartridge, an XBAND modem, a linked Game Gear pair or a live
//! M92 board.
//!
//! With time locked, both games sit on one bench ([`super::locked`]). The
//! sessions here are then the handles of its seats: the bench reads the
//! controllers and plays the sound, and the gates only say whose pointer
//! counts.
use std::{
    collections::BTreeSet,
    fs, io,
    path::Path,
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

use top_i18n::t;
use top_platform_sdl::{Window, choose_rom};
use top_runtime::{
    Command, CommandError, Event, Reply, atomic_replace,
    input::{self, Control, ControlChange, InputProvider, TrackballInput},
};
use top_ui::shell::{
    CompareCommand, CompareModel, CompareSide, Controllers, SAVE_NEEDS_PICTURE, Screen,
    ShellCommand, SlotNumber,
};

use super::{
    Desktop, Dialog, Pending, Running,
    locked::{Bench, Second},
    slots,
};
use crate::launch;

/// One session's link to the controllers, shared with its provider on the
/// core thread.
#[derive(Debug)]
pub(crate) struct GateState {
    /// The session takes the controllers.
    open: AtomicBool,
    /// The session's own playback is suspended (paused, or between fields).
    suspended: AtomicBool,
}

pub(crate) type Gate = Arc<GateState>;

/// A gate for a new session: open, as every session outside compare is.
pub(super) fn open_gate() -> Gate {
    Arc::new(GateState {
        open: AtomicBool::new(true),
        suspended: AtomicBool::new(false),
    })
}

impl GateState {
    pub(super) fn set_open(&self, open: bool) {
        self.open.store(open, Ordering::Release);
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.load(Ordering::Acquire)
    }
}

/// Every session's gate. The platform's input keeps one suspension flag for
/// all sessions (it drops typing and pad taps while set), so it follows the
/// sessions that take the controllers: suspended only when all of them are.
#[derive(Clone, Default)]
pub(crate) struct Gates(Arc<Mutex<Vec<Weak<GateState>>>>);

impl Gates {
    pub(super) fn add(&self, gate: &Gate) {
        let mut gates = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        gates.retain(|gate| gate.strong_count() > 0);
        gates.push(Arc::downgrade(gate));
    }

    /// Whether every open session is suspended, or `None` with none open.
    fn suspended(&self) -> Option<bool> {
        let gates = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut open = gates
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|gate| gate.is_open())
            .peekable();
        open.peek()?;
        Some(open.all(|gate| gate.suspended.load(Ordering::Acquire)))
    }

    /// Give the platform the suspension of the sessions now taking the
    /// controllers, after the gates changed.
    pub(super) fn sync(&self, platform: &impl InputProvider) {
        if let Some(suspended) = self.suspended() {
            platform.set_suspended(suspended);
        }
    }
}

/// An input provider that a closed gate silences. A closed gate never reads
/// the platform's shared queues (pad taps, typing, pointer motion), so the
/// session taking the controllers keeps all of them. Closing releases what
/// it had reported held, so no button sticks; opening presses what is held.
pub(crate) struct Gated<P> {
    inner: P,
    gate: Gate,
    gates: Gates,
    /// Held according to the inner provider.
    held: BTreeSet<Control>,
    /// Held according to what this provider reported.
    sent: BTreeSet<Control>,
    keys_sent: BTreeSet<Control>,
}

impl<P> Gated<P> {
    pub(crate) fn new(inner: P, gate: Gate, gates: Gates) -> Self {
        gates.add(&gate);
        Self {
            inner,
            gate,
            gates,
            held: BTreeSet::new(),
            sent: BTreeSet::new(),
            keys_sent: BTreeSet::new(),
        }
    }

    fn open(&self) -> bool {
        self.gate.is_open()
    }

    /// After a poll, release what a closed gate still reports held, or
    /// press what an opened gate has not reported yet.
    fn reconcile(&mut self, change: &mut dyn FnMut(ControlChange)) {
        let want = if self.open() {
            self.held.clone()
        } else {
            BTreeSet::new()
        };
        for &control in self.sent.difference(&want) {
            change(ControlChange {
                control,
                pressed: false,
            });
        }
        for &control in want.difference(&self.sent) {
            change(ControlChange {
                control,
                pressed: true,
            });
        }
        self.sent = want;
    }

    /// Pass one open poll's changes through in order, so a press and
    /// release in one field stay a tap.
    fn pass(
        (held, sent): (&mut BTreeSet<Control>, &mut BTreeSet<Control>),
        inner: ControlChange,
        change: &mut dyn FnMut(ControlChange),
    ) {
        Self::track(held, inner);
        Self::track(sent, inner);
        change(inner);
    }

    fn track(held: &mut BTreeSet<Control>, change: ControlChange) {
        if change.pressed {
            held.insert(change.control);
        } else {
            held.remove(&change.control);
        }
    }
}

impl<P: InputProvider> InputProvider for Gated<P> {
    fn stamp(&self) -> Option<top_runtime::input::InputStamp> {
        // Closed, the inner provider was not sampled.
        self.inner.stamp().filter(|_| self.open())
    }
    fn gun(&mut self) -> Option<top_host_api::GunInput> {
        if self.open() { self.inner.gun() } else { None }
    }
    fn set_gun(&self, input: Option<top_host_api::GunInput>) {
        self.inner.set_gun(input);
    }
    fn gba_sensors(&mut self) -> Option<top_runtime::gba_sensors::GbaSensorSample> {
        if self.open() {
            self.inner.gba_sensors()
        } else {
            None
        }
    }
    // Like the gun, writes pass through: only reads are gated.
    fn set_gba_sensors(&self, sample: Option<top_runtime::gba_sensors::GbaSensorSample>) {
        self.inner.set_gba_sensors(sample);
    }
    fn keyboard(&mut self, capacity: usize, change: &mut dyn FnMut(ControlChange)) {
        if self.open() {
            let sent = &mut self.keys_sent;
            self.inner.keyboard(capacity, &mut |key| {
                Self::track(sent, key);
                change(key);
            });
            return;
        }
        // Closed: release the keys this session still holds, and leave the
        // shared typing queue to the session that takes the controllers.
        let released: Vec<_> = self.keys_sent.iter().copied().take(capacity).collect();
        for control in released {
            self.keys_sent.remove(&control);
            change(ControlChange {
                control,
                pressed: false,
            });
        }
    }
    fn set_suspended(&self, suspended: bool) {
        self.gate.suspended.store(suspended, Ordering::Release);
        // Alone, or agreeing with every other session that takes the
        // controllers: this session may drop or resynchronize the shared
        // queues. Otherwise another open session is still playing.
        if self.open() && self.gates.suspended() == Some(suspended) {
            self.inner.set_suspended(suspended);
        }
    }
    fn mouse(&mut self) -> TrackballInput {
        if self.open() {
            self.inner.mouse()
        } else {
            TrackballInput::default()
        }
    }
    fn set_mouse(&self, input: Option<TrackballInput>) {
        self.inner.set_mouse(input);
    }
    fn sticks(&mut self) -> top_runtime::input::Sticks {
        if self.open() {
            self.inner.sticks()
        } else {
            top_runtime::input::Sticks::default()
        }
    }
    fn trackball(&mut self) -> TrackballInput {
        if self.open() {
            self.inner.trackball()
        } else {
            TrackballInput::default()
        }
    }
    fn set_trackball(&self, input: Option<TrackballInput>) {
        self.inner.set_trackball(input);
    }
    fn clear_gun_pulses(&self) {
        if self.open() {
            self.inner.clear_gun_pulses();
        }
    }
    fn poll(&mut self, field: u64, change: &mut dyn FnMut(ControlChange)) {
        // Closed, the inner provider is not sampled at all: its own last
        // sample stays where `held` is, so reopening reports the difference.
        if self.open() {
            let sets = (&mut self.held, &mut self.sent);
            self.inner.poll(field, &mut |inner| {
                Self::pass((&mut *sets.0, &mut *sets.1), inner, change);
            });
        }
        self.reconcile(change);
    }
    fn poll_with_sc_capture(&mut self, field: u64, change: &mut dyn FnMut(ControlChange)) -> bool {
        let capture = self.open() && {
            let sets = (&mut self.held, &mut self.sent);
            self.inner.poll_with_sc_capture(field, &mut |inner| {
                Self::pass((&mut *sets.0, &mut *sets.1), inner, change);
            })
        };
        self.reconcile(change);
        capture
    }
    fn release_sc_capture(&self) {
        self.inner.release_sc_capture();
    }
}

/// Screen 2 and the compare view's choices.
pub(super) struct Compare {
    pub(super) running: Running,
    pub(super) active: Screen,
    pub(super) controllers: Controllers,
    /// Both games run on one timeline. Last, so that it ends last.
    pub(super) bench: Option<Box<Bench>>,
}

/// Whether the first player, who has the pointers, plays on `screen`.
fn takes_controllers(screen: Screen, active: Screen, controllers: Controllers) -> bool {
    match controllers {
        Controllers::Active => active == screen,
        Controllers::Both => true,
        Controllers::Each => screen == Screen::One,
    }
}

impl Compare {
    pub(super) const fn running(&self) -> &Running {
        &self.running
    }

    pub(super) const fn running_mut(&mut self) -> &mut Running {
        &mut self.running
    }

    /// Screen 2's session while it is the active screen, which the
    /// playback hotkeys, menus and main toolbar then act on.
    pub(super) fn active_two(compare: Option<&Self>) -> Option<&Running> {
        compare
            .filter(|compare| compare.active == Screen::Two)
            .map(|compare| &compare.running)
    }
}

/// The system's name as the compare captions show it.
fn system_name(running: &Running) -> &'static str {
    use top_content::Family;
    if running.ngcd {
        return "Neo Geo CD";
    }
    if let Some(cd) = &running.cd {
        return match cd.reading.kind {
            top_ui::shell::DiscKind::X32Cd { .. } => "32X CD",
            top_ui::shell::DiscKind::Tdo => "3DO",
            top_ui::shell::DiscKind::PcFx { .. } => crate::launch::pcfx::NAME,
            top_ui::shell::DiscKind::NeoGeoCd => "Neo Geo CD",
            top_ui::shell::DiscKind::MegaLd => "Mega LD",
            top_ui::shell::DiscKind::MegaCd => "Mega CD",
            top_ui::shell::DiscKind::Fds => Family::Fds.label(),
        };
    }
    match running.family {
        Family::MegaDrive if running.is_pbc() => "Power Base Converter",
        Family::MegaDrive => "Mega Drive",
        Family::S32x => "32X",
        Family::MasterSystem => "Master System",
        Family::GameGear => "Game Gear",
        Family::Sg1000 => "SG-1000",
        Family::Sc3000 => "SC-3000",
        Family::NeoGeo => "Neo Geo",
        Family::NeoGeoCd => "Neo Geo CD",
        Family::Atari2600 => "Atari 2600",
        Family::NeoGeoPocket => "Neo Geo Pocket",
        Family::NeoGeoPocketColor => "Neo Geo Pocket Color",
        Family::GameBoy => "Game Boy",
        Family::GameBoyColor => "Game Boy Color",
        Family::Snes => Family::Snes.label(),
        Family::Nes => Family::Nes.label(),
        Family::Fds => Family::Fds.label(),
        Family::Lynx => Family::Lynx.label(),
        Family::PcEngine => Family::PcEngine.label(),
        Family::SuperGrafx => Family::SuperGrafx.label(),
        Family::GameBoyAdvance => Family::GameBoyAdvance.label(),
        Family::Atari5200 => Family::Atari5200.label(),
        Family::Atari8Bit => Family::Atari8Bit.label(),
        Family::Atari7800 => Family::Atari7800.label(),
        Family::Jaguar if crate::launch::jag::cd_game_key(&running.key) => "Jaguar CD",
        Family::Jaguar => Family::Jaguar.label(),
    }
}

const MEGA_CD_BRAM: &str = "Mega CD backup RAM";
const NGCD_CARD: &str = "Neo Geo CD memory card";
const MLD_BRAM: &str = "Mega LD backup RAM";
const PCFX_BACKUP: &str = "PC-FX backup memory";
/// The CD unit's EEPROM and the Memory Track, shared by every Jaguar CD disc.
const JAG_CD_SAVES: &str = "Jaguar CD save memory";

/// The backup store a disc system shares across games, if any.
fn shared_store(running: &Running) -> Option<&'static str> {
    if running.ngcd {
        return Some(NGCD_CARD);
    }
    if running.family == top_content::Family::Jaguar
        && crate::launch::jag::cd_game_key(&running.key)
    {
        return Some(JAG_CD_SAVES);
    }
    running.cd.as_ref().and_then(|cd| {
        Some(match cd.reading.kind {
            top_ui::shell::DiscKind::Tdo | top_ui::shell::DiscKind::Fds => return None,
            top_ui::shell::DiscKind::MegaCd | top_ui::shell::DiscKind::X32Cd { .. } => MEGA_CD_BRAM,
            top_ui::shell::DiscKind::NeoGeoCd => NGCD_CARD,
            top_ui::shell::DiscKind::MegaLd => MLD_BRAM,
            top_ui::shell::DiscKind::PcFx { .. } => PCFX_BACKUP,
        })
    })
}

fn staged_store(staged: &launch::Staged) -> Option<&'static str> {
    if staged.ngcd_titles().is_some() {
        Some(NGCD_CARD)
    } else if staged.sega_cd().is_some() || staged.is_x32cd() {
        Some(MEGA_CD_BRAM)
    } else if staged.mld().is_some() {
        Some(MLD_BRAM)
    } else if staged.pcfx().is_some() {
        Some(PCFX_BACKUP)
    } else if staged.family == top_content::Family::Jaguar
        && crate::launch::jag::cd_game_key(&staged.key)
    {
        Some(JAG_CD_SAVES)
    } else {
        None
    }
}

/// Why `staged` cannot run while `running` runs on the other screen: they
/// would write the same save file or backup store, or one of them owns
/// files this check cannot see (an XBAND game, Game Gear B).
fn shares_files(running: &Running, staged: &launch::Staged) -> Option<String> {
    if running.xband.is_some() || running.linked {
        return Some("Compare cannot run beside an XBAND modem or linked Game Gears.".into());
    }
    if let Some(store) = staged_store(staged).filter(|store| shared_store(running) == Some(*store))
    {
        return Some(format!(
            "Both screens would share one {store}. Choose a game for another system."
        ));
    }
    // PC Engine save memories belong to the hardware, not to a game.
    if let (Some((saves, held)), Some((other, wanted))) = (&running.pce_saves, staged.pce_saves())
        && *saves == other
        && held
            .iter()
            .zip(&wanted)
            .any(|(held, wanted)| held.is_some() && held == wanted)
    {
        return Some(
            "Both screens would share one PC Engine save memory. Choose a game for another system."
                .into(),
        );
    }
    if staged.key == running.key || staged.files.save == running.files.save {
        return Some(
            "This game is already on the other screen. Choose another port to compare with.".into(),
        );
    }
    None
}

/// Why screen 2 cannot run this game beside `game`, if it cannot.
fn conflict(game: &Running, staged: &launch::Staged) -> Option<String> {
    if staged.xband().is_some() || staged.is_xband() {
        return Some("Screen 2 cannot run an XBAND modem.".into());
    }
    if staged.is_linked() {
        return Some("Screen 2 cannot run two linked Game Gears.".into());
    }
    if staged.live_m92() || staged.pcb_path().is_some() {
        return Some("Screen 2 cannot use a cartridge in a physical slot.".into());
    }
    if shares_a7800_store(game, staged) {
        return Some("Screen 2 cannot share an Atari 7800's saved scores.".into());
    }
    shares_files(game, staged)
}

fn shares_a7800_store(game: &Running, staged: &launch::Staged) -> bool {
    staged
        .a7800_stores()
        .iter()
        .any(|store| game.a7800_stores.contains(store))
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// The screen that takes the hotkeys and audio, while compare is open.
    pub(super) fn compare_active(&self) -> Option<Screen> {
        self.compare.as_ref().map(|compare| compare.active)
    }

    /// Ask for the game to run on screen 2.
    pub(super) fn choose_compare_game(&mut self, window: &Window) -> io::Result<()> {
        if self.game.is_none() {
            return Ok(());
        }
        let (send, receive) = mpsc::channel();
        choose_rom(window, move |choice| {
            let _ = send.send(choice);
        })?;
        self.compare_picker = Some(receive);
        Ok(())
    }

    /// Take the file chosen for screen 2. Returns whether anything changed.
    pub(super) fn poll_compare_picker(&mut self) -> bool {
        let Some(receiver) = &self.compare_picker else {
            return false;
        };
        let choice = match receiver.try_recv() {
            Ok(choice) => choice,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.compare_picker = None;
                return true;
            }
        };
        self.compare_picker = None;
        match choice {
            Ok(Some(path)) => self.open_compare(&top_content::Source::file(&path)),
            Ok(None) => {}
            Err(error) => self.report(format!("Could not choose a game for screen 2. {error}")),
        }
        true
    }

    fn refuse_compare(&mut self, source: &top_content::Source, lines: Vec<String>) {
        self.dialog = Some(Dialog::plain(
            &format!(
                "\u{201c}{}\u{201d} did not start on screen 2",
                source.title()
            ),
            lines,
        ));
    }

    /// Start `source` on screen 2, beside the running game. A game screen 2
    /// cannot run leaves the current one, if any, running.
    pub(super) fn open_compare(&mut self, source: &top_content::Source) {
        let Some(game) = &self.game else {
            self.notify("Start a game first: it becomes screen 1.".into(), 5.);
            return;
        };
        if self.starting.is_some() {
            self.refuse_compare(
                source,
                vec!["The game for screen 1 is still starting. Try again when it runs.".into()],
            );
            return;
        }
        // Screen 2 has a trace of its own; screen 1's stays with its launch.
        let first = std::mem::replace(&mut self.load_trace, crate::load_trace::Trace::start());
        let staged = self.stage(source);
        self.load_trace = first;
        let staged = match staged {
            Ok(staged) => staged,
            Err(refusal) => {
                self.refuse_compare(
                    source,
                    vec![refusal.problem.summary, refusal.problem.detail],
                );
                return;
            }
        };
        if let Some(reason) = conflict(game, &staged) {
            self.refuse_compare(source, vec![reason]);
            return;
        }
        if self.bench().is_some() {
            // Nobody joins a running bench: both start again.
            self.regroup(true, Second::Replace(Box::new(staged)));
            return;
        }
        // The screen 2 being replaced shuts down first, so its saves are on
        // disk before its replacement reads them, even for the same game.
        let (active, controllers) = self
            .compare
            .as_ref()
            .map_or((Screen::One, Controllers::Active), |compare| {
                (compare.active, compare.controllers)
            });
        if let Some(previous) = self.compare.take() {
            self.presenter.compare.set(None);
            let Running { core, files, .. } = previous.running;
            if let (_, Err(error)) = self.stop_game(core.runtime, &files.save) {
                self.report(format!("Screen 2 stopped with an error: {error}"));
            }
        }
        let focus = (
            takes_controllers(Screen::Two, active, controllers),
            active == Screen::Two,
        );
        let running = match self.start_screen_two(staged, focus) {
            Ok(running) => running,
            Err(refusal) => {
                // Screen 1 takes the controllers again if screen 2 had them.
                self.apply_compare_focus();
                self.refuse_compare(
                    source,
                    vec![refusal.problem.summary, refusal.problem.detail],
                );
                return;
            }
        };
        let title = running.title.clone();
        self.compare = Some(Compare {
            running,
            active,
            controllers,
            bench: None,
        });
        self.apply_compare_focus();
        self.notify(format!("Screen 2: {title}"), 3.);
    }

    /// Start a staged game for screen 2: running, or waiting for its bench to
    /// be powered on while one forms. Resume goes last, so a slow slot read
    /// cannot make the game play unseen. No game is held for this one, so a
    /// core that has gone by then is simply refused.
    pub(super) fn start_screen_two(
        &mut self,
        staged: launch::Staged,
        focus: (bool, bool),
    ) -> Result<Running, launch::Refusal> {
        self.save_is_free(&staged.files.save)
            .map_err(|error| staged.refusal(&error))?;
        let (options, audio, input_gate) = self.start_options(&staged, focus);
        let trace = staged.trace.clone();
        let startup_span = trace.step("runtime_startup");
        let core = staged.spawn(self.clock.clone(), options)?;
        drop(startup_span);
        // Resume can still fail once `staged` has become the running game.
        let gone = staged.refusal(&io::ErrorKind::BrokenPipe.into());
        let assemble_span = trace.step("assemble_running");
        let media = (
            super::game_switch::staged_disc(&staged),
            super::game_switch::staged_mdplus(&staged),
            None,
        );
        let diagnostic_media = staged.diagnostic_media(None);
        let mut running = self.assemble_running(
            staged,
            (core, audio, input_gate),
            media,
            (
                crate::diagnostic_log::Run::new(),
                diagnostic_media,
                None,
                None,
            ),
        );
        drop(assemble_span);
        drop(running.load_wait.take());
        let slots_span = trace.step("savestate_slots");
        for number in 1..=10 {
            let slot = SlotNumber::new(number).expect("ten slots");
            match slots::Slot::read(&running.slot_path(slot)) {
                Ok(image) => running.slots[slot.index()] = image,
                Err(error) => self.report(error),
            }
        }
        drop(slots_span);
        if self.forming.is_none() && running.send_pause(Command::Resume, false).is_err() {
            return Err(gone);
        }
        self.log_slow_launch(&trace, &running.source.path.display().to_string());
        running.load_trace.finish("compare");
        Ok(running)
    }

    /// Close screen 2 and return to the ordinary view. With time locked this
    /// ends screen 1's game as well: `close_screen_two` lets it play on.
    pub(super) fn leave_compare(&mut self) -> io::Result<()> {
        self.compare_picker = None;
        self.presenter.compare.set(None);
        self.presenter.compare_rect = None;
        let Some(compare) = self.compare.take() else {
            return Ok(());
        };
        self.apply_compare_focus();
        let Running { core, files, .. } = compare.running;
        self.stop_game(core.runtime, &files.save).1
    }

    /// `(takes_controllers, audible)` for a session starting on `screen`.
    pub(super) fn compare_focus(&self, screen: Screen) -> (bool, bool) {
        self.compare.as_ref().map_or((true, true), |compare| {
            (
                takes_controllers(screen, compare.active, compare.controllers),
                compare.active == screen,
            )
        })
    }

    /// Why a game starting on screen 1 cannot run beside screen 2.
    pub(super) fn compare_conflict(&self, staged: &launch::Staged) -> Option<String> {
        let compare = self.compare.as_ref()?;
        if staged.xband().is_some() || staged.is_xband() || staged.is_linked() {
            return Some("Compare cannot run beside an XBAND modem or linked Game Gears.".into());
        }
        if shares_a7800_store(&compare.running, staged) {
            return Some("Screen 2 holds the saved scores this game needs.".into());
        }
        shares_files(&compare.running, staged)
    }

    /// Open the gates and set the output gain for the active screen.
    pub(super) fn apply_compare_focus(&mut self) {
        let volume = self.config.settings.master_volume;
        let mut muted = volume;
        muted.muted = true;
        let (active, controllers) = self
            .compare
            .as_ref()
            .map_or((Screen::One, Controllers::Both), |compare| {
                (compare.active, compare.controllers)
            });
        let routed = self.bench_mut().map(|bench| {
            bench.set_master_volume(volume);
            bench.route(active, controllers)
        });
        let locked = routed.is_some();
        if let Some(Err(error)) = routed {
            self.report(error);
        }
        let screens = [
            self.game.as_ref(),
            self.compare.as_ref().map(|compare| &compare.running),
        ];
        for (screen, running) in Screen::BOTH.into_iter().zip(screens) {
            let Some(running) = running else { continue };
            running
                .input_gate
                .set_open(takes_controllers(screen, active, controllers));
            if locked {
                // The bench has the sound, and its slider says who is heard.
                continue;
            }
            running
                .core
                .runtime
                .set_master_volume(if active == screen { volume } else { muted });
        }
        self.gates.sync(&self.input);
    }

    /// Drain screen 2's events and take its newest picture, on every pump.
    /// Returns whether the view changed.
    pub(super) fn refresh_compare(&mut self) -> bool {
        let spoke = self.refresh_bench();
        let Some(compare) = &mut self.compare else {
            return spoke;
        };
        if self.game.is_none() {
            if let Err(error) = self.leave_compare() {
                self.report(error);
            }
            return true;
        }
        if compare.running.core.runtime.events().disconnected() {
            let title = compare.running.title.clone();
            // A bench that is gone cannot give screen 1 back either.
            let left = self.close_screen_two().and_then(|()| self.leave_compare());
            let reason = match left {
                Err(error) => error.to_string(),
                Ok(()) => "The emulation core stopped.".into(),
            };
            self.dialog = Some(Dialog::plain(
                &format!("Screen 2 stopped: \u{201c}{title}\u{201d}"),
                vec![reason],
            ));
            return true;
        }
        let mut events = Vec::new();
        compare.running.core.drain(&mut events);
        let changed = self
            .presenter
            .take_compare(&mut compare.running.core.frames);
        let changed = changed || spoke || !events.is_empty();
        for event in events {
            self.compare_event(event);
        }
        changed
    }

    pub(super) fn compare_event(&mut self, event: Event) {
        let Some(compare) = &mut self.compare else {
            return;
        };
        let running = &mut compare.running;
        if let Event::Command { tag, .. } = &event
            && running.pause_intent.is_some_and(|(sent, _)| sent == *tag)
        {
            // The core has taken the newest pause or resume; its status rules.
            running.pause_intent = None;
        }
        let message = match event {
            Event::Command { tag, result } => match (running.pending.remove(&tag), result) {
                (Some(Pending::Save(slot)), Ok(Reply::State(bytes))) => {
                    let path = running.slot_path(slot);
                    match fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))
                        .and_then(|()| atomic_replace(&path, &bytes))
                        .and_then(|()| slots::Slot::read(&path))
                    {
                        Ok(image) => {
                            running.slots[slot.index()] = image;
                            Ok(format!("Screen 2: saved slot {}", slot.get()))
                        }
                        Err(error) => Err(format!("Screen 2: {error}")),
                    }
                }
                (Some(Pending::Load(slot)), Ok(_)) => {
                    Ok(format!("Screen 2: loaded slot {}", slot.get()))
                }
                (
                    Some(Pending::Save(_)),
                    Err(CommandError::State(top_host_api::StateError::Invalid)),
                ) => Ok(format!("Screen 2: {SAVE_NEEDS_PICTURE}")),
                (Some(Pending::Save(slot)), Err(error)) => Err(format!(
                    "Screen 2: slot {} was not saved: {error:?}",
                    slot.get()
                )),
                (Some(Pending::Load(slot)), Err(error)) => Err(format!(
                    "Screen 2: slot {} was not loaded: {error:?}",
                    slot.get()
                )),
                (_, Err(CommandError::MustBePaused)) => {
                    Ok("Screen 2: stop rewinding first.".to_owned())
                }
                (_, Err(error)) => Err(format!("Screen 2 refused a command: {error:?}")),
                _ => return,
            },
            Event::SaveFailed(error) => Err(format!("Screen 2: {error}")),
            _ => return,
        };
        match message {
            Ok(message) => self.notify(message, 2.),
            Err(message) => self.report(message),
        }
    }

    /// Whether a playback command from the menus, the main toolbar or a
    /// hotkey belongs to screen 2: compare is open and screen 2 is active.
    pub(super) fn routes_to_screen_two(&self, command: ShellCommand) -> bool {
        self.compare_active() == Some(Screen::Two)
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

    /// Run a playback command on screen 2.
    pub(super) fn screen_two_command(&mut self, command: ShellCommand) -> io::Result<()> {
        let selected = self.shell.selected_slot();
        let (screen_two, slot) = match command {
            ShellCommand::TogglePause => (CompareCommand::TogglePause(Screen::Two), selected),
            ShellCommand::Continue => {
                // Continue only resumes; it never pauses a running screen.
                let Some(compare) = &mut self.compare else {
                    return Ok(());
                };
                if compare.running.paused() {
                    compare.running.send_pause(Command::Resume, false)?;
                }
                return Ok(());
            }
            ShellCommand::ToggleFastForward => {
                let Some(compare) = &mut self.compare else {
                    return Ok(());
                };
                let running = &mut compare.running;
                return running.playback.update(
                    |buttons| buttons.fast_forward_latched = !buttons.fast_forward_latched,
                    |command| running.core.send(command),
                );
            }
            ShellCommand::AdvanceFrame => (CompareCommand::StepAhead(Screen::Two), selected),
            ShellCommand::RewindField => (CompareCommand::RewindField(Screen::Two), selected),
            ShellCommand::SaveSlot(slot) => (CompareCommand::SaveState(Screen::Two), slot),
            ShellCommand::LoadSlot(slot) => (CompareCommand::LoadState(Screen::Two), slot),
            _ => return Ok(()),
        };
        self.compare_screen_two(screen_two, slot)
    }

    /// A command of the compare column.
    pub(super) fn compare_command(
        &mut self,
        command: CompareCommand,
        window: &Window,
    ) -> io::Result<()> {
        let slot = self.shell.selected_slot();
        match command {
            CompareCommand::Activate(screen) => {
                if let Some(compare) = &mut self.compare {
                    compare.active = screen;
                }
                self.apply_compare_focus();
            }
            CompareCommand::Controllers(controllers) => {
                let locked = self.bench().is_some();
                if let Some(compare) = &mut self.compare {
                    compare.controllers = controllers;
                }
                self.apply_compare_focus();
                if locked {
                    self.remember_controllers(controllers);
                }
                self.notify(
                    match controllers {
                        Controllers::Active => t!("shell-compare-sync-off"),
                        Controllers::Both => t!("shell-compare-sync-on"),
                        Controllers::Each => t!("shell-compare-each-on"),
                    },
                    2.,
                );
            }
            CompareCommand::ChangeGame => self.choose_compare_game(window)?,
            CompareCommand::Leave => self.close_screen_two()?,
            CompareCommand::StepAhead(Screen::One) => {
                if self.game.as_ref().is_some_and(|game| !game.paused()) {
                    self.game_command(ShellCommand::TogglePause)?;
                }
                self.game_command(ShellCommand::AdvanceFrame)?;
            }
            CompareCommand::TogglePause(Screen::One) => {
                self.game_command(ShellCommand::TogglePause)?;
            }
            CompareCommand::RewindField(Screen::One) => {
                self.game_command(ShellCommand::RewindField)?;
            }
            CompareCommand::SaveState(Screen::One) => {
                self.game_command(ShellCommand::SaveSlot(slot))?;
            }
            CompareCommand::LoadState(Screen::One) => {
                if self
                    .game
                    .as_ref()
                    .is_some_and(|game| !game.slot_path(slot).exists())
                {
                    self.notify(format!("Screen 1: slot {} is empty.", slot.get()), 3.);
                } else {
                    self.game_command(ShellCommand::LoadSlot(slot))?;
                }
            }
            CompareCommand::LockTime(_)
            | CompareCommand::Wait(..)
            | CompareCommand::AdvanceOnly(_)
            | CompareCommand::TogglePauseBoth
            | CompareCommand::RewindBoth
            | CompareCommand::LoadBoth
            | CompareCommand::SaveBoth
            | CompareCommand::Balance(_) => self.bench_command(command, slot)?,
            command => self.compare_screen_two(command, slot)?,
        }
        Ok(())
    }

    fn compare_screen_two(&mut self, command: CompareCommand, slot: SlotNumber) -> io::Result<()> {
        let Some(compare) = &mut self.compare else {
            return Ok(());
        };
        let running = &mut compare.running;
        let status = running.core.runtime.status();
        // Quick presses read the newest in-flight intent, not stale status.
        let paused = running.paused();
        match command {
            CompareCommand::TogglePause(_) => {
                if paused {
                    running.send_pause(Command::Resume, false)?;
                } else {
                    running.send_pause(Command::UserPause, true)?;
                }
            }
            CompareCommand::StepAhead(_) => {
                if !paused {
                    running.send_pause(Command::UserPause, true)?;
                }
                running.core.send(Command::RunField)?;
            }
            CompareCommand::RewindField(_) => {
                running.core.send(Command::Rewind { fields: 1 })?;
            }
            CompareCommand::SaveState(_) => {
                if !status.slot_ready {
                    self.notify(format!("Screen 2: {SAVE_NEEDS_PICTURE}"), 6.);
                    return Ok(());
                }
                let tag = running.core.send(Command::Save {
                    label: format!("Slot {}", slot.get()),
                })?;
                running.pending.insert(tag, Pending::Save(slot));
            }
            CompareCommand::LoadState(_) => {
                let path = running.slot_path(slot);
                let bytes = match fs::read(&path) {
                    Ok(bytes) => bytes,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        self.notify(format!("Screen 2: slot {} is empty.", slot.get()), 3.);
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                };
                let tag = running.core.send(Command::Load(bytes))?;
                running.pending.insert(tag, Pending::Load(slot));
            }
            _ => {}
        }
        Ok(())
    }

    /// Route the held Rewind and Fast-forward to the screens: the shell's
    /// keys and main toolbar to the active screen, each column button to
    /// its own.
    pub(super) fn compare_holds(
        &mut self,
        shell: super::playback::Holds,
        column: Option<Screen>,
    ) -> io::Result<()> {
        if self.bench().is_some() {
            return self.bench_holds(|buttons| {
                buttons.shell = super::playback::Holds {
                    rewind: shell.rewind || column.is_some(),
                    ..shell
                };
            });
        }
        let Some(compare) = &mut self.compare else {
            return Ok(());
        };
        let holds = |screen: Screen| super::playback::Holds {
            rewind: (shell.rewind && compare.active == screen) || column == Some(screen),
            fast_forward: shell.fast_forward && compare.active == screen,
        };
        let (one, two) = (holds(Screen::One), holds(Screen::Two));
        let running = &mut compare.running;
        running.playback.update(
            |buttons| buttons.shell = two,
            |command| running.core.send(command),
        )?;
        if let Some(game) = &mut self.game {
            game.playback.update(
                |buttons| buttons.shell = one,
                |command| game.core.send(command),
            )?;
        }
        Ok(())
    }

    /// The compare view's model for the next shell pass.
    pub(super) fn compare_model(&self) -> Option<CompareModel> {
        let compare = self.compare.as_ref()?;
        let game = self.game.as_ref()?;
        let bench = compare.bench.as_ref().map(|bench| {
            let slot = self.shell.selected_slot();
            (bench.state(), bench.slots()[slot.index()].is_some())
        });
        let side = |screen: Screen, running: &Running, video| {
            let status = running.core.runtime.status();
            let seat = bench
                .as_ref()
                .and_then(|(state, _)| state.seats.get(screen.index()));
            CompareSide {
                title: running.title.clone(),
                system: system_name(running).into(),
                paused: status.paused,
                rewinding: status.rewinding,
                can_rewind: status.rewinding || status.rewind_fields > 0,
                slot_ready: status.slot_ready,
                video,
                waiting: seat.is_some_and(|seat| seat.held),
                clock: seat.map(|seat| seat.at),
            }
        };
        Some(CompareModel {
            sides: [
                side(Screen::One, game, self.presenter.game_video()),
                side(
                    Screen::Two,
                    &compare.running,
                    self.presenter.compare_video(),
                ),
            ],
            active: compare.active,
            controllers: compare.controllers,
            locked: bench
                .as_ref()
                .map(|(state, saved)| Bench::model(state, *saved)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_runtime::input::Button;

    #[derive(Clone, Default)]
    struct Pad {
        held: Arc<std::sync::Mutex<BTreeSet<Control>>>,
        previous: BTreeSet<Control>,
    }

    impl InputProvider for Pad {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            let next = self.held.lock().unwrap().clone();
            for &control in self.previous.difference(&next) {
                change(ControlChange {
                    control,
                    pressed: false,
                });
            }
            for &control in next.difference(&self.previous) {
                change(ControlChange {
                    control,
                    pressed: true,
                });
            }
            self.previous = next;
        }
    }

    fn poll(provider: &mut impl InputProvider) -> Vec<(Control, bool)> {
        let mut changes = Vec::new();
        provider.poll(0, &mut |change| {
            changes.push((change.control, change.pressed));
        });
        changes
    }

    const A: Control = Control::Gamepad(0, Button::A);

    #[test]
    fn a_closed_gate_releases_what_it_reported_and_reports_nothing_new() {
        let pad = Pad::default();
        let gate = open_gate();
        let mut gated = Gated::new(pad.clone(), gate.clone(), Gates::default());
        pad.held.lock().unwrap().insert(A);
        assert_eq!(poll(&mut gated), [(A, true)]);
        gate.set_open(false);
        assert_eq!(poll(&mut gated), [(A, false)]);
        assert_eq!(poll(&mut gated), []);
        // Released and pressed again while closed: still nothing.
        pad.held.lock().unwrap().clear();
        assert_eq!(poll(&mut gated), []);
        pad.held.lock().unwrap().insert(A);
        assert_eq!(poll(&mut gated), []);
        // Opening presses what is held now.
        gate.set_open(true);
        assert_eq!(poll(&mut gated), [(A, true)]);
    }

    /// A provider that reports a queued tap: press and release in one poll.
    struct Tap(Vec<ControlChange>);

    impl InputProvider for Tap {
        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            for queued in self.0.drain(..) {
                change(queued);
            }
        }
    }

    #[test]
    fn an_open_gate_keeps_a_tap_within_one_field() {
        let tap = Tap(vec![
            ControlChange {
                control: A,
                pressed: true,
            },
            ControlChange {
                control: A,
                pressed: false,
            },
        ]);
        let mut gated = Gated::new(tap, open_gate(), Gates::default());
        assert_eq!(poll(&mut gated), [(A, true), (A, false)]);
        assert_eq!(poll(&mut gated), []);
    }

    #[test]
    fn two_open_gates_both_see_the_same_pad() {
        let pad = Pad::default();
        let mut one = Gated::new(pad.clone(), open_gate(), Gates::default());
        let mut two = Gated::new(
            Pad {
                held: pad.held.clone(),
                ..Pad::default()
            },
            open_gate(),
            Gates::default(),
        );
        pad.held.lock().unwrap().insert(A);
        assert_eq!(poll(&mut one), [(A, true)]);
        assert_eq!(poll(&mut two), [(A, true)]);
    }
}
