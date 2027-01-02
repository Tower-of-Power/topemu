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
//! * `durable` has the images that the start took from its files, as the
//!   table below says. An image that the board makes itself is left out.
//! * The law is always `exact`. Balanced has Proved paths alone, so the
//!   recorded profile is a note of the manifest and does not bind.
//!
//! # Data of the game
//!
//! A saved image can hold bytes of a chip dump: a memory can start with the
//! contents of a chip of the set, and the firmware of the Atomiswave copies a
//! part of the game into its own flash. `durable` has none of them (ADR-0042
//! §2.4). Where the first content comes from a chip, it has the changed bytes
//! alone ([`changes`]), and no row without a change. The replay puts them on
//! the chips of the player.
//!
//! | Board | Image | First content | In the movie |
//! |---|---|---|---|
//! | NAOMI | `cart-serial` | the serial memory of the set, retry counter 0 | changes |
//! | NAOMI | `eeprom`, main board | the image of the set, or `FF` | changes, or all without an image |
//! | NAOMI | `mie-eeprom` | `FF` | all |
//! | NAOMI, Atomiswave | `battery`, the SRAM | `00` | all |
//! | Atomiswave | `aw-boot-flash` | the firmware | changes, and a mark for each byte of the game's header that the firmware copied |
//! | CPS-3 with a disc | `cps3-simms` | erased | the digest, as a medium |
//! | CPS-3 without a disc | `cps3-simms` | the chips of the set | changes, up to [`FLASH_LIMIT`] |
//! | CPS-3 | `cps3-eeprom`, `cps3-fram` | `00` | all |
//! | System 32, Psikyo SH-2, Atari System 2 | `eeprom` | the image of the set, or `FF` | changes, or all without an image |
//! | Model 1 | `battery` | `00` | all |
//! | CPS-2 | `eeprom` | `FF` | all |
//! | ZN-1 | `eeprom`, the 28C16 | `FF` | all |
//! | Midway Y, T and Wolf Unit | `battery`, the CMOS | `00` | all |
//! | Test board | `battery` | `00` | all |
//!
//! The CPS-1, Irem M52 and Frogger boards keep nothing. Where the movie has
//! all of an image, the game wrote every byte that is not the constant.
//!
//! 1. A CPS-3 game installs itself from its disc into flash memory. The
//!    changes of that memory are then the game. They are a medium,
//!    `cps3-simms`, by digest: a replay takes them from the player's folder.
//! 2. A CPS-3 set without a disc has the program in its chips, and its
//!    changes are data of the cabinet. Above [`FLASH_LIMIT`] nothing tells
//!    them from a game. A state holds each changed cell of 64 bytes as its XOR
//!    with the chip, which can give back bytes of the chip. So a movie starts
//!    from a state only while no cell has changed.
//! 3. The states of a CPS-3 with a disc, of every NAOMI and Atomiswave, and
//!    of a ZN-1 hold memory into which the board copied the program. Such a
//!    movie starts at power-on alone ([`game_data`]). On the other boards the
//!    program stays in chips that no state includes.
//! 4. A movie that starts from a state of another board has the memories of
//!    that board as the state codec writes them. This includes the whole
//!    EEPROM of a cabinet with a factory image (System 32, Psikyo SH-2 and
//!    Atari System 2): a small memory of settings that the game rewrites. A
//!    movie from power-on holds no state.
//!
//! # Replay
//!
//! The boards have no clock of the host. [`rebuild`] opens no file for
//! writing, and its session has no store: what the game saves stays in it.

use std::{io, path::Path};

use sha2::{Digest as _, Sha256};
use top_content::{Family, MediumScheme};
use top_core::arcade::{
    ArcadeMachine, BoardId, GameDef, REGISTRY, RegionId,
    drivers::{atomiswave::boot_flash_image, cps3::needs_disc},
};
use top_host_api::SaveId;
use top_session::{
    ArcadeSession,
    arcade::{BOOT_FLASH, CART_SERIAL, CPS3_SIMMS, EEPROM, NVRAM},
};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, SeatManifest,
};

use super::{CART_SERIAL_REGION, Console, Kept, SAVES, Start, atomiswave, cps3, disc_medium};
use crate::movie::{self, Mismatch, MovieRefusal};

pub(crate) const SET: &str = "set";
const BOARD: &str = "board";
const DIPS: &str = "dips";

