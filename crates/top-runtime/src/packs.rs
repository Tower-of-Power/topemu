// SPDX-License-Identifier: MPL-2.0
//! Finding packs in the Packs folder (ADR-0043 §8.1). It reads manifests and
//! file lists, and decodes no picture.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use top_content::pack::{Body, GameIdentity, Manifest, Overlay, Pack, PackError, Problem};

/// Folders below the Packs folder in which a pack may lie: a pack in the
/// Packs folder itself is at depth 1.
const DEPTH: usize = 3;

/// A pack that can be used.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FoundPack {
    /// The folder or zip file.
    pub path: PathBuf,
    pub manifest: Manifest,
}

impl FoundPack {
    /// Whether this is an overlay of a cartridge.
    #[must_use]
    pub const fn is_rom_overlay(&self) -> bool {
        matches!(
            self.manifest.body,
            Body::Overlay(Overlay::Bytes { .. } | Overlay::Patch { .. })
        )
    }

    /// Whether this is an overlay of a cartridge that lists this image.
    #[must_use]
    pub fn overlays_rom(&self, sha1: &[u8; 20]) -> bool {
        self.is_rom_overlay()
            && self.manifest.games.iter().any(
                |game| matches!(&game.identity, GameIdentity::RomSha1(listed) if listed == sha1),
            )
    }
}

/// Everything a scan found, each in the order of its path.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackScan {
    pub packs: Vec<FoundPack>,
    /// Packs that cannot be used, and why.
    pub refused: Vec<(PathBuf, Vec<PackError>)>,
}

impl PackScan {
    /// Add a pack that lies elsewhere. What holds no pack is refused.
    pub fn include(&mut self, path: PathBuf) {
        let known = self.packs.iter().map(|pack| &pack.path);
        if known
            .chain(self.refused.iter().map(|(path, _)| path))
            .any(|known| *known == path)
        {
            return;
        }
        match open(path) {
            Ok(pack) => self.packs.push(pack),
            Err(refused) => self.refused.push(refused),
        }
    }
}

/// Find every pack in `root`, to a depth of three folders. A name that begins
/// with `_` or `.` is passed over, and so is a zip that holds no pack. A pack
/// is not searched for others.
///
/// # Errors
/// The folder itself cannot be read. One that does not exist holds no pack;
/// a folder below it that cannot be read is passed over.
pub fn scan(root: &Path) -> io::Result<PackScan> {
    let mut found = PackScan::default();
    match visit(root, DEPTH, &mut found) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(found),
    }
}

fn visit(folder: &Path, depth: usize, found: &mut PackScan) -> io::Result<()> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with(['_', '.']) {
            paths.push(entry.path());
        }
    }
    paths.sort();
    for path in paths {
        if path.is_dir() {
            if holds_manifest(&path) {
                add(path, found);
            } else if depth > 1 {
                let _ = visit(&path, depth - 1, found);
            }
        } else if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
        {
            add(path, found);
        }
    }
    Ok(())
}

/// A manifest whose name differs by case still marks a pack, so that its
/// author is told.
fn holds_manifest(folder: &Path) -> bool {
    fs::read_dir(folder).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().eq_ignore_ascii_case("pack.toml"))
    })
}

fn open(path: PathBuf) -> Result<FoundPack, (PathBuf, Vec<PackError>)> {
    match Pack::open(&path) {
        Ok(pack) => Ok(FoundPack {
            manifest: pack.manifest().clone(),
            path,
        }),
        Err(errors) => Err((path, errors)),
    }
}

fn add(path: PathBuf, found: &mut PackScan) {
    match open(path) {
        Ok(pack) => found.packs.push(pack),
        Err((path, errors)) => {
            let no_pack = errors
                .iter()
                .all(|error| matches!(error.problem, Problem::NoManifest { found: None }));
            if !no_pack {
                found.refused.push((path, errors));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROM: [u8; 20] = [0x11; 20];

    fn write(folder: &Path, identity: &str, form: &str) {
        fs::create_dir_all(folder).unwrap();
        fs::write(folder.join("a.bin"), b"a").unwrap();
        fs::write(
            folder.join("pack.toml"),
            format!(
                "format = 1\nkind = \"overlay\"\n[pack]\nid = \"a\"\nname = \"A\"\n\
                 version = \"1\"\n[[game]]\n{identity}\n[overlay]\n{form}\n"
            ),
        )
        .unwrap();
    }

    #[test]
    fn packs_are_found_to_a_depth_of_three_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let rom = format!("rom-sha1 = \"{}\"", "11".repeat(20));
        let bytes = "form = \"bytes\"\n[[bytes]]\nat = 0\nfile = \"a.bin\"";
        write(&root.join("b"), &rom, bytes);
        write(&root.join("a/game/deep"), &rom, bytes);
        for unseen in ["a/game/deeper/still", "_dumps/one", ".hidden", "b/inside"] {
            write(&root.join(unseen), &rom, bytes);
        }
        write(&root.join("broken"), &rom, "form = \"bytes\"");
        fs::write(root.join("notes.zip"), b"no zip").unwrap();
        fs::write(root.join("read me.txt"), b"").unwrap();

        let found = scan(root).unwrap();
        let paths: Vec<_> = found.packs.iter().map(|pack| pack.path.clone()).collect();
        assert_eq!(paths, [root.join("a/game/deep"), root.join("b")]);
        let refused: Vec<_> = found.refused.iter().map(|(path, _)| path.clone()).collect();
        assert_eq!(refused, [root.join("broken"), root.join("notes.zip")]);

        assert!(found.packs[0].overlays_rom(&ROM));
        assert!(!found.packs[0].overlays_rom(&[0; 20]));
        assert_eq!(scan(&root.join("absent")).unwrap(), PackScan::default());
    }

    #[test]
    fn a_pack_from_elsewhere_joins_once_and_no_pack_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let rom = format!("rom-sha1 = \"{}\"", "11".repeat(20));
        let bytes = "form = \"bytes\"\n[[bytes]]\nat = 0\nfile = \"a.bin\"";
        write(&root.join("packs/one"), &rom, bytes);
        write(&root.join("other"), &rom, bytes);
        fs::create_dir(root.join("empty")).unwrap();

        let mut found = scan(&root.join("packs")).unwrap();
        for path in ["packs/one", "other", "other", "empty", "empty", "gone"] {
            found.include(root.join(path));
        }
        let paths: Vec<_> = found.packs.iter().map(|pack| pack.path.clone()).collect();
        assert_eq!(paths, [root.join("packs/one"), root.join("other")]);
        let refused: Vec<_> = found.refused.iter().map(|(path, _)| path.clone()).collect();
        assert_eq!(refused, [root.join("empty"), root.join("gone")]);
    }

    #[test]
    fn a_disc_overlay_is_no_overlay_of_a_rom() {
        let dir = tempfile::tempdir().unwrap();
        write(
            &dir.path().join("disc"),
            &format!("disc = \"{}\"", "11".repeat(32)),
            "form = \"sectors\"\n[[sectors]]\nlba = 0\nmode = \"raw\"\nfile = \"a.bin\"",
        );
        let found = scan(dir.path()).unwrap();
        assert_eq!(found.packs.len(), 1);
        assert!(!found.packs[0].overlays_rom(&ROM));
    }
}
