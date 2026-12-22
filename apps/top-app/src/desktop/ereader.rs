// SPDX-License-Identifier: MPL-2.0
//! Scanning a card file into the e-Reader of the running GBA game.

use super::{Desktop, Pending, input};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};
use top_i18n::t;
use top_runtime::Command;
use top_session::gba::cards::{self, CardFormat, Swipe};
use top_ui::game_list::GameId;

pub(super) type Choice = (GameId, io::Result<Option<PathBuf>>);

/// Far above any card: the largest RAW strip is under 3 KiB.
const CARD_FILE_MAX: u64 = 1 << 20;

/// The strips of one card file, in the order the file holds them.
fn read_card(path: &Path) -> io::Result<Vec<Swipe>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, t!("ereader-card-invalid"));
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(CARD_FILE_MAX + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > CARD_FILE_MAX {
        return Err(invalid());
    }
    let strips = cards::import(&bytes, CardFormat::Auto).map_err(|_| invalid())?;
    Ok(strips.iter().map(|strip| strip.swipe().clone()).collect())
}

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
        let strips = read_card(path)?;
        let count = strips.len();
        let tag = game.core.send(Command::SwipeGbaCards(strips))?;
        game.pending.insert(tag, Pending::SwipeCard(count));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_file_yields_its_strips_and_anything_else_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let card = dir.path().join("card.bin");
        let mut legacy = vec![0; 1308];
        legacy[..12].copy_from_slice(&[0, 0, 0, 0, 0x22, 4, 0, 2, 2, 0, 0, 0]);
        fs::write(&card, legacy).unwrap();
        assert_eq!(read_card(&card).unwrap().len(), 1);
        for contents in [
            vec![0; 17],
            vec![0; usize::try_from(CARD_FILE_MAX).unwrap() + 1],
        ] {
            fs::write(&card, contents).unwrap();
            assert_eq!(
                read_card(&card).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }
}
