// SPDX-License-Identifier: MPL-2.0
//! Arcade start record for the shared TOPM recorder (ADR-0042 §2.4). Neo Geo
//! MVS sets have the record of the Neo Geo.
//!
//! # Manifest row
//!
//! * The name is the set. The first medium, `set`, is the digest of the
//!   assembled chips, which also covers the game of a GD-ROM and the firmware.
//!   A CPS-3 disc follows as `disc`.
//! * `board` has the key of the board and `dips` one byte for each bank.
//! * `durable` has the images that the start took from its files. An image
//!   that the board makes itself is left out.
//! * The law is always `exact`. Balanced has Proved paths alone, so the
//!   recorded profile is a note of the manifest and does not bind.
//!
//! # Data of the game
//!
//! A movie carries none (ADR-0042 §2.4), in no section:
//!
//! 1. A CPS-3 game installs itself from its disc into flash memory. The
//!    changes of that memory are then the game. They are a medium,
//!    `cps3-simms`, by digest: a replay takes them from the player's folder.
//! 2. A CPS-3 set without a disc has the program in its chips, and its
//!    changes are data of the cabinet. They go into `durable` up to
//!    [`FLASH_LIMIT`]. Above it nothing tells them from a game.
//! 3. The states of a CPS-3 with a disc, of every NAOMI and Atomiswave, and
//!    of a ZN-1 hold memory into which the board copied the program. Such a
//!    movie starts at power-on alone ([`game_data`]). On the other boards the
//!    program stays in chips that no state includes.
//!
//! # Replay
//!
//! The boards have no clock of the host. [`rebuild`] opens no file for
//! writing, and its session has no store: what the game saves stays in it.

use std::{io, path::Path};

use sha2::{Digest as _, Sha256};
use top_content::{Family, MediumScheme};
use top_core::arcade::{BoardId, GameDef, REGISTRY, drivers::cps3::needs_disc};
use top_host_api::SaveId;
use top_session::{
    ArcadeSession,
    arcade::{CPS3_SIMMS, NVRAM},
};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, SeatManifest,
};

use super::{Console, Kept, SAVES, Start, cps3, disc_medium};
use crate::movie::{self, Mismatch, MovieRefusal};

const SET: &str = "set";
const BOARD: &str = "board";
const DIPS: &str = "dips";

/// The most changed flash memory that a movie carries. The changes of a
/// cabinet are some settings and scores, far below it.
const FLASH_LIMIT: usize = 1 << 20;
/// A flash image without a change is the identity of its base alone.
const FLASH_HEADER: usize = 8;

/// What a movie says about a start with the images in `kept`, or the part
/// that no movie holds.
pub(super) fn row(start: &Start, kept: &Kept) -> Result<Row, &'static str> {
    let mut media = vec![Medium {
        role: SET.into(),
        scheme: DigestScheme::Fingerprint,
        digest: start.regions.digest,
        size: start.regions.byte_len(),
    }];
    if let Some(disc) = &start.disc {
        let id = disc_medium(disc);
        media.push(Medium {
            role: id.role,
            scheme: match id.scheme {
                MediumScheme::Sha256 => DigestScheme::Sha256,
                MediumScheme::Fingerprint => DigestScheme::Fingerprint,
            },
            digest: id.digest,
            size: id.size,
        });
    }
    let mut durable = Vec::new();
    for (id, image) in &kept.images {
        if *id == CPS3_SIMMS {
            if image.len() <= FLASH_HEADER {
                continue;
            }
            if needs_disc(start.game) {
                media.push(flash_medium(image));
                continue;
            }
            if image.len() > FLASH_LIMIT {
                return Err("more than 1 MiB of changed flash memory");
            }
        }
        durable.push(DurableImage {
            role: id.role(SAVES),
            sha256: Sha256::digest(image).into(),
            bytes: image.clone(),
        });
    }
    Ok(Row {
        name: start.game.set.set_name.into(),
        media,
        durable,
        boot: vec![
            (
                BOARD.into(),
                start.game.driver.board_id.key().as_bytes().to_vec(),
            ),
            (DIPS.into(), start.dips.clone()),
        ],
        ..Row::default()
    })
}

