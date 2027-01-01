// SPDX-License-Identifier: MPL-2.0
//! What a launch tells the console window about the game's own file. A line
//! names the file, never its folder.

use std::{fs, path::Path};

use top_activity::{activity, enabled, small_step};
use top_content::{DiscEvidence, DiscIdentification, Source};

/// The file the player opened: its container and its size.
pub(super) fn file(source: &Source) {
    if !enabled() {
        return;
    }
    let name = file_name(&source.path);
    let found = {
        let _step = small_step!(Game, "Find {name}");
        fs::metadata(&source.path)
    };
    match found {
        Ok(data) if data.is_dir() => activity!(Info, Game, "Game: {name}, a folder"),
        Ok(data) => activity!(
            Info,
            Game,
            "Game: {name}, {}, {}",
            container(&source.path),
            size(data.len())
        ),
        Err(error) => activity!(Error, Game, "Could not find {name}: {error}"),
    }
    if let Some(member) = &source.member {
        activity!(
            Info,
            Game,
            "The game inside {name}: {}",
            member.path().display()
        );
    }
}

/// The system whose signature is on a disc.
pub(super) fn disc(evidence: &DiscEvidence) {
    match evidence.identification {
        DiscIdentification::Identified(family) => {
            activity!(Info, Game, "This is a {} disc", family.label());
        }
        DiscIdentification::Ambiguous { .. } => {
            activity!(Warn, Game, "The disc has the signatures of several systems");
        }
        DiscIdentification::AudioOnly => activity!(Warn, Game, "The disc has only sound"),
        DiscIdentification::Unidentified | DiscIdentification::Empty => {
            activity!(Warn, Game, "The disc has no known signature");
        }
    }
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn container(path: &Path) -> String {
    path.extension().map_or_else(
        || "a file without an extension".into(),
        |extension| format!("{} file", extension.to_string_lossy().to_uppercase()),
    )
}

/// A size in the largest unit that leaves at least one of it.
#[allow(clippy::cast_precision_loss)] // Shown with one decimal.
pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        0..0x400 => format!("{bytes} bytes"),
        0x400..0x10_0000 => format!("{:.1} KiB", bytes as f64 / 1024.),
        0x10_0000..0x4000_0000 => format!("{:.1} MiB", bytes as f64 / (1024. * 1024.)),
        _ => format!("{:.2} GiB", bytes as f64 / (1024. * 1024. * 1024.)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_without_its_folder() {
        let path = Path::new("/home/someone/games/Example (USA).chd");
        assert_eq!(file_name(path), "Example (USA).chd");
        assert_eq!(container(path), "CHD file");
        assert_eq!(
            container(Path::new("/games/example")),
            "a file without an extension"
        );
    }

    #[test]
    fn a_size_has_the_unit_that_fits() {
        assert_eq!(size(512), "512 bytes");
        assert_eq!(size(1536), "1.5 KiB");
        assert_eq!(size(0x10_0000), "1.0 MiB");
        assert_eq!(size(0x6000_0000), "1.50 GiB");
    }
}
