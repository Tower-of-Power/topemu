// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD roles in the host firmware catalogue (S-NGCD-SYS §8).
use super::{open_image, read_image};
use sha1::{Digest, Sha1};
use std::path::Path;
pub use top_core::ngcd::{Board, Profile, Region};
use top_core::ngcd::{Firmware, SYSTEM_ROM_LEN, ZOOM_ROM_LEN};

pub const CATALOG_REVISION: u16 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    System,
    Zoom,
}

impl Role {
    #[must_use]
    pub const fn size(self) -> usize {
        match self {
            Self::System => SYSTEM_ROM_LEN,
            Self::Zoom => ZOOM_ROM_LEN,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Revision {
    FrontStock,
    EarlyTopStock,
    CdzStock,
    Universe32,
    Universe33,
    FrontDebug007b,
    EarlyTopDebug007b,
    CdzDebug007b,
    EarlyTopPrototype002,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Transform {
    None,
    SwapWordBytes,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub sha1: &'static str,
    pub revision: Option<Revision>,
    pub transform: Transform,
}

impl Entry {
    #[must_use]
    pub const fn role(self) -> Role {
        if self.revision.is_some() {
            Role::System
        } else {
            Role::Zoom
        }
    }
}

const fn image(sha1: &'static str, revision: Revision, transform: Transform) -> Entry {
    Entry {
        sha1,
        revision: Some(revision),
        transform,
    }
}

use Revision::{
    CdzDebug007b, CdzStock, EarlyTopDebug007b, EarlyTopPrototype002, EarlyTopStock, FrontDebug007b,
    FrontStock, Universe32, Universe33,
};
use Transform::{None as Raw, SwapWordBytes};

// S-NGCD-SYS §8 (single-source catalogue identification). A private corpus
// check of the reset vectors found guest 68000 order in neocd_f/t/z.rom.
// The stock .bin files, top prototype, Universe CD 3.2/3.3 and all three
// SMKDan 0.07b variants have swapped 16-bit words. 000-lo.lo stays raw.
pub const CATALOG: &[Entry] = &[
    image(
        "53bc1f283cdf00fa2efbb79f2e36d4c8038d743a",
        FrontStock,
        SwapWordBytes,
    ),
    image("a5f4a7a627b3083c979f6ebe1fabc5d2df6d083b", FrontStock, Raw),
    image(
        "235f4d1d74364415910f73c10ae5482d90b4274f",
        EarlyTopStock,
        SwapWordBytes,
    ),
    image(
        "cc92b54a18a8bff6e595aabe8e5c360ba9e62eb5",
        EarlyTopStock,
        Raw,
    ),
    image(
        "7bb26d1e5d1e930515219cb18bcde5b7b23e2eda",
        CdzStock,
        SwapWordBytes,
    ),
    image("b0f1c4fa8d4492a04431805f6537138b842b549f", CdzStock, Raw),
    image(
        "5158b728e62b391fb69493743dcf7abbc62abc82",
        Universe32,
        SwapWordBytes,
    ),
    image(
        "5142f205912869b673a71480c5828b1eaed782a8",
        Universe33,
        SwapWordBytes,
    ),
    image(
        "4a94719ee5d0e3f2b981498f70efc1b8f1cef325",
        FrontDebug007b,
        SwapWordBytes,
    ),
    image(
        "19729b51bdab60c42aafef6e20ea9234c7eb8410",
        EarlyTopDebug007b,
        SwapWordBytes,
    ),
    image(
        "6a947457031dd3a702a296862446d7485aa89dbb",
        CdzDebug007b,
        SwapWordBytes,
    ),
    image(
        "58f966724778d56c9c099c452e33e2264b5e1c0e",
        EarlyTopPrototype002,
        SwapWordBytes,
    ),
    Entry {
        sha1: "5992277debadeb64d1c1c64b0a92d9293eaf7e4a",
        revision: None,
        transform: Raw,
    },
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Selection {
    #[default]
    Stock,
    /// Explicit non-stock choice or early-top stock on late-top hardware.
    Revision(Revision),
    /// Derive the choice from the hash of a separately selected file.
    Image,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Strap {
    #[default]
    Auto,
    Japan,
    Usa,
    Europe,
    AsiaAlias,
}

impl Strap {
    const fn region(self) -> Region {
        match self {
            Self::Auto | Self::Japan => Region::Japan,
            Self::Usa => Region::Usa,
            Self::Europe | Self::AsiaAlias => Region::Europe,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Request {
    pub board: Option<Board>,
    pub strap: Strap,
    pub selection: Selection,
}

#[derive(Debug)]
pub struct Diagnostic {
    pub profile: Profile,
    pub role: Role,
    pub required_len: usize,
    pub accepted: Vec<Entry>,
    pub cause: Cause,
}

#[derive(Debug)]
pub enum Cause {
    Missing,
    NativeLateStockUnavailable,
    BoardRequired,
    IncompatibleSelection,
    WrongLength {
        observed_len: u64,
    },
    IncompatibleImage {
        observed_sha1: String,
        observed_len: usize,
    },
    Io(std::io::Error),
}

pub struct Resolved {
    pub profile: Profile,
    pub requested_strap: Strap,
    pub strap_override: bool,
    pub requested_selection: Selection,
    pub firmware: Firmware,
    pub system: Entry,
    pub zoom: Entry,
    pub catalogue_revision: u16,
}

impl Resolved {
    #[must_use]
    pub fn diagnostic_only(&self) -> bool {
        matches!(
            self.system.revision,
            Some(FrontDebug007b | EarlyTopDebug007b | CdzDebug007b | EarlyTopPrototype002)
        )
    }
}

const fn native(revision: Revision) -> Option<Board> {
    match revision {
        FrontStock | FrontDebug007b => Some(Board::Front),
        EarlyTopStock | EarlyTopDebug007b | EarlyTopPrototype002 => Some(Board::EarlyTop),
        CdzStock | CdzDebug007b => Some(Board::Cdz),
        Universe32 | Universe33 => None,
    }
}

const fn stock(board: Board) -> Option<Revision> {
    match board {
        Board::Front => Some(FrontStock),
        Board::EarlyTop => Some(EarlyTopStock),
        Board::LateTop => None,
        Board::Cdz => Some(CdzStock),
    }
}

fn compatible(board: Board, revision: Revision, explicit: bool) -> bool {
    match revision {
        Universe32 => board == Board::Cdz,
        Universe33 => true,
        EarlyTopStock if explicit && board == Board::LateTop => true,
        _ => native(revision) == Some(board),
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

fn identify(catalogue: &[Entry], role: Role, len: usize, digest: &str) -> Option<Entry> {
    (len == role.size()).then_some(())?;
    catalogue
        .iter()
        .copied()
        .find(|entry| entry.role() == role && entry.sha1 == digest)
}

fn accepted(catalogue: &[Entry], request: Request, profile: Profile, role: Role) -> Vec<Entry> {
    catalogue
        .iter()
        .copied()
        .filter(|entry| {
            if entry.role() != role {
                return false;
            }
            let Some(revision) = entry.revision else {
                return true;
            };
            match request.selection {
                Selection::Stock => stock(profile.board) == Some(revision),
                Selection::Revision(chosen) => {
                    chosen == revision && compatible(profile.board, revision, true)
                }
                Selection::Image => request
                    .board
                    .is_none_or(|board| compatible(board, revision, true)),
            }
        })
        .collect()
}

fn problem(
    catalogue: &[Entry],
    request: Request,
    profile: Profile,
    role: Role,
    cause: Cause,
) -> Diagnostic {
    Diagnostic {
        profile,
        role,
        required_len: role.size(),
        accepted: accepted(catalogue, request, profile, role),
        cause,
    }
}

fn identify_input(
    catalogue: &[Entry],
    request: Request,
    profile: Profile,
    role: Role,
    bytes: &[u8],
) -> Result<Entry, Diagnostic> {
    let observed_sha1 = digest(bytes);
    identify(catalogue, role, bytes.len(), &observed_sha1).ok_or_else(|| {
        problem(
            catalogue,
            request,
            profile,
            role,
            Cause::IncompatibleImage {
                observed_sha1,
                observed_len: bytes.len(),
            },
        )
    })
}

/// Resolve explicitly supplied firmware by exact length and raw SHA-1.
/// Pass `Selection::Image` to infer the firmware choice from a selected
/// image. An automatic board follows an identified stock image.
///
/// # Errors
/// Returns the missing or incompatible role and the catalogue entries
/// admitted by the selected profile.
pub fn resolve(
    request: Request,
    system: Option<Vec<u8>>,
    zoom: Option<Vec<u8>>,
) -> Result<Resolved, Diagnostic> {
    resolve_with(CATALOG, request, system, zoom)
}

fn resolve_with(
    catalogue: &[Entry],
    request: Request,
    system: Option<Vec<u8>>,
    zoom: Option<Vec<u8>>,
) -> Result<Resolved, Diagnostic> {
    let (profile, system, bytes) = resolve_system(catalogue, request, system)?;
    complete(catalogue, request, profile, system, bytes, zoom)
}

fn initial_profile(request: Request) -> Profile {
    let named_board = match request.selection {
        Selection::Revision(revision) => native(revision),
        Selection::Stock | Selection::Image => None,
    };
    Profile {
        board: request.board.or(named_board).unwrap_or(Board::EarlyTop),
        region: request.strap.region(),
    }
}

fn resolve_system(
    catalogue: &[Entry],
    mut request: Request,
    system: Option<Vec<u8>>,
) -> Result<(Profile, Entry, Vec<u8>), Diagnostic> {
    let mut profile = initial_profile(request);
    let observed = system
        .as_ref()
        .map(|bytes| identify_input(catalogue, request, profile, Role::System, bytes))
        .transpose()?;
    let inferred = match request.selection {
        Selection::Stock => None,
        Selection::Revision(revision) => Some(revision),
        Selection::Image => observed.and_then(|entry| entry.revision),
    };
    if request.board.is_none()
        && let Some(revision) = inferred
    {
        profile.board = native(revision).ok_or_else(|| {
            problem(
                catalogue,
                request,
                profile,
                Role::System,
                Cause::BoardRequired,
            )
        })?;
    }
    request.board = Some(profile.board);
    let chosen = match request.selection {
        Selection::Stock => Some(stock(profile.board).ok_or_else(|| {
            problem(
                catalogue,
                request,
                profile,
                Role::System,
                Cause::NativeLateStockUnavailable,
            )
        })?),
        _ => inferred,
    };
    if chosen.is_some_and(|revision| {
        !compatible(
            profile.board,
            revision,
            request.selection != Selection::Stock,
        )
    }) {
        return Err(problem(
            catalogue,
            request,
            profile,
            Role::System,
            Cause::IncompatibleSelection,
        ));
    }
    let system =
        system.ok_or_else(|| problem(catalogue, request, profile, Role::System, Cause::Missing))?;
    let system_entry = observed.expect("identified supplied system ROM");
    if system_entry.revision != chosen {
        return Err(problem(
            catalogue,
            request,
            profile,
            Role::System,
            Cause::IncompatibleImage {
                observed_sha1: system_entry.sha1.to_owned(),
                observed_len: system.len(),
            },
        ));
    }
    Ok((profile, system_entry, system))
}

fn complete(
    catalogue: &[Entry],
    request: Request,
    profile: Profile,
    system_entry: Entry,
    mut system: Vec<u8>,
    zoom: Option<Vec<u8>>,
) -> Result<Resolved, Diagnostic> {
    let zoom =
        zoom.ok_or_else(|| problem(catalogue, request, profile, Role::Zoom, Cause::Missing))?;
    let zoom_entry = identify_input(catalogue, request, profile, Role::Zoom, &zoom)?;
    if system_entry.transform == SwapWordBytes {
        for word in system.as_chunks_mut::<2>().0 {
            word.swap(0, 1);
        }
    }
    let firmware = Firmware::from_normalized(system.into_boxed_slice(), zoom.into_boxed_slice())
        .expect("catalogue checked both dimensions");
    Ok(Resolved {
        profile,
        requested_strap: request.strap,
        strap_override: request.strap == Strap::AsiaAlias
            || matches!(profile.board, Board::Front | Board::Cdz)
                && profile.region != Region::Japan,
        requested_selection: request.selection,
        firmware,
        system: system_entry,
        zoom: zoom_entry,
        catalogue_revision: CATALOG_REVISION,
    })
}

/// Identify a loose image for the host's firmware inventory. The selected
/// board and region are checked separately by `load` at launch.
///
/// # Errors
/// Reports errors opening or reading the file.
pub fn inspect(path: &Path) -> std::io::Result<Option<Entry>> {
    let file = open_image(path)?;
    let len = file.metadata()?.len();
    let role = [Role::System, Role::Zoom]
        .into_iter()
        .find(|role| len == role.size() as u64);
    let Some(role) = role else { return Ok(None) };
    let bytes = read_image(file, len)?;
    Ok(identify(CATALOG, role, bytes.len(), &digest(&bytes)))
}

/// Read bounded firmware inputs from host paths and resolve them by hash.
///
/// # Errors
/// Returns a typed I/O, missing-role or compatibility diagnostic.
pub fn load(
    request: Request,
    system: Option<&Path>,
    zoom: Option<&Path>,
) -> Result<Resolved, Diagnostic> {
    let read = |profile: Profile, role: Role, path: Option<&Path>| {
        path.map(|path| {
            let file = open_image(path)
                .map_err(|error| problem(CATALOG, request, profile, role, Cause::Io(error)))?;
            let observed_len = file
                .metadata()
                .map_err(|error| problem(CATALOG, request, profile, role, Cause::Io(error)))?
                .len();
            if observed_len != role.size() as u64 {
                return Err(problem(
                    CATALOG,
                    request,
                    profile,
                    role,
                    Cause::WrongLength { observed_len },
                ));
            }
            read_image(file, role.size() as u64)
                .map_err(|error| problem(CATALOG, request, profile, role, Cause::Io(error)))
        })
        .transpose()
    };
    let system = read(initial_profile(request), Role::System, system)?;
    let (profile, entry, system) = resolve_system(CATALOG, request, system)?;
    complete(
        CATALOG,
        request,
        profile,
        entry,
        system,
        read(profile, Role::Zoom, zoom)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_recognized_word_orders_and_requires_both_roles() {
        let mut system = vec![0; SYSTEM_ROM_LEN];
        system[..4].copy_from_slice(&[0x01, 0x02, 0x03, 0x04]);
        let mut swapped = system.clone();
        swapped[..4].copy_from_slice(&[0x02, 0x01, 0x04, 0x03]);
        let zoom = vec![0x67; ZOOM_ROM_LEN];
        let known = [
            image(digest(&system).leak(), EarlyTopStock, Raw),
            image(digest(&swapped).leak(), EarlyTopStock, SwapWordBytes),
            Entry {
                sha1: digest(&zoom).leak(),
                revision: None,
                transform: Raw,
            },
        ];
        let request = Request::default();
        let canonical = resolve_with(&known, request, Some(system.clone()), Some(zoom.clone()))
            .ok()
            .unwrap();
        let alias = resolve_with(&known, request, Some(swapped), Some(zoom.clone()))
            .ok()
            .unwrap();
        assert_eq!(canonical.firmware.identity(), alias.firmware.identity());
        assert_eq!(canonical.system.transform, Raw);
        assert_eq!(alias.system.transform, SwapWordBytes);
        let missing = resolve_with(&known, request, Some(system.clone()), None)
            .err()
            .unwrap();
        assert_eq!(missing.role, Role::Zoom);
        assert_eq!(missing.required_len, ZOOM_ROM_LEN);
        assert!(matches!(missing.cause, Cause::Missing));
        assert_eq!(missing.accepted, [known[2]]);
        assert!(matches!(
            resolve(request, Some(system), Some(zoom))
                .err()
                .unwrap()
                .cause,
            Cause::IncompatibleImage { .. }
        ));
    }

    #[test]
    fn auto_diagnostics_include_all_boards_until_an_image_resolves_one() {
        let wrong = vec![0x21; SYSTEM_ROM_LEN];
        let mut request = Request {
            selection: Selection::Image,
            ..Request::default()
        };
        let unknown = resolve(request, Some(wrong.clone()), None).err().unwrap();
        assert_eq!(unknown.accepted.len(), 12);
        request.board = Some(Board::Front);
        let explicit = resolve(request, Some(wrong.clone()), None).err().unwrap();
        assert!(
            explicit
                .accepted
                .iter()
                .all(|row| matches!(row.revision, Some(FrontStock | FrontDebug007b | Universe33)))
        );

        request.board = None;
        request.selection = Selection::Revision(CdzStock);
        let mismatch = resolve(request, Some(wrong), None).err().unwrap();
        assert_eq!(mismatch.profile.board, Board::Cdz);
        assert_eq!(mismatch.accepted.len(), 2);
        assert!(
            mismatch
                .accepted
                .iter()
                .all(|row| row.revision == Some(CdzStock))
        );

        let system = vec![0xa5; SYSTEM_ROM_LEN];
        let row = image(digest(&system).leak(), FrontStock, Raw);
        request.selection = Selection::Image;
        let missing = resolve_with(&[row], request, Some(system), None)
            .err()
            .unwrap();
        assert_eq!(missing.role, Role::Zoom);
        assert_eq!(missing.profile.board, Board::Front);
    }

    #[test]
    fn profiles_refuse_unsupported_pairs() {
        let system = vec![0; SYSTEM_ROM_LEN];
        let zoom = vec![0; ZOOM_ROM_LEN];
        let known = [
            image(digest(&system).leak(), Universe32, Raw),
            Entry {
                sha1: digest(&zoom).leak(),
                revision: None,
                transform: Raw,
            },
        ];
        let mut request = Request {
            selection: Selection::Image,
            strap: Strap::AsiaAlias,
            ..Request::default()
        };
        let identify =
            |request| resolve_with(&known, request, Some(system.clone()), Some(zoom.clone()));
        assert!(matches!(
            identify(request).err().unwrap().cause,
            Cause::BoardRequired
        ));
        request.board = Some(Board::Front);
        assert!(matches!(
            identify(request).err().unwrap().cause,
            Cause::IncompatibleSelection
        ));
        request.board = Some(Board::Cdz);
        let accepted = identify(request).ok().unwrap();
        assert_eq!(
            accepted.profile,
            Profile {
                board: Board::Cdz,
                region: Region::Europe
            }
        );
        assert_eq!(accepted.requested_strap, Strap::AsiaAlias);
        assert!(accepted.strap_override);
        request.strap = Strap::Auto;
        assert!(!identify(request).ok().unwrap().strap_override);
        request.strap = Strap::Usa;
        assert!(identify(request).ok().unwrap().strap_override);
        request.board = Some(Board::LateTop);
        request.selection = Selection::Stock;
        assert!(matches!(
            resolve(request, None, None).err().unwrap().cause,
            Cause::NativeLateStockUnavailable
        ));
    }
}
