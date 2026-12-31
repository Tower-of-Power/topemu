// SPDX-License-Identifier: MPL-2.0
//! Scanning a card file into the e-Reader of the running GBA game.

use super::{Desktop, Pending, input};
use std::{
    io,
    path::{Path, PathBuf},
};
use top_i18n::t;
use top_runtime::{Command, launch::gba::read_card};
use top_ui::game_list::GameId;

pub(super) type Choice = (GameId, io::Result<Option<PathBuf>>);

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn choose_ereader_card(
        &mut self,
        window: &top_platform_sdl::Window,
    ) -> io::Result<()> {
        let Some(id) = self
            .game
            .as_ref()
            .filter(|game| game.ereader)
            .map(|game| game.id)
        else {
            return Ok(());
        };
        let send = self.card_choices.0.clone();
        top_platform_sdl::choose_firmware(window, move |path| {
            let _ = send.send((id, path));
        })
    }

    pub(super) fn ereader_card_choice(&mut self, id: GameId, path: &Path) -> io::Result<()> {
        // The dialog is asynchronous: another game may be running by now.
        let Some(game) = self.game.as_mut().filter(|game| game.id == id) else {
            return Ok(());
        };
        let strips = read_card(path).map_err(|error| match error.kind() {
            io::ErrorKind::InvalidData => io::Error::new(error.kind(), t!("ereader-card-invalid")),
            _ => error,
        })?;
        let count = strips.len();
        let tag = game.core.send(Command::SwipeGbaCards(strips))?;
        game.pending.insert(tag, Pending::SwipeCard(count));
        Ok(())
    }
}
