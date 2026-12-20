// SPDX-License-Identifier: MPL-2.0
//! Continue from a save state (UX-D2, ADR-0024 §6.2): start the game, then
//! load the slot once the game runs.
//!
//! The load is validated host-side before it is sent: `install_game` reads
//! every slot of the new game, so a slot that is gone, empty or unreadable
//! shows as absent and the player gets a recovery screen (Play from the
//! start, or Back) instead of a silent fresh start. A load the session
//! refuses is reported by the usual load reply. A launch that fails or is
//! replaced by another one drops the pending Continue; the launch error
//! has its own screen.
use top_ui::{
    game_list::GameId,
    living_room::{Presentation, Recovery},
    shell::{ShellCommand, SlotNumber},
};

use super::Desktop;

/// A Continue waiting for its game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PendingContinue {
    pub(super) game: GameId,
    pub(super) slot: SlotNumber,
}

/// What to do with a pending Continue on this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// The game is still starting.
    Wait,
    /// The game runs and the slot was read: load it.
    Load,
    /// The game runs but the slot could not be read.
    Missing,
    /// The launch failed or another game took its place.
    Drop,
}

/// Decides a pending Continue's next step from what runs (`running`: the
/// running game and whether it read the slot) and what is starting.
pub(super) fn next_step(
    pending: PendingContinue,
    running: Option<(GameId, bool)>,
    launching: Option<GameId>,
) -> Step {
    if launching == Some(pending.game) {
        return Step::Wait;
    }
    match running {
        Some((game, true)) if game == pending.game => Step::Load,
        Some((game, false)) if game == pending.game => Step::Missing,
        _ => Step::Drop,
    }
}

impl<I: top_runtime::input::InputProvider + Clone + 'static> Desktop<I> {
    /// Continue `game` from `slot`, or from its latest save state.
    pub(super) fn resume_from_state(&mut self, game: GameId, slot: Option<SlotNumber>) {
        let slot = slot.or_else(|| self.shell.library.latest_save(game).map(|save| save.slot));
        let Some(slot) = slot else {
            self.continue_failed(game, "This game has no save state yet.".into());
            return;
        };
        self.pending_continue = Some(PendingContinue { game, slot });
        if self.game.as_ref().map(|running| running.id) != Some(game) {
            self.launch(game);
        }
        self.poll_continue();
    }

    /// Moves a pending Continue on. Returns whether anything changed.
    pub(super) fn poll_continue(&mut self) -> bool {
        let Some(pending) = self.pending_continue else {
            return false;
        };
        let running = self
            .game
            .as_ref()
            .map(|running| (running.id, running.slots[pending.slot.index()].is_some()));
        let launching = self.launch_pending().and_then(|launch| launch.game);
        match next_step(pending, running, launching) {
            Step::Wait => return false,
            Step::Load => {
                self.pending_continue = None;
                if let Err(error) = self.session_command(ShellCommand::ReturnToGame) {
                    self.report(error);
                }
                if let Err(error) = self.game_command(ShellCommand::LoadSlot(pending.slot)) {
                    self.continue_failed(
                        pending.game,
                        format!("Slot {} could not be read. {error}", pending.slot.get()),
                    );
                }
            }
            Step::Missing => {
                self.pending_continue = None;
                self.continue_failed(
                    pending.game,
                    format!(
                        "Slot {} is empty or could not be read, so the game started from the beginning.",
                        pending.slot.get()
                    ),
                );
            }
            Step::Drop => self.pending_continue = None,
        }
        true
    }

    /// Says a Continue failed: a recovery screen in the living room, a
    /// notice on the desktop.
    fn continue_failed(&mut self, game: GameId, message: String) {
        if self.presentation == Presentation::LivingRoom {
            if let Err(error) = self.session_command(ShellCommand::BackToLibrary) {
                self.report(error);
            }
            self.shell
                .living_room
                .open_recovery(Recovery::ContinueFailed { game, message });
        } else {
            self.report(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: GameId = GameId(7);
    const OTHER: GameId = GameId(8);

    fn pending() -> PendingContinue {
        PendingContinue {
            game: GAME,
            slot: SlotNumber::new(3).expect("slot 3"),
        }
    }

    #[test]
    fn the_slot_loads_once_the_game_runs_with_it() {
        assert_eq!(next_step(pending(), None, Some(GAME)), Step::Wait);
        assert_eq!(
            next_step(pending(), Some((OTHER, true)), Some(GAME)),
            Step::Wait,
            "the old game still runs while the new one starts"
        );
        assert_eq!(next_step(pending(), Some((GAME, true)), None), Step::Load);
    }

    #[test]
    fn a_stale_slot_or_a_failed_launch_falls_back() {
        assert_eq!(
            next_step(pending(), Some((GAME, false)), None),
            Step::Missing
        );
        assert_eq!(next_step(pending(), None, None), Step::Drop);
        assert_eq!(next_step(pending(), Some((OTHER, true)), None), Step::Drop);
    }
}
