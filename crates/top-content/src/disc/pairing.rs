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
//! 1. Disc-set identity, tray and swap contract: `crates/top-core/src/mcd/mod.rs` and `crates/top-mcd/src/cdd.rs`.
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

/// Prepare a Mode 1 cartridge's Mega CD tray member. The cartridge boots,
/// so a CD with audio tracks needs no Sega boot signature. The fingerprint
/// still binds the entire disc, including any data tracks.
///
/// # Errors
/// Reports an unavailable member, a changed disc identity, or an import
/// failure. Data-only discs still follow the Sega tray rules.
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
    if disc.has_cd_audio() {
        return Ok(disc);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fmt::Write as _, fs};

    fn paired(path: &Path, expected: Option<&[u8; 32]>) -> Result<ResidentDisc, DiscError> {
        open_paired_disc(
            path,
            expected,
            &ImportOptions::new(),
            &StreamOptions::default(),
        )
    }

    #[test]
    fn mode1_keeps_every_track_and_pins_both_data_and_audio() {
        let dir = tempfile::tempdir().unwrap();
        let cue = dir.path().join("mixed.cue");
        let mut sheet = String::from(
            "FILE data.bin BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\nFILE audio.bin BINARY\n",
        );
        for track in 2..=34 {
            writeln!(
                sheet,
                "TRACK {track:02} AUDIO\nINDEX 01 00:00:{:02}",
                track - 2
            )
            .unwrap();
        }
        fs::write(&cue, sheet).unwrap();
        let mut data = [0; 2048];
        data[..16].copy_from_slice(b"SEGA SEGASATURN ");
        fs::write(dir.path().join("data.bin"), data).unwrap();
        let audio = dir.path().join("audio.bin");
        fs::write(&audio, vec![0x42; 33 * 2352]).unwrap();
        let disc = paired(&cue, None).unwrap();
        let evidence = identify_disc(Some(&disc)).unwrap();
        assert_eq!(
            evidence.identification,
            DiscIdentification::Identified(DiscFamily::Saturn)
        );
        assert!(!evidence.allows_sega_tray());
        let tracks = disc.toc().tracks();
        assert_eq!(tracks.len(), 34);
        assert!(tracks[0].data);
        assert!(tracks[1..].iter().all(|track| !track.data));
        let mut frame = top_core::Frame::default();
        disc.toc()
            .read_frame(tracks[33].index_one, &mut frame)
            .unwrap();
        assert_eq!(frame.raw, [0x42; 2352]);
        let saved = disc.fingerprint();
        drop(disc);
        let reopen = || paired(&cue, Some(&saved));
        assert_eq!(reopen().unwrap().fingerprint(), saved);

        data[100] = 1;
        fs::write(dir.path().join("data.bin"), data).unwrap();
        assert_eq!(reopen().err().unwrap().kind(), ErrorKind::IdentityMismatch);
        data[100] = 0;
        fs::write(dir.path().join("data.bin"), data).unwrap();
        fs::write(&audio, vec![0x43; 33 * 2352]).unwrap();
        assert_eq!(reopen().err().unwrap().kind(), ErrorKind::IdentityMismatch);
        fs::remove_file(audio).unwrap();
        assert_eq!(reopen().err().unwrap().kind(), ErrorKind::MissingMember);
    }

    #[test]
    fn mode1_accepts_audio_before_a_pc_engine_program_but_not_the_program_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut data = vec![0; 2 * 2048];
        data[2048 + 32..2048 + 55].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
        let iso = dir.path().join("program.iso");
        fs::write(&iso, data).unwrap();
        assert_eq!(
            paired(&iso, None).err().unwrap().kind(),
            ErrorKind::IdentityMismatch
        );
        let cue = dir.path().join("mixed.cue");
        fs::write(dir.path().join("audio.bin"), [0; 2352]).unwrap();
        fs::write(
            &cue,
            "FILE audio.bin BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n\
             FILE program.iso BINARY\nTRACK 02 MODE1/2048\nINDEX 01 00:00:00\n",
        )
        .unwrap();
        let disc = paired(&cue, None).unwrap();
        let evidence = identify_disc(Some(&disc)).unwrap();
        assert_eq!(
            evidence.identification,
            DiscIdentification::Identified(DiscFamily::PceCd)
        );
        assert!(!evidence.allows_sega_tray());
    }
}
