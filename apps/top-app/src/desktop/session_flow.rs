// SPDX-License-Identifier: MPL-2.0
//! The session flow: what is in front of a running game, and who owns its
//! pause (UX-A4, #1035; plan r3 §2.6 K1–K3; ADR-0024 §6).
//!
//! # Overview
//!
//! One host-owned state machine replaces the old visibility-only
//! `background_game` flag, which hid the game from the shell model while it
//! kept running. A running game is in exactly one [`Front`]:
//!
//! * [`Front::Game`]: the picture, played.
//! * [`Front::QuickMenu`]: the quick menu over the paused picture.
//! * [`Front::Library`]: "Back to library". The session stays alive and
//!   paused and stays in the shell model, which draws the library with a
//!   "Now playing" strip instead of the picture.
//!
//! # Pause ownership
//!
//! 1. Leaving [`Front::Game`] takes a hold on the pause and records whether
//!    the player had already paused. A running game is paused through the
//!    same path as the Pause item (`UserPause`, which finishes the native
//!    field), so the published status and the pending intent agree.
//! 2. The menu draws its items only once the session acknowledges the
//!    pause: no Pause or Resume is still on its way to the core and the
//!    published status is paused (ADR-0024 §6.2). The acknowledgement is
//!    the session's state, never a timer.
//! 3. Returning to [`Front::Game`] releases the hold: a game the player had
//!    paused stays paused; any other is resumed, as Resume does. A game the
//!    player resumed or paused again from the library's Game menu is left
//!    as they asked.
//! 4. Going from the quick menu to the library keeps the one hold, so the
//!    pause the player had before the menu is still the one restored.
//! 5. Closing or replacing the game (Stop, opening another game, the
//!    console powering off, a crash) drops the flow with the session
//!    (`Desktop::close`), so no hold outlives its game.
//! 6. A save asked for from the menu without a completed picture is queued
//!    (UX-A3) and written at the first field after the game resumes; the
//!    menu says so while it waits.
//! 7. Library playback (UX-C4) may use the audio only while the game waits
//!    paused in [`Front::Library`]; returning to the game, or resuming it
//!    from the library, pauses the soundtrack (`desktop/soundtrack.rs`).
//!
//! # Known unknowns
//!
//! * The compare view's second screen has no quick menu: the flow acts on
//!   screen 1's session only.
//!
//! # References
//!
//! * `docs/adr/0024-living-room.md` §6.
//! * `apps/top-app/src/desktop/game_runtime.rs` (`game_command`, the
//!   Pause/Resume path and the queued save).
//! * `crates/top-ui/src/shell.rs` (Escape and Guide order, the quick menu
//!   and the "Now playing" strip).
use std::io;

use top_runtime::input;
use top_ui::shell::{QuickMenuModel, ShellCommand};

use super::Desktop;

/// What a running game has in front of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Front {
    #[default]
    Game,
    QuickMenu,
    Library,
}

/// The session flow of screen 1's game.
#[derive(Debug, Default)]
pub(super) struct SessionFlow {
    front: Front,
    /// The pause this flow holds while the game is not in front, with
    /// whether the player had paused it before: what returning restores.
    hold: Option<bool>,
}

impl SessionFlow {
    pub(super) const fn front(&self) -> Front {
        self.front
    }

    pub(super) const fn quick_menu_open(&self) -> bool {
        matches!(self.front, Front::QuickMenu)
    }

    pub(super) const fn in_library(&self) -> bool {
        matches!(self.front, Front::Library)
    }

    /// Whether the flow holds the game's pause, and the pause it restores.
    #[cfg(test)]
    pub(super) const fn hold(&self) -> Option<bool> {
        self.hold
    }

    /// The game ended: nothing is in front of it and nothing is held.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// Run a session flow command. Returns whether `command` was one.
    pub(super) fn session_command(&mut self, command: ShellCommand) -> io::Result<bool> {
        match command {
            ShellCommand::OpenQuickMenu => self.open_quick_menu()?,
            ShellCommand::CloseQuickMenu => {
                if self.session.quick_menu_open() {
                    self.return_to_game()?;
                }
            }
            ShellCommand::BackToLibrary => self.back_to_library()?,
            ShellCommand::ReturnToGame => {
                if self.session.in_library() {
                    self.return_to_game()?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The quick menu's model this pass, while it is open.
    pub(super) fn quick_menu_model(&self) -> Option<QuickMenuModel> {
        let game = self
            .game
            .as_ref()
            .filter(|_| self.session.quick_menu_open())?;
        Some(QuickMenuModel {
            ready: game.pause_intent.is_none() && game.core.runtime.status().paused,
            save_queued: game.queued_save.is_some(),
        })
    }

    fn open_quick_menu(&mut self) -> io::Result<()> {
        if self.game.is_none() || self.session.front != Front::Game {
            return Ok(());
        }
        self.hold_pause()?;
        self.session.front = Front::QuickMenu;
        Ok(())
    }

    fn back_to_library(&mut self) -> io::Result<()> {
        if self.game.is_none() || self.session.in_library() {
            return Ok(());
        }
        self.hold_pause()?;
        self.session.front = Front::Library;
        Ok(())
    }

    fn return_to_game(&mut self) -> io::Result<()> {
        if self.game.is_none() {
            self.session.reset();
            return Ok(());
        }
        self.session.front = Front::Game;
        // The game takes the audio back: library playback pauses (UX-C4).
        self.soundtrack.yield_audio();
        let Some(paused_before) = self.session.hold.take() else {
            return Ok(());
        };
        if !paused_before && self.game.as_ref().is_some_and(super::Running::paused) {
            // Resume, as the Pause/Resume item does.
            self.game_command(ShellCommand::TogglePause)?;
        }
        Ok(())
    }

    /// Take the pause for the flow once, remembering the player's own.
    fn hold_pause(&mut self) -> io::Result<()> {
        if self.session.hold.is_some() {
            return Ok(());
        }
        let Some(paused) = self.game.as_ref().map(super::Running::paused) else {
            return Ok(());
        };
        if !paused {
            // Pause, as the Pause/Resume item does: `UserPause` with its
            // intent, so a second command reads the state it leaves.
            self.game_command(ShellCommand::TogglePause)?;
        }
        self.session.hold = Some(paused);
        Ok(())
    }
}