fn flash_medium(image: &[u8]) -> Medium {
    Medium {
        role: cps3::ROLE.into(),
        scheme: DigestScheme::Sha256,
        digest: Sha256::digest(image).into(),
        size: image.len() as u64,
    }
}

/// Why a state of this board holds data of the game. See the header.
pub(super) fn game_data(session: &mut ArcadeSession) -> Option<&'static str> {
    let game = session.system().machine().game();
    if game.driver.board_id == BoardId::Cps3 && !needs_disc(game) {
        session.settle_saves();
        let changes = session.saves().image(CPS3_SIMMS).map_or(0, <[u8]>::len);
        return (changes > FLASH_LIMIT)
            .then_some("more than 1 MiB of the flash memory of this board has changed");
    }
    copied_program(game)
}

fn copied_program(game: &GameDef) -> Option<&'static str> {
    match game.driver.board_id {
        BoardId::Naomi | BoardId::Atomiswave | BoardId::Zn1Capcom => {
            Some("the memory of this board holds the program copied from the game board")
        }
        BoardId::Cps3 => needs_disc(game)
            .then_some("the flash memory of this board holds the game installed from the disc"),
        BoardId::TestBoard
        | BoardId::Cps1
        | BoardId::Frogger
        | BoardId::Cps2
        | BoardId::System32
        | BoardId::Model1
        | BoardId::MidwayYUnit
        | BoardId::MidwayTUnit
        | BoardId::MidwayWolfUnit
        | BoardId::IremM52
        | BoardId::AtariSystem2
        | BoardId::PsikyoSh2 => None,
    }
}

/// Power on the board that `movie` was made on, with the chips, the disc and
/// the profile of `start`. Everything else that binds comes from the movie.
///
/// # Errors
/// Refuses a damaged movie, and names the first part that is not the movie's.
pub(super) fn rebuild(
    start: &Start,
    movie: &BenchMovie,
    saves: Option<&Path>,
) -> io::Result<Console> {
    let (seat, row) = manifest(movie)?;
    let set = start.game.set.set_name;
    if row.name != set {
        // Quote a name only when it is one of ours.
        return Err(match REGISTRY.game(&row.name) {
            Some(other) => unfit(format!(
                "the movie is of the set {}, and this one is {set}",
                other.set.set_name
            )),
            None => invalid(Mismatch::Consoles),
        });
    }
    if boot_value(row, BOARD)? != start.game.driver.board_id.key().as_bytes() {
        return Err(bad_boot(BOARD));
    }
    let dips = boot_value(row, DIPS)?;
    if dips.len() != start.dips.len() {
        return Err(bad_boot(DIPS));
    }
    let start = Start {
        dips: dips.to_vec(),
        ..start.clone()
    };
    let mut kept = Kept::default();
    for image in &row.durable {
        let id = save_id(&image.role)
            .filter(|&id| kept.get(id).is_none())
            .filter(|&id| id != CPS3_SIMMS || !needs_disc(start.game))
            .ok_or_else(|| invalid(Mismatch::Durable(image.role.clone())))?;
        kept.images.push((id, image.bytes.clone()));
    }
    if let Some(wanted) = row.media.iter().find(|medium| medium.role == cps3::ROLE) {
        let flash = installed(&start, wanted, saves)?;
        kept.images.push((CPS3_SIMMS, flash));
    }
    let mut session = start.mount(&kept)?;
    for (id, _) in &kept.images {
        // The board took every image, or it would start as another machine.
        if session.saves().image(*id).is_none() {
            return Err(invalid(Mismatch::Durable(id.role(SAVES))));
        }
    }
    let mut console = start.console(session, None, &kept)?;
    let live = movie::seat_manifest(&mut console, &seat.system, &[])
        .ok_or_else(|| invalid(MovieRefusal::CannotRecord))?;
    movie::compare(seat, &live).map_err(invalid)?;
    Ok(console)
}

