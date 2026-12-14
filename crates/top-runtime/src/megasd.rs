// SPDX-License-Identifier: MPL-2.0
//! Host import and explicit `MegaSD` launch. Never used for MSU-MD.
//!
//! Automatic MD+ and Mode 1 discovery checks only
//! `rom.with_extension("cue")`, then `rom.with_extension("CUE")` (see
//! [`companion_cue`]). It never lists the ROM directory, searches
//! subdirectories, or falls back to an unrelated CUE because it is the only
//! one in the folder. The first regular file at those paths wins.
//! Filesystem case rules apply: ordinary macOS/Windows volumes accept case
//! differences; on case-sensitive Linux the stem must have the ROM's exact
//! spelling and the extension must be `.cue` or `.CUE`. Other names use
//! the existing manual **Choose pack…** / disc selection path. Explicitly
//! saved pairings still apply. Discovery does not open ZIP/BIN payloads or
//! import disc tracks. MD+ eligibility reads at most 64 KiB plus one
//! overflow byte from the matching CUE; data tracks are rejected for MD+.
//! Full track validation, hashing and resident import occur only after an
//! actual pack/disc association is selected, never merely because an
//! unrelated CUE/BIN is nearby. This is host selection policy, not hardware
//! behavior; it does not change `MegaSD`'s device-launcher naming convention
//! (`crates/top-content/src/disc/mdplus.rs`, behaviour note 7).
use crate::mdcd::CartridgeLaunch;
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};
use top_session::{MegaSdContent, MegaSdFirmware, NativeSession};

pub const HACK: &str =
    "HACK-0020: provisional MegaSD command timing, reset, volume, fade and mixing";

/// Imported once, then shared by staged launches without copying PCM.
pub struct MegaSdMedia {
    pub pack: top_content::MdPlusPack,
    tracks: Vec<top_core::cartridge::megasd::Track>,
}
impl MegaSdMedia {
    /// # Errors
    /// Returns the importer's plain-language refusal before changing a session.
    pub fn import(
        cue: &Path,
        options: &top_content::ImportOptions<'_>,
    ) -> Result<Self, top_content::DiscError> {
        let pack = top_content::import_mdplus_cue(cue, options)?;
        let mut tracks = vec![
            top_core::cartridge::megasd::Track::default();
            pack.tracks()
                .last()
                .map_or(0, |track| usize::from(track.number))
        ];
        for track in pack.tracks() {
            let (cue_loop, cue_offset_sectors) = match track.loop_mode {
                top_content::MdPlusLoop::Inherit => (0, 0),
                top_content::MdPlusLoop::Loop { offset_sectors } => (1, offset_sectors),
                top_content::MdPlusLoop::NoLoop => (2, 0),
            };
            tracks[usize::from(track.number - 1)] = top_core::cartridge::megasd::Track {
                start_sector: track.start_sector,
                length_sectors: track.length_sectors,
                cue_loop,
                cue_offset_sectors,
            };
        }
        Ok(Self { pack, tracks })
    }
    /// # Errors
    /// Refuses the board, save or immutable pack identity before publishing it.
    pub fn session(
        &self,
        launch: CartridgeLaunch<'_>,
        firmware: MegaSdFirmware,
    ) -> Result<NativeSession<top_core::Md>, top_session::MdLoadError> {
        launch.settings.load_megasd(MegaSdContent {
            bytes: launch.rom,
            format: launch.format,
            tmss: launch.tmss,
            toc: self.pack.toc().clone(),
            tracks: &self.tracks,
            pack_fingerprint: self.pack.fingerprint(),
            firmware,
            instance: launch.instance,
            save: launch.save,
        })
    }
}

/// Host discovery accepts only the ROM's direct `.cue` or `.CUE` path.
/// Arbitrarily named packs remain available through explicit selection.
/// # Errors
/// Reports failure to inspect a direct candidate path.
pub fn companion_cue(rom: &Path) -> io::Result<Option<PathBuf>> {
    crate::companion_cue(rom)
}

/// Cheap bounded CUE classification for offering MD+ without intercepting Mode 1.
/// Reads at most 64 KiB plus one overflow byte; data tracks are rejected
/// for MD+. Import still validates every declaration before constructing a
/// device, and runs only after an actual pack association is selected.
#[must_use]
pub fn audio_only_candidate(cue: &Path) -> bool {
    let Ok(file) = std::fs::File::open(cue) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file.take(65_537).read_to_end(&mut bytes).is_err() || bytes.len() > 65_536 {
        return false;
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return false;
    };
    let mut tracks = false;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let mut words = line.split_whitespace();
        if words
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case("TRACK"))
        {
            tracks = true;
            if words.next().is_none()
                || !words
                    .next()
                    .is_some_and(|word| word.eq_ignore_ascii_case("AUDIO"))
            {
                return false;
            }
        }
    }
    tracks
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
    #[test]
    fn megasd_keeps_import_error_kind_and_member_and_distinguishes_mode1() {
        let root = std::env::temp_dir().join(format!("top-megasd-review-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let _scratch = Scratch(root.clone());
        let cue = root.join("Concert.cue");
        std::fs::write(
            &cue,
            "FILE \"track.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
        )
        .unwrap();
        assert!(audio_only_candidate(&cue));
        let error = MegaSdMedia::import(&cue, &top_content::ImportOptions::new())
            .err()
            .unwrap();
        assert_eq!(error.kind(), top_content::ErrorKind::MissingMember);
        assert_eq!(error.missing_member(), Some("track.bin"));
        std::fs::write(&cue, "FILE \"track.bin\" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n TRACK 02 AUDIO\n INDEX 01 00:01:00\n").unwrap();
        assert!(!audio_only_candidate(&cue));
        std::fs::write(
            &cue,
            "FILE \"song.mp3\" MP3\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
        )
        .unwrap();
        let error = MegaSdMedia::import(&cue, &top_content::ImportOptions::new())
            .err()
            .unwrap();
        assert_eq!(error.kind(), top_content::ErrorKind::UnsupportedFormat);
    }
    #[test]
    fn direct_companions_ignore_unrelated_files_and_do_not_list_the_folder() {
        let root = std::env::temp_dir().join(format!("top-direct-cue-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let _scratch = Scratch(root.clone());
        let rom = root.join("cartridge.md");
        std::fs::write(
            root.join("unrelated.cue"),
            "FILE \"disc.bin\" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n",
        )
        .unwrap();
        std::fs::File::create(root.join("disc.bin"))
            .unwrap()
            .set_len(80 * 1024 * 1024)
            .unwrap();
        assert!(companion_cue(&rom).unwrap().is_none());
        let upper = rom.with_extension("CUE");
        std::fs::write(&upper, "TRACK 01 AUDIO\n").unwrap();
        assert!(companion_cue(&rom).unwrap().is_some());
        let lower = rom.with_extension("cue");
        std::fs::write(&lower, "TRACK 01 AUDIO\n").unwrap();
        assert_eq!(companion_cue(&rom).unwrap(), Some(lower.clone()));
        let mut index = crate::mdcd::Companions::default();
        index.record(&upper);
        index.record(&lower);
        assert_eq!(index.get(&rom).unwrap(), Some(lower.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Execute permits direct-path metadata; for unprivileged users,
            // removing read permission forbids read_dir. Restore permissions
            // before assertions/cleanup.
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o111)).unwrap();
            let result = companion_cue(&rom);
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(result.unwrap(), Some(lower));
        }
    }
}
