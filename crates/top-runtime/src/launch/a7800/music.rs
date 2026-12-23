// SPDX-License-Identifier: MPL-2.0
//! Finding the `BupChip` music data of a Souper cartridge: the block inside
//! the `.a78` file, or a CDF file next to the game and the files it names.

use std::{
    fs, io,
    io::Read as _,
    path::{Path, PathBuf},
};

use top_core::{
    a7800::bupchip::{
        Board, Music,
        media::{Cdf, appended},
    },
    cartridge::a7800::{
        BoardChoice, BoardConfig, Expansion, Mapper, MediaRole, Ram, RamDecode, ResolveError,
        Window, resolve_with_music,
    },
};

/// A CDF is a short list of names.
const MAX_CDF_BYTES: u64 = 64 * 1024;
/// More than any pack the formats can describe.
const MAX_MUSIC_BYTES: u64 = 16 * 1024 * 1024;

/// Read the music of the cartridge in `image`, if it has any. `rom` is the
/// path of a loose image, whose folder may hold a CDF.
///
/// # Errors
/// Describes music data that is there but cannot be used. The game can still
/// start without it, unless the catalogue knows that it needs the device.
pub fn cartridge_music(
    image: &[u8],
    choice: BoardChoice,
    expansion: Option<Expansion>,
    rom: Option<&Path>,
) -> Result<Option<Music>, String> {
    let Ok(resolved) = resolve_with_music(image, choice, expansion, true) else {
        return Ok(None);
    };
    if resolved.board().mapper != Mapper::Souper {
        return Ok(None);
    }
    let trailer = &image[image.len() - resolved.image.trailing_bytes..];
    if let Some(music) = appended(trailer, block_board(resolved.role)) {
        return music.map(Some).map_err(|error| error.to_string());
    }
    rom.map_or(Ok(None), companion)
}

/// The Souper board of a raw image that nothing else identifies, when a CDF
/// next to it names it. The CDF does not give the other facts of a board, so
/// they keep their defaults.
#[must_use]
pub fn cdf_board(image: &[u8], rom: &Path) -> Option<BoardConfig> {
    let unidentified = matches!(
        resolve_with_music(image, BoardChoice::Auto, None, true),
        Err(ResolveError::Ambiguous { .. } | ResolveError::MissingEvidence)
    );
    let board = BoardConfig {
        mapper: Mapper::Souper,
        window: Window::Ram(Ram {
            capacity: 32_768,
            decode: RamDecode::SouperPaged,
            battery: false,
        }),
        ..BoardConfig::default()
    };
    (unidentified && board.validate(image.len()).is_ok() && !lists(rom).is_empty()).then_some(board)
}

/// The appended block does not name its board. The catalogued cartridges use
/// SUBLET. Other software is written for the documented SOUPER registers.
fn block_board(role: MediaRole) -> Board {
    if role == MediaRole::BupChip {
        Board::Sublet
    } else {
        Board::Souper
    }
}

/// Whether the catalogue knows the image as one that needs its music data,
/// and the data is absent.
#[must_use]
pub const fn needs_music(error: ResolveError) -> bool {
    matches!(
        error,
        ResolveError::UnsupportedMedia {
            role: MediaRole::BupChip,
            ..
        }
    )
}

fn folder(rom: &Path) -> &Path {
    match rom.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    }
}

/// The CDF files next to `rom` that describe it, in the order of their names.
fn lists(rom: &Path) -> Vec<(PathBuf, Cdf)> {
    let mut files: Vec<PathBuf> = fs::read_dir(folder(rom))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("cdf"))
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|path| {
            let bytes = read(&path, MAX_CDF_BYTES).ok()?;
            let cdf = Cdf::parse(&String::from_utf8_lossy(&bytes))?;
            describes(&path, &cdf, rom).then_some((path, cdf))
        })
        .collect()
}

