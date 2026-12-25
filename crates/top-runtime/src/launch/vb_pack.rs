// SPDX-License-Identifier: MPL-2.0
//! Finds the player's colour pack for a Virtual Boy cartridge (ADR-0043,
//! amendment "Foreign pack formats"). The session reads the format
//! ([`ColourPack`]) and this module knows the files.
//!
//! 1. A file beside the ROM with its name and the extension `vbcp` is the
//!    player's word for this game. One that names another game is refused.
//! 2. After it come the files in the Packs folder that name this game, to a
//!    depth of three folders, in the order of their paths. Names that begin
//!    with `_` or `.` are passed over. A file for another game, or one that
//!    names none, is no mistake there.
//! 3. The first that can be used counts. The first that is refused is
//!    returned too, so that the player can be told.

use std::{
    fs::{self, File},
    io::{self, Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
};

use sha2::{Digest as _, Sha256};
use top_session::vb::{ColourPack, MAX_PACK_BYTES, PackFault, crc32};

const EXTENSION: &str = "vbcp";
/// Folders below the Packs folder that are searched, with itself.
const DEPTH: usize = 3;
/// The path that the digest counts the file by.
const DIGEST_PATH: &str = "pack.vbcp";
/// The end of a file that names its game.
const GAME_BYTES: u64 = 16;

/// A pack that can be used.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FoundPack {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

impl FoundPack {
    /// `pack-digest-v1` of the file.
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        let count = |length: usize| u32::try_from(length).unwrap_or(u32::MAX).to_le_bytes();
        let mut all = Sha256::new();
        all.update(b"TOP-PACK\0");
        all.update(1_u32.to_le_bytes());
        all.update(count(1));
        all.update(count(DIGEST_PATH.len()));
        all.update(DIGEST_PATH);
        all.update((self.bytes.len() as u64).to_le_bytes());
        all.update(Sha256::digest(&self.bytes));
        all.finalize().into()
    }
}

/// Why a file is not used.
#[derive(Debug)]
pub enum Fault {
    Pack(PackFault),
    Unreadable(io::Error),
}

/// What a search came upon.
#[derive(Debug, Default)]
pub struct Search {
    pub pack: Option<FoundPack>,
    /// The first file that was refused.
    pub refused: Option<(PathBuf, Fault)>,
}

/// Find the pack for this ROM. `beside` is the ROM's file.
#[must_use]
pub fn find(rom: &[u8], beside: Option<&Path>, packs: &Path) -> Search {
    let mut search = Search::default();
    if let Some(path) = beside.map(|path| path.with_extension(EXTENSION))
        && path.is_file()
    {
        search.take(path, rom);
    }
    if search.pack.is_none() {
        let mut files = Vec::new();
        list(packs, DEPTH, &mut files);
        files.sort();
        let mut this = None;
        for path in files {
            let game = *this.get_or_insert_with(|| (crc32(rom), rom.len()));
            if names(&path, game) {
                search.take(path, rom);
            }
            if search.pack.is_some() {
                break;
            }
        }
    }
    search
}

impl Search {
    fn take(&mut self, path: PathBuf, rom: &[u8]) {
        match read(&path, rom) {
            Ok(bytes) => self.pack = Some(FoundPack { path, bytes }),
            Err(fault) => {
                self.refused.get_or_insert((path, fault));
            }
        }
    }
}