/// The one machine of a movie, once the file agrees with itself.
fn manifest(movie: &BenchMovie) -> io::Result<(&SeatManifest, &Row)> {
    movie
        .check()
        .map_err(|e| invalid(MovieRefusal::Defect(e)))?;
    let Manifest::Bound { identity, seats } = &movie.manifest else {
        return Err(invalid(MovieRefusal::Binding));
    };
    let [seat] = &seats[..] else {
        return Err(invalid(MovieRefusal::Bench));
    };
    if !identity.cables.is_empty() {
        return Err(invalid(MovieRefusal::Bench));
    }
    movie::check_digests(&movie.manifest).map_err(invalid)?;
    if seat.law.core != Family::Arcade.key() {
        return Err(invalid(Mismatch::Core));
    }
    let [row] = &seat.consoles[..] else {
        return Err(invalid(Mismatch::Consoles));
    };
    Ok((seat, row))
}

/// The installed game of a disc set, from the player's own folder.
fn installed(start: &Start, wanted: &Medium, saves: Option<&Path>) -> io::Result<Vec<u8>> {
    if !needs_disc(start.game) {
        return Err(invalid(Mismatch::Medium(wanted.role.clone())));
    }
    let found = saves.map(|folder| cps3::read_flash(start, folder));
    let Some(flash) = found.transpose()?.flatten() else {
        return Err(unfit(
            "the movie starts with the game installed from its disc, and this set is not \
             installed in the folder of saves: start the game once and let it install"
                .into(),
        ));
    };
    if flash_medium(&flash) != *wanted {
        return Err(unfit(
            "the movie was recorded with another installation of this set from its disc".into(),
        ));
    }
    Ok(flash)
}

fn save_id(role: &str) -> Option<SaveId> {
    (0..SAVES.len())
        .filter_map(|decl| {
            Some(SaveId {
                decl: u8::try_from(decl).ok()?,
                ..NVRAM
            })
        })
        .find(|id| id.role(SAVES) == role)
}

fn unfit(why: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn invalid(error: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn bad_boot(key: &str) -> io::Error {
    invalid(Mismatch::Boot(key.into()))
}

fn boot_value<'a>(row: &'a Row, key: &str) -> io::Result<&'a [u8]> {
    row.boot
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_slice())
        .ok_or_else(|| bad_boot(key))
}

#[cfg(test)]
mod tests {
    use super::{super::fixtures, *};

    #[test]
    fn the_flash_of_a_board_without_a_disc_goes_into_the_movie_up_to_a_limit() {
        let start = fixtures::cps3_diagnostic();
        let row = |len| {
            let images = vec![(CPS3_SIMMS, vec![0; len])];
            let detached = Vec::new();
            row(&start, &Kept { images, detached })
        };
        assert!(row(FLASH_HEADER).unwrap().durable.is_empty());
        let most = row(FLASH_LIMIT).unwrap();
        assert_eq!((most.media.len(), most.durable.len()), (1, 1));
        assert_eq!(most.durable[0].role, cps3::ROLE);
        assert_eq!(
            row(FLASH_LIMIT + 1),
            Err("more than 1 MiB of changed flash memory")
        );
    }

    #[test]
    fn boards_that_copy_their_program_are_known() {
        let mut boards: Vec<_> = REGISTRY
            .games
            .iter()
            .filter(|game| copied_program(game).is_some())
            .map(|game| (game.driver.board_id.key(), needs_disc(game)))
            .collect();
        boards.sort_unstable();
        boards.dedup();
        let mut wanted = [
            (BoardId::Atomiswave.key(), false),
            (BoardId::Cps3.key(), true),
            (BoardId::Naomi.key(), false),
            (BoardId::Zn1Capcom.key(), false),
        ];
        wanted.sort_unstable();
        assert_eq!(boards, wanted);
    }
}