fn companion(rom: &Path) -> Result<Option<Music>, String> {
    let mut unusable = None;
    for (path, cdf) in lists(rom) {
        if cdf.music.is_empty() {
            continue;
        }
        match load(folder(rom), &cdf) {
            Ok(music) => return Ok(Some(music)),
            // A later file may still be good. The first error is reported.
            Err(error) => {
                unusable.get_or_insert_with(|| format!("{}: {error}", name(&path)));
            }
        }
    }
    unusable.map_or(Ok(None), Err)
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// A CDF belongs to the game that it names, or whose name it shares.
fn describes(path: &Path, cdf: &Cdf, rom: &Path) -> bool {
    let image = cdf.image.rsplit(['\\', '/']).next().unwrap_or_default();
    name(rom).eq_ignore_ascii_case(image)
        || path
            .file_stem()
            .zip(rom.file_stem())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn load(folder: &Path, cdf: &Cdf) -> Result<Music, String> {
    let mut chunks = Vec::with_capacity(cdf.music.len());
    for listed in &cdf.music {
        let path = locate(folder, listed)?;
        chunks.push(read(&path, MAX_MUSIC_BYTES).map_err(|error| format!("{listed}: {error}"))?);
    }
    let [samples, instruments, songs @ ..] = chunks.as_slice() else {
        return Err("the sample pack or the instrument pack is not listed".into());
    };
    let songs: Vec<&[u8]> = songs.iter().map(Vec::as_slice).collect();
    Music::new(cdf.board, samples, instruments, &songs).map_err(|error| error.to_string())
}

/// Follow a listed path below `folder`. The names come from a system that
/// ignores case. A path that leaves the folder is refused.
fn locate(folder: &Path, listed: &str) -> Result<PathBuf, String> {
    let mut path = folder.to_owned();
    for part in listed.split(['\\', '/']) {
        if part.is_empty() || part == ".." || part.contains(':') {
            return Err(format!(
                "{listed}: the path leaves the folder of the CDF file"
            ));
        }
        if part == "." {
            continue;
        }
        let exact = path.join(part);
        path = if exact.exists() {
            exact
        } else {
            fs::read_dir(&path)
                .into_iter()
                .flatten()
                .flatten()
                .find(|entry| entry.file_name().eq_ignore_ascii_case(part))
                .map(|entry| entry.path())
                .ok_or_else(|| format!("{listed}: file not found"))?
        };
    }
    Ok(path)
}

fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other("the file is too large"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAYLOAD: usize = 512 * 1024;

    /// A Souper cartridge in a version 4 envelope.
    fn souper() -> Vec<u8> {
        let mut image = vec![0; 128 + PAYLOAD];
        image[0] = 4;
        image[1..10].copy_from_slice(b"ATARI7800");
        image[0x31..0x35].copy_from_slice(&u32::try_from(PAYLOAD).unwrap().to_be_bytes());
        image[0x37] = 1;
        image[0x38] = 1;
        image[0x40] = 4;
        image
    }

    fn pack(letters: [u8; 4]) -> Vec<u8> {
        [letters, [0; 4]].concat()
    }

    fn found(image: &[u8], rom: Option<&Path>) -> Result<Option<Music>, String> {
        cartridge_music(image, BoardChoice::Auto, None, rom)
    }

    #[test]
    fn a_cdf_next_to_the_game_supplies_its_music() {
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("Game.a78");
        let image = souper();
        assert!(found(&image, Some(&rom)).unwrap().is_none());

        let write = |name: &str, bytes: &[u8]| fs::write(dir.path().join(name), bytes).unwrap();
        fs::create_dir(dir.path().join("Music")).unwrap();
        write("Music/samples.smp", &pack(*b"CSMP"));
        write("Music/inst.ins", &pack(*b"CINS"));
        write("Music/one.sng", &pack(*b"CMUS"));
        let list = "CORETONE\nmusic\\SAMPLES.SMP\nmusic\\inst.ins\nmusic\\one.sng";
        // A list for another game is not ours.
        write(
            "a.cdf",
            format!("ProSystem\nSOUPER\nOther\nother.bin\n{list}").as_bytes(),
        );
        assert!(found(&image, Some(&rom)).unwrap().is_none());
        write(
            "b.CDF",
            format!("ProSystem\nSUBLET\nOurs\ngame.A78\n{list}").as_bytes(),
        );
        let music = found(&image, Some(&rom)).unwrap().unwrap();
        let (samples, instruments, song) = (pack(*b"CSMP"), pack(*b"CINS"), pack(*b"CMUS"));
        let expected = Music::new(Board::Sublet, &samples, &instruments, &[&song]).unwrap();
        assert_eq!(music.identity(), expected.identity());
        // An unusable list does not hide a good one behind it.
        write(
            "aa.cdf",
            b"ProSystem\nSUBLET\nOld\ngame.a78\ngone.smp\ngone.ins",
        );
        assert!(found(&image, Some(&rom)).unwrap().is_some());
        fs::remove_file(dir.path().join("aa.cdf")).unwrap();
        // An image inside an archive has no folder.
        assert!(found(&image, None).unwrap().is_none());

        write("Music/inst.ins", b"damaged");
        assert!(
            found(&image, Some(&rom))
                .err()
                .unwrap()
                .starts_with("b.CDF")
        );
        fs::remove_file(dir.path().join("Music/inst.ins")).unwrap();
        assert!(
            found(&image, Some(&rom))
                .err()
                .unwrap()
                .contains("not found")
        );
    }

    #[test]
    fn a_cdf_gives_a_raw_image_its_board() {
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("raw.bin");
        let raw = vec![0; PAYLOAD];
        assert_eq!(cdf_board(&raw, &rom), None);
        fs::write(dir.path().join("x.cdf"), "ProSystem\nSUBLET\nT\nraw.bin").unwrap();
        let board = cdf_board(&raw, &rom).unwrap();
        assert_eq!(board.mapper, Mapper::Souper);
        let choice = BoardChoice::Explicit(board);
        assert!(resolve_with_music(&raw, choice, None, false).is_ok());
        // The header of an image decides, and so does the size of the board.
        assert_eq!(cdf_board(&souper(), &rom), None);
        assert_eq!(cdf_board(&raw[..32 * 1024], &rom), None);
    }

    #[test]
    fn a_block_in_the_image_comes_first() {
        let mut image = souper();
        image.extend(b"ARSC");
        assert!(found(&image, None).is_err());
        image.truncate(128 + PAYLOAD);
        let start = 12 + 4 * 32;
        image.extend(b"ARSC");
        for at in [start, start + 8, start + 16].into_iter().chain([0; 31]) {
            image.extend(u32::to_le_bytes(at));
        }
        for letters in [*b"CSMP", *b"CINS", *b"CMUS"] {
            image.extend(pack(letters));
        }
        let music = found(&image, None).unwrap().unwrap();
        assert_eq!(music.board(), Board::Souper);
        // Another mapper has no such device.
        image[0x40] = 0;
        assert!(matches!(found(&image, None), Ok(None)));
    }

    #[test]
    fn listed_paths_stay_below_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("x"), b"x").unwrap();
        for path in ["..\\x", "\\x", "C:\\x", "a\\..\\x", ""] {
            assert!(locate(dir.path(), path).is_err(), "{path}");
        }
        assert!(locate(dir.path(), ".\\X").is_ok());
    }
}
