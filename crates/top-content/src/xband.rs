// SPDX-License-Identifier: MPL-2.0
//! XBAND host pair reading and built-in game-key fingerprint.
//!
//! # Used in
//!
//! Mega Drive / Genesis XBAND launches: the desktop and `top-run` read a
//! modem image plus a game image through [`read_xband_pair`], and
//! [`read_xband_game`] checks a candidate game against the pass-through
//! board requirements in `crates/top-cart/src/xband.rs`. The cartridge
//! maps, Fred/Rockwell registers, trace experiments and service-patch
//! format are documented in `crates/top-cart/src/xband.rs`
//! (behaviour notes 1–19).
//!
//! # Overview
//!
//! [`is_xband`] identifies the complete 524,288-byte USA program by its
//! full SHA-1 `f4d9c4e2b09f1cb9ba9137b5cdc4f5e92d8d8bd6` (via the loader's
//! board evidence in `top-cart`); SHA-256 is
//! `00f45a0ca9b11d1540a3df7ff17ad65b20425667a876cdc7b6e56680e3d4f73f`.
//! [`xband_compatible`] reports whether a normalized Mega Drive header
//! matches the USA XBAND's built-in table, using the same header
//! fingerprint the USA OS computes (`single-source` \[1], behaviour note
//! 13 in `crates/top-cart/src/xband.rs`).
//!
//! # Register / port map
//!
//! ```text
//! Header fingerprint (512-byte header, all ranges inclusive)
//! $FF0F14  5 bytes $180-$184          find hyphen in product field
//! $FF0F2E  2 bytes $185-$186          skip leading zero
//! $FF0F56  5 bytes $186-$18A          pack <=5 decimal digits into
//!                                    nibbles from bit 16 (MK3: $97116)
//! $FF0FA0  8 BE words $180..$18E      add product/version + stored Sega
//!                                    checksum to packed value, <<16
//! $FF0FD0  112 BE words $100..$1DE    add header through $1DF, low 32
//! Result   MK3 example: $1FBEB + $13EB41 -> $6D14EB41
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Header fingerprint.** The OS routine at `$21E7D8` (Work RAM
//!    `$FF0EF8`) writes `$00` to `$3BFE03`, reads the product field
//!    `$180–$184` for its hyphen, skips a leading zero at `$185–$186`,
//!    packs up to five decimal digits from `$186–$18A` into nibbles
//!    starting at bit 16, adds eight big-endian words from `$180` and the
//!    stored Sega checksum, shifts left 16, then adds 112 big-endian words
//!    from `$100` keeping the low 32 bits. It never recomputes the stored
//!    checksum over the game body. `fingerprint` here implements exactly
//!    that arithmetic on a normalized 512-byte header.
//! 2. **Built-in keys.** Resource type `$18` item `$00` holds four 32-bit
//!    keys at `$24DB24/$24DB30/$24DB3C/$24DB48` (payload at `$24DB20` in
//!    fresh SRAM; table word = last index 3): `$AB6348E9` Mortal Kombat,
//!    `$E30C296E` NBA Jam, `$39677BDB` NBA Jam Rev 1, and `$0000029A`
//!    Stimulator Game (the archived development-simulator key, decimal
//!    666; no retail match in the 53-image scan). A match returns the value
//!    at key address +8; only no-match (−1) selects warning dialog 9. See
//!    `crates/top-cart/src/xband.rs` behaviour note 14 for the header
//!    SHA-1s (first 512 bytes) of the matching releases, the resource
//!    storage layout, and the SRAM-control observations.
//! 3. **Pair reading.** [`read_xband_game`] keeps the original payload for
//!    standalone saves and checks the same board requirements as the
//!    emulated pass-through (`Board::supports_xband_game` in
//!    `top-cart`, behaviour note 10 there). Neither slot's bytes are
//!    treated as the other image; both are normalized independently and
//!    the core resolves each board.
//!
//! # Known unknowns
//!
//! - [U-0600] — Retail TMSS header source and `$200100` entry: see
//!   `crates/top-cart/src/xband.rs`.
//! - [U-0603] — Service-patch import accepted by the USA image; no loader
//!   exists here. See behaviour notes 16–18 in
//!   `crates/top-cart/src/xband.rs`.
//!
//! # References
//!
//! 1. USA XBAND image and headless traces, `single-source`: see references
//!    1–14 in `crates/top-cart/src/xband.rs`, in particular the patent
//!    \[1], bulletin 32 \[2] and Catapult vendor source \[6] there.
//!
//! [U-0600]: archived source
//! [U-0603]: archived source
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

/// Whether a normalized Mega Drive header matches the USA XBAND's
/// built-in table (module header, behaviour note 2): Mortal Kombat
/// `$AB6348E9`, NBA Jam `$E30C296E`, NBA Jam Rev 1 `$39677BDB`, or the
/// `$0000029A` development-simulator key.
#[must_use]
pub fn xband_compatible(header: &[u8; 0x200]) -> bool {
    matches!(
        fingerprint(header),
        0xab63_48e9 | 0xe30c_296e | 0x3967_7bdb | 0x0000_029a
    )
}

/// The USA OS header fingerprint (module header, behaviour note 1):
/// `(packed product + word sum of $180..$190) << 16`, plus the word sum of
/// the header `$100..$1E0`, low 32 bits. The stored Sega checksum word is
/// part of the first sum; it is never recomputed over the game body.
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
