// SPDX-License-Identifier: MPL-2.0
//! Ordered disc members of a host-side cartridge pairing, prepared disc
//! sets, and the flat M3U playlists that name them.
//!
//! # Used in
//!
//! Mode 1 (MSU-MD) cartridge+disc pairing and Mode 2 multi-disc sets.
//! Machine identity binds the ordered disc set (see
//! `crates/top-core/src/mcd/mod.rs`); this module only prepares and
//! validates the members.
//!
//! # Overview
//!
//! Opening a disc image starts disc boot with that image inserted. An
//! M3U's order is authoritative; a `(Disc N)` family sorts by numeric N,
//! and opening a numbered member selects that member. Raw BIN paths need
//! their same-stem CUE. Every entry uses the common `stream_disc`
//! importer (including CHD). A session's set remains fixed: adding media
//! to a running no-disc session would change identity and is future work;
//! that session still has tray open/close, with its disabled Disc action
//! explaining how to open a disc set. Automatic companion discovery
//! (exact `.cue`/`.CUE` next to the ROM, no directory listing) is the
//! launch-side rule in `crates/top-content/src/firmware.rs`.
//!
//! # Behaviour and quirks
//!
//! Playlist and member validation is documented on the items below; the
//! disc-set identity and tray rules they implement are in
//! `crates/top-core/src/mcd/mod.rs`.
//!
//! # Known unknowns
//!
//!
//! # References
//!
//! 1. Disc-set identity, tray and swap contract: `crates/top-core/src/mcd/mod.rs` and `crates/top-core/src/mcd/cdd.rs`.
//! 2. Host launch/pairing preflight: `crates/top-content/src/firmware.rs`.
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use super::{
    DiscError, DiscFamily, DiscIdentification, ErrorKind, ImportOptions, ResidentDisc,
    StreamOptions, identify_disc, stream_disc,
};

/// A path relative to the cartridge when possible, and its canonical disc identity.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct PairedDisc {
    pub path: PathBuf,
    pub fingerprint: [u8; 32],
}

/// Read a flat, ordered M3U with paths relative to its directory.
///
/// # Errors
/// Refuses unreadable files, playlists larger than 1 MiB, nested playlists
/// and sets outside the supported tray size.
pub fn read_disc_playlist(path: &Path) -> io::Result<Vec<PathBuf>> {
    const LIMIT: u64 = 1024 * 1024;
    let mut text = String::new();
    File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err(io::Error::other("Disc playlist exceeds 1 MiB."));
    }
    let parent = path.parent().unwrap_or(Path::new("."));
    let paths = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
        .map(|s| parent.join(s))
        .collect::<Vec<_>>();
    if !(1..=99).contains(&paths.len()) {
        return Err(io::Error::other("A disc set needs 1–99 members."));
    }
    if paths.iter().any(|path| {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("m3u"))
    }) {
        return Err(io::Error::other("Nested disc playlists are unsupported."));
    }
    Ok(paths)
}

/// Prepare a member of an explicitly paired Mega CD tray.
///
/// # Errors
/// Reports an unavailable member, a changed disc identity, or an import
/// failure. Discs identifying as another console are refused.
pub fn open_paired_disc(
    path: &Path,
    expected: Option<&[u8; 32]>,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<ResidentDisc, DiscError> {
    std::fs::metadata(path).map_err(|error| {
        let kind = if error.kind() == io::ErrorKind::NotFound {
            ErrorKind::MissingMember
        } else {
            ErrorKind::Io
        };
        DiscError::new(kind, format!("{}: {error}", path.display()))
    })?;
    let disc = stream_disc(path, options, streaming)?;
    if expected.is_some_and(|hash| *hash != disc.fingerprint()) {
        return Err(DiscError::new(
            ErrorKind::IdentityMismatch,
            "The disc content has changed.",
        ));
    }
    // A cartridge can use an audio or data disc without a console boot sector.
    let evidence = identify_disc(Some(&disc))?;
    if evidence.identification == DiscIdentification::Identified(DiscFamily::PceCd) {
        return Err(DiscError::new(
            ErrorKind::IdentityMismatch,
            "This disc is a PC Engine CD. Open it separately to play it.",
        ));
    }
    evidence.check_track_one_layout()?;
    if !evidence.allows_sega_tray() {
        return Err(DiscError::new(
            ErrorKind::IdentityMismatch,
            "The disc does not identify exclusively as Sega CD media.",
        ));
    }
    Ok(disc)
}
