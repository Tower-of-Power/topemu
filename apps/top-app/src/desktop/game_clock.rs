// SPDX-License-Identifier: MPL-2.0
//! The clocks of the running game (ADR-0069 §8): the window that shows and
//! changes them, and what the player is told after a start.
//!
//! Whether there is a clock, and what it can do, comes from the running machine.
//! Nothing here asks which family it is.

use std::{io, time::Duration};

use top_host_api::{
    HostEvent, HostEventKind,
    clock::{ClockAct, ClockNotice, ClockReading},
};
use top_i18n::t;
use top_runtime::{Clock as _, Command, CommandError, Reply, family};
use top_ui::clock::{Action, ClockWindow};

use super::{Desktop, Pending, input};

/// How often the window asks for the clocks.
const REFRESH: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Clocks {
    pub window: ClockWindow,
    /// `None` until the running game answered.
    pub rows: Option<Vec<ClockReading>>,
    /// When to ask again. `None` asks at once.
    pub(super) due: Option<Duration>,
    /// The rows are other ones since the last poll: the window needs a new frame.
    changed: bool,
    /// What the player was not told yet.
    notice: Option<ClockNotice>,
}

impl Clocks {
    /// Whether the running machine has a clock.
    pub(super) fn any(&self) -> bool {
        self.rows.as_ref().is_some_and(|rows| !rows.is_empty())
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn toggle_clock(&mut self) {
        let open = !self.clocks.window.is_open();
        self.clocks.window.set_open(open);
        self.clocks.due = None;
    }

    /// Asks for the clocks once after a start, and then while the window is
    /// open.
    pub(super) fn poll_clocks(&mut self) -> bool {
        let mut changed = std::mem::take(&mut self.clocks.changed);
        // Another message goes first.
        if self.notice.is_none()
            && let Some(notice) = self.clocks.notice.take()
        {
            let text = match notice {
                ClockNotice::HostWentBack => t!("clock-notice-went-back"),
                ClockNotice::NoStamp => t!("clock-notice-no-stamp"),
            };
            self.notify(text, 6.);
            changed = true;
        }
        let game = self
            .game
            .as_mut()
            .filter(|game| game.hosted.is_none() && !family::clocks(game.family).is_empty());
        let open = self.clocks.window.is_open();
        let Some(game) = game else {
            self.clocks.window.set_open(false);
            return changed || open;
        };
        let now = self.clock.now();
        if (self.clocks.rows.is_some() && !open)
            || self.clocks.due.is_some_and(|due| now < due)
            || game
                .pending
                .values()
                .any(|pending| matches!(pending, Pending::Clocks))
        {
            return changed;
        }
        self.clocks.due = Some(now.saturating_add(REFRESH));
        if let Ok(tag) = game.core.send(Command::ReadClocks) {
            game.pending.insert(tag, Pending::Clocks);
        }
        changed
    }

    /// The answer to [`Command::ReadClocks`].
    pub(super) fn clocks_read(&mut self, answer: Result<Reply, CommandError>) {
        let Ok(Reply::Clocks(rows)) = answer else {
            return;
        };
        let clocks = &mut self.clocks;
        if clocks.rows.is_none() {
            clocks.notice = rows
                .iter()
                .find_map(|clock| clock.origin.and_then(|origin| origin.notice));
        }
        if rows.is_empty() {
            clocks.window.set_open(false);
        }
        clocks.changed |= clocks.rows.as_ref() != Some(&rows);
        clocks.rows = Some(rows);
    }

    /// Sends one change of a clock to the running game.
    pub(super) fn change_clock(&mut self, action: Action) -> io::Result<()> {
        let (path, act) = match action {
            Action::SetToNow(path) => {
                let now = crate::launch::clock::host_now()?;
                (path, ClockAct::Set(now.civil()))
            }
            Action::Change(path, act) => (path, act),
        };
        let Some(game) = &mut self.game else {
            return Ok(());
        };
        let tag = game.core.send(Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::Clock { path, act },
        }))?;
        game.pending.insert(tag, Pending::ClockChange);
        Ok(())
    }

    /// The running game took the change, or did not.
    pub(super) fn clock_changed(&mut self, taken: bool) {
        self.clocks.due = None;
        if !taken && self.clock_waits() {
            self.notify(t!("shell-compare-clock-waits"), 3.);
        } else if !taken {
            self.report(t!("clock-refused"));
        }
    }
}