fn read(path: &Path, rom: &[u8]) -> Result<Vec<u8>, Fault> {
    let mut bytes = Vec::new();
    // One byte more shows that a file is too large.
    File::open(path)
        .and_then(|file| file.take(MAX_PACK_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(Fault::Unreadable)?;
    let pack = ColourPack::read(&bytes).map_err(Fault::Pack)?;
    if pack.is_for(rom) == Some(false) {
        return Err(Fault::Pack(PackFault::OtherGame));
    }
    Ok(bytes)
}

/// Whether a file names this game. What cannot be read does not.
fn names(path: &Path, (crc, size): (u32, usize)) -> bool {
    let end = || -> io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        let start = file.metadata()?.len().saturating_sub(GAME_BYTES);
        file.seek(SeekFrom::Start(start))?;
        let mut end = Vec::new();
        file.take(GAME_BYTES).read_to_end(&mut end)?;
        Ok(end)
    };
    end()
        .ok()
        .and_then(|end| ColourPack::game(&end))
        .is_some_and(|(its_crc, its_size)| its_crc == crc && usize::try_from(its_size) == Ok(size))
}

fn list(folder: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(['_', '.']) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            if depth > 1 {
                list(&path, depth - 1, files);
            }
        } else if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
        {
            files.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROM: &[u8] = b"123456789";
    /// The check value of CRC-32 is that of [`ROM`].
    const GAME: (u32, u32) = (0xcbf4_3926, 9);

    /// A pack of version 1 without characters.
    fn pack(game: Option<(u32, u32)>) -> Vec<u8> {
        let mut bytes = b"VBGOCP01\0\0\0\0".to_vec();
        if let Some((crc, size)) = game {
            bytes.extend(b"VBGOROM1");
            bytes.extend(crc.to_le_bytes());
            bytes.extend(size.to_le_bytes());
        }
        bytes
    }

    fn write(path: PathBuf, bytes: &[u8]) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn beside_the_rom_goes_before_the_packs_folder() {
        let dir = tempfile::tempdir().unwrap();
        let [roms, packs] = ["roms", "packs"].map(|name| dir.path().join(name));
        let rom = roms.join("game.vb");
        let look = || find(ROM, Some(&rom), &packs);
        assert!(look().pack.is_none() && look().refused.is_none());

        // The Packs folder.
        write(packs.join("a.vbcp"), &pack(Some((1, 9))));
        write(packs.join("b.vbcp"), &pack(None));
        write(packs.join("_c.vbcp"), &pack(Some(GAME)));
        write(packs.join("one/two/three/d.vbcp"), &pack(Some(GAME)));
        write(packs.join("e.zip"), &pack(Some(GAME)));
        assert!(look().pack.is_none() && look().refused.is_none());
        write(packs.join("z.vbcp"), &pack(Some(GAME)));
        let deep = write(packs.join("one/two/f.VBCP"), &pack(Some(GAME)));
        assert_eq!(look().pack.unwrap().path, deep);

        // Beside the ROM, where a file without a game's name will do.
        let beside = write(roms.join("game.vbcp"), &pack(None));
        assert_eq!(look().pack.unwrap().path, beside);
        // It is refused for another game, and the search goes on.
        write(beside.clone(), &pack(Some((1, 9))));
        let Search { pack, refused } = look();
        assert_eq!(pack.unwrap().path, deep);
        let (path, fault) = refused.unwrap();
        assert_eq!(path, beside);
        assert!(matches!(fault, Fault::Pack(PackFault::OtherGame)));
    }

    #[test]
    fn a_damaged_pack_of_this_game_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = pack(Some(GAME));
        bytes[8] = 1;
        let broken = write(dir.path().join("a.vbcp"), &bytes);
        let search = find(ROM, None, dir.path());
        assert!(search.pack.is_none());
        let (path, fault) = search.refused.unwrap();
        assert_eq!(path, broken);
        assert!(matches!(fault, Fault::Pack(PackFault::Damaged)));
    }

    #[test]
    fn the_digest_counts_the_contents_and_not_the_name() {
        let digest = |path: &str, bytes: &[u8]| {
            let bytes = bytes.to_vec();
            let digest = FoundPack {
                path: path.into(),
                bytes,
            }
            .digest();
            digest.map(|byte| format!("{byte:02x}")).concat()
        };
        assert_eq!(
            digest("a.vbcp", b"abc"),
            "8c3a52ba97bfc13817d0ae7f9c3bd8e965b9aaa13ca88a31a62425a402541bd1"
        );
        assert_eq!(digest("a.vbcp", b"abc"), digest("b.vbcp", b"abc"));
        assert_ne!(digest("a.vbcp", b"abc"), digest("a.vbcp", b"abd"));
    }
}