/// The most changed flash memory that a movie carries. The changes of a
/// cabinet are some settings and scores, far below it.
const FLASH_LIMIT: usize = 1 << 20;
/// A flash image without a change is the identity of its base alone.
const FLASH_HEADER: usize = 8;

/// [`changes`] compares this much at once, and no run goes beyond it.
const BLOCK: usize = 4096;

/// The bytes of `present` that are not those of `base`. Each run of them has
/// its offset and its length as big-endian 32-bit numbers, and its bytes.
pub(super) fn changes(base: &[u8], present: &[u8]) -> Vec<u8> {
    debug_assert_eq!(base.len(), present.len());
    let mut body = Vec::new();
    let blocks = base.chunks(BLOCK).zip(present.chunks(BLOCK));
    for (block, (base, present)) in blocks.enumerate() {
        if base == present {
            continue;
        }
        let differs = |&at: &usize| base[at] != present[at];
        let mut at = 0;
        while let Some(first) = (at..present.len()).find(differs) {
            let end = (first..present.len())
                .find(|at| !differs(at))
                .unwrap_or(present.len());
            for number in [block * BLOCK + first, end - first] {
                // The largest memory has 80 MiB.
                let number = u32::try_from(number).unwrap_or(u32::MAX);
                body.extend(number.to_be_bytes());
            }
            body.extend(&present[first..end]);
            at = end;
        }
    }
    body
}

/// The memory that `body` of [`changes`] describes, or `None` if it is no
/// such list for this base.
pub(super) fn apply(base: &[u8], mut body: &[u8]) -> Option<Vec<u8>> {
    let mut image = base.to_vec();
    while !body.is_empty() {
        let (at, rest) = body.split_first_chunk()?;
        let (len, rest) = rest.split_first_chunk()?;
        let at = usize::try_from(u32::from_be_bytes(*at)).ok()?;
        let len = usize::try_from(u32::from_be_bytes(*len)).ok()?;
        let (bytes, rest) = rest.split_at_checked(len)?;
        image.get_mut(at..)?.get_mut(..len)?.copy_from_slice(bytes);
        body = rest;
    }
    Some(image)
}

/// The first content of a memory that starts as a chip of the set.
fn factory(start: &Start, id: SaveId) -> Option<Vec<u8>> {
    if id == CART_SERIAL {
        let image = start.regions.get(CART_SERIAL_REGION)?;
        // The retry counter follows the image.
        return Some([image, &[0]].concat());
    }
    let image = start.regions.get(RegionId::NvramDefault)?;
    (id == EEPROM).then(|| image.to_vec())
}

/// What `durable` holds of the image that `session` started with. It is empty
/// if the image only has what the chips of the set give.
fn stored(
    start: &Start,
    id: SaveId,
    image: &[u8],
    session: &ArcadeSession,
) -> Result<Vec<u8>, &'static str> {
    if let Some(base) = factory(start, id) {
        return Ok(changes(&base, image));
    }
    match session.system().machine() {
        ArcadeMachine::Cps3(cabinet) if id == CPS3_SIMMS => {
            let (base, present) = cabinet.simm_cells();
            let body = changes(base, present);
            if body.len() > FLASH_LIMIT {
                return Err("more than 1 MiB of changed flash memory");
            }
            Ok(body)
        }
        ArcadeMachine::Atomiswave(cabinet) if id == BOOT_FLASH => {
            let (_, firmware) = boot_flash_image(&start.regions).ok_or("the boot flash")?;
            let header = cabinet.copied_header();
            Ok(atomiswave::record(firmware, &header, cabinet.boot_flash()))
        }
        _ => Ok(image.to_vec()),
    }
}

/// The image that [`stored`] gave `body` for, or `None` for another board.
fn restored(start: &Start, id: SaveId, body: &[u8]) -> io::Result<Option<Vec<u8>>> {
    if let Some(base) = factory(start, id) {
        return Ok(apply(&base, body));
    }
    if id != CPS3_SIMMS && id != BOOT_FLASH {
        return Ok(Some(body.to_vec()));
    }
    // Only the board knows what its chips put there.
    let bare = start.mount(&Kept::default())?;
    Ok(match bare.system().machine() {
        ArcadeMachine::Cps3(cabinet) if id == CPS3_SIMMS => cps3::restore(cabinet, body),
        ArcadeMachine::Atomiswave(cabinet) if id == BOOT_FLASH => boot_flash_image(&start.regions)
            .and_then(|(_, firmware)| {
                atomiswave::restore(firmware, &cabinet.copied_header(), body)
            }),
        _ => None,
    })
}

