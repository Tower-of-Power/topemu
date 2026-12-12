// SPDX-License-Identifier: MPL-2.0
use std::io;

use top_cart::{Format, Image};

use crate::{CartridgeKind, Source};

/// Identify the complete USA modem image using the loader's board evidence.
#[must_use]
pub fn is_xband(bytes: &[u8], len: u64) -> bool {
    top_cart::identify::needs_board_digest(bytes, len)
        && top_cart::identify::identify(top_cart::identify::FileName::default(), bytes, len)
            == Ok(None)
}

/// Whether a normalized Mega Drive header matches the USA XBAND's built-in table.
#[must_use]
pub fn xband_compatible(header: &[u8; 0x200]) -> bool {
    matches!(
        fingerprint(header),
        0xab63_48e9 | 0xe30c_296e | 0x3967_7bdb | 0x0000_029a
    )
}

// The USA OS's product and header sums, documented in specs/md/xband.md.
fn fingerprint(header: &[u8; 0x200]) -> u32 {
    ((packed_product(header) + word_sum(&header[0x180..0x190])) << 16)
        .wrapping_add(word_sum(&header[0x100..0x1e0]))
}

fn packed_product(header: &[u8; 0x200]) -> u32 {
    let digits = header[0x180..0x185]
        .iter()
        .position(|&b| b == b'-')
        .map_or(&[][..], |at| &header[0x181 + at..0x18e]);
    digits
        .strip_prefix(b"0")
        .unwrap_or(digits)
        .iter()
        .copied()
        .take_while(u8::is_ascii_digit)
        .take(5)
        .enumerate()
        .fold(0, |packed, (index, digit)| {
            packed | (u32::from(digit - b'0') << (16 - 4 * index))
        })
}

fn word_sum(bytes: &[u8]) -> u32 {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u32::from(u16::from_be_bytes(pair)))
        .sum()
}

/// Read a game for the XBAND slot and check the same board requirements as
/// the emulated pass-through. Keep the original payload for standalone saves.
///
/// # Errors
/// Returns a user-facing reason if the game is unreadable or cannot be fitted.
pub fn read_xband_game(source: &Source) -> io::Result<(Vec<u8>, Source, Image)> {
    let (bytes, source) = source
        .read_bounded(CartridgeKind::MegaDrive)
        .map_err(|error| io::Error::other(format!("Could not open the selected game. {error}")))?;
    let invalid = || io::Error::other("Choose a Mega Drive cartridge image for XBAND.");
    crate::identify(source.game_path(), &bytes, bytes.len() as u64).map_err(|_| invalid())?;
    let image = Image::load(&bytes, Format::Auto).map_err(|_| invalid())?;
    if is_xband(image.bytes(), image.bytes().len() as u64) {
        return Err(io::Error::other("Choose a game to insert into XBAND."));
    }
    let supported = top_cart::Board::select_explained(
        &image,
        top_core::cartridge_ticks_per_ms(false),
        None,
        None,
    )
    .is_ok_and(|board| board.supports_xband_game(&image));
    if !supported {
        return Err(io::Error::other(
            "This game’s cartridge board cannot be used with XBAND.",
        ));
    }
    Ok((bytes, source, image))
}

/// Read and normalize both cartridge images for an XBAND launch.
/// The core resolves the board of each normalized image.
///
/// # Errors
/// Returns the source or normalization error for either slot.
pub fn read_xband_pair(modem: &Source, game: &Source) -> io::Result<(Image, Image)> {
    fn read(source: &Source) -> io::Result<Image> {
        let (bytes, _) = source.read(CartridgeKind::MegaDrive)?;
        Image::load(&bytes, Format::Auto).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid MD image: {error:?}"),
            )
        })
    }

    Ok((read(modem)?, read(game)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write as _};
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn reads_modem_and_game_from_independent_sources() {
        let dir = tempfile::tempdir().unwrap();
        let modem = dir.path().join("modem.md");
        let archive = dir.path().join("game.zip");

        let modem_bytes = vec![0x42; 0x80000];
        fs::write(&modem, &modem_bytes).unwrap();
        let mut game = vec![0; 0x8000];
        game[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        game[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
        let mut zip = ZipWriter::new(fs::File::create(&archive).unwrap());
        zip.start_file("game.md", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&game).unwrap();
        zip.finish().unwrap();

        let (mounted_modem, mounted_game) =
            read_xband_pair(&Source::file(modem), &Source::file(archive)).unwrap();
        assert_eq!(mounted_modem.bytes(), modem_bytes);
        assert_eq!(mounted_game.bytes(), game);
    }

    #[test]
    fn fingerprint_matches_the_worked_mk3_example() {
        // Synthetic words with the documented sums, independent of a retail ROM.
        let mut header = [0; 0x200];
        header[0x180..0x18e].copy_from_slice(b"GM T-097116-00");
        header[0x18e..0x190].copy_from_slice(&0x9655_u16.to_be_bytes());
        header[0x100..0x122].fill(0xff);
        header[0x122..0x124].copy_from_slice(&0xef67_u16.to_be_bytes());
        assert_eq!(packed_product(&header), 0x97116);
        assert_eq!(word_sum(&header[0x180..0x190]), 0x1fbeb);
        assert_eq!(word_sum(&header[0x100..0x1e0]), 0x0013_eb41);
        assert_eq!(fingerprint(&header), 0x6d14_eb41);
    }

    #[test]
    fn refuses_oversized_loose_file_without_reading_it_into_memory() {
        let dir = tempfile::tempdir().unwrap();
        let huge = dir.path().join("disc.bin");
        let file = fs::File::create(&huge).unwrap();
        file.set_len(33 * 1024 * 1024 + 1).unwrap();
        let error = read_xband_game(&Source::file(huge)).unwrap_err();
        assert!(
            error.to_string().contains("Oversized cartridge"),
            "unexpected error: {error}"
        );
    }
}