/// What a movie says about a start with the images in `kept`, or the part
/// that no movie holds. `session` has them and has not run.
pub(super) fn row(
    start: &Start,
    kept: &Kept,
    session: &ArcadeSession,
) -> Result<Row, &'static str> {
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
        if *id == CPS3_SIMMS && needs_disc(start.game) {
            if image.len() > FLASH_HEADER {
                media.push(flash_medium(image));
            }
            continue;
        }
        let bytes = stored(start, *id, image, session)?;
        if !bytes.is_empty() {
            durable.push(DurableImage {
                role: id.role(SAVES),
                sha256: Sha256::digest(&bytes).into(),
                bytes,
            });
        }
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
        let flash = session.saves().image(CPS3_SIMMS).map_or(0, <[u8]>::len);
        return (flash > FLASH_HEADER).then_some(
            "the flash memory of this board has changed, and its changes can show the chips \
             of the game",
        );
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
    let own = start.game.set.set_name;
    if row.name != own {
        // Quote a name only when it is one of ours.
        return Err(match REGISTRY.game(&row.name) {
            Some(other) => unfit(format!(
                "the movie is of the set {}, and this one is {own}",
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
        let foreign = || invalid(Mismatch::Durable(image.role.clone()));
        let id = save_id(&image.role)
            .filter(|&id| kept.get(id).is_none())
            .filter(|&id| id != CPS3_SIMMS || !needs_disc(start.game))
            .ok_or_else(foreign)?;
        let bytes = restored(&start, id, &image.bytes)?.ok_or_else(foreign)?;
        kept.images.push((id, bytes));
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
        let bare = start.mount(&Kept::default()).unwrap();
        let ArcadeMachine::Cps3(cabinet) = bare.system().machine() else {
            panic!("expected a CPS-3");
        };
        let row = |len| {
            let mut flash = cabinet.simm_cells().0.to_vec();
            flash[..len].iter_mut().for_each(|byte| *byte ^= 0x5a);
            let body = changes(cabinet.simm_cells().0, &flash);
            let images = vec![(CPS3_SIMMS, cps3::restore(cabinet, &body).unwrap())];
            let detached = Vec::new();
            let kept = Kept { images, detached };
            let session = start.mount(&kept).unwrap();
            (row(&start, &kept, &session), body)
        };
        assert!(row(0).0.unwrap().durable.is_empty());
        // 255 whole blocks with their offset and length, and a part of one.
        let most = 255 * BLOCK + 2048;
        let (movie, body) = row(most);
        let movie = movie.unwrap();
        assert_eq!(body.len(), FLASH_LIMIT);
        assert_eq!((movie.media.len(), movie.durable.len()), (1, 1));
        assert_eq!(movie.durable[0].role, cps3::ROLE);
        assert_eq!(movie.durable[0].bytes, body);
        assert_eq!(
            row(most + 1).0,
            Err("more than 1 MiB of changed flash memory")
        );
    }

    #[test]
    fn a_list_of_changes_has_the_changed_bytes_and_no_others() {
        let base: Vec<u8> = (0..=u8::MAX).cycle().take(2 * BLOCK + 10).collect();
        assert!(changes(&base, &base).is_empty());
        let mut present = base.clone();
        for at in [0, 1, BLOCK - 1, BLOCK, 2 * BLOCK + 9] {
            present[at] ^= 0x80;
        }
        let body = changes(&base, &present);
        #[rustfmt::skip]
        let wanted = [
            0_u8, 0, 0x00, 0, 0, 0, 0, 2, 0x80, 0x81,
            0, 0, 0x0f, 0xff, 0, 0, 0, 1, 0x7f,
            0, 0, 0x10, 0, 0, 0, 0, 1, 0x80,
            0, 0, 0x20, 9, 0, 0, 0, 1, 0x89,
        ];
        assert_eq!(body, wanted);
        assert_eq!(apply(&base, &body), Some(present));
        assert_eq!(apply(&base, &[]), Some(base.clone()));
        for bad in [&body[..9], &body[..3], &[0xff; 9][..]] {
            assert_eq!(apply(&base, bad), None);
        }
        // One byte past the end.
        assert_eq!(apply(&base[..base.len() - 1], &body), None);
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
