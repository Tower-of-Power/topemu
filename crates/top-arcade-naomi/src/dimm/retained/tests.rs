// SPDX-License-Identifier: MPL-2.0
//! A disc and a PIC that this file builds. No sector comes from a real disc.

use super::*;
use alloc::{collections::BTreeMap, vec};

const TABLE: u32 = 45_020;
const ROOT: u32 = 45_022;
const LINK: u32 = 548_993;
const GAME: u32 = 532_609;

const ZEROS: [u8; 8] = [0xC7, 0x33, 0xCD, 0xE9, 0x41, 0x32, 0x0A, 0x01];
const ONES: [u8; 8] = [0x77, 0x25, 0x19, 0xD9, 0x5A, 0xDE, 0xFF, 0x8E];

type Disc = BTreeMap<u32, [u8; SECTOR]>;

fn pic(file: &[u8]) -> Vec<u8> {
    let mut image = vec![0xFF; PIC_BYTES];
    image[LAYOUT_FLAG] = 0;
    for (index, at) in NAME.into_iter().enumerate() {
        image[at] = file.get(index).copied().unwrap_or(0);
    }
    for (value, at) in (1..).zip(KEY) {
        image[at] = value;
    }
    image
}

fn record(file: &[u8], flags: u8, first: u32, size: u32) -> Vec<u8> {
    let mut out = vec![0; (RECORD + file.len()).next_multiple_of(2)];
    out[0] = u8::try_from(out.len()).unwrap();
    out[2..6].copy_from_slice(&first.to_le_bytes());
    out[10..14].copy_from_slice(&size.to_le_bytes());
    out[25] = flags;
    out[32] = u8::try_from(file.len()).unwrap();
    out[RECORD..][..file.len()].copy_from_slice(file);
    out
}

/// A disc whose directory has two sectors. The game is in the second one.
fn disc(size: u32) -> Disc {
    let mut disc = Disc::new();
    let mut volume = [0; SECTOR];
    volume[1..6].copy_from_slice(b"CD001");
    volume[0x8C..0x90].copy_from_slice(&TABLE.to_le_bytes());
    disc.insert(VOLUME, volume);
    let mut table = [0; SECTOR];
    table[2..6].copy_from_slice(&ROOT.to_le_bytes());
    disc.insert(TABLE, table);
    let first = [
        record(&[0], IS_DIRECTORY, ROOT, 2 * 2048),
        record(b"BOOT.BIN;1", IS_DIRECTORY, 7, 2048),
        record(b"BOOT.BIN;1", 0, LINK, LINK_BYTES),
    ]
    .concat();
    let second = record(b"GAME_ONE.BIN;1", 0, GAME, size);
    for (at, records) in (ROOT..).zip([first, second]) {
        let mut sector = [0; SECTOR];
        sector[..records.len()].copy_from_slice(&records);
        disc.insert(at, sector);
    }
    let mut link = [0; SECTOR];
    link[0xC0..0xCC].copy_from_slice(b"GAME_ONE.BIN");
    disc.insert(LINK, link);
    for at in 0..size.div_ceil(2048) {
        disc.insert(GAME + at, [u8::try_from(at).unwrap(); SECTOR]);
    }
    disc
}

fn load(pic: &[u8], disc: &Disc) -> Result<Vec<u8>, Error<u32>> {
    image(pic, |lba| disc.get(&lba).copied().ok_or(lba))
}

#[test]
fn the_pic_leads_to_the_decrypted_game() {
    let game = load(&pic(b"BOOT.BIN"), &disc(2049)).unwrap();
    assert_eq!(game.len(), 2 * SECTOR);
    // OpenSSL gives the constants for the key and a cipher block of 00 or 01
    // bytes, all with their bytes in reverse order.
    assert!(game[..SECTOR].chunks(8).all(|block| block == ZEROS));
    assert!(game[SECTOR..].chunks(8).all(|block| block == ONES));
    // A PIC can also name the game itself.
    assert_eq!(load(&pic(b"GAME_ONE.BIN"), &disc(2049)), Ok(game));
}

#[test]
fn a_disc_or_a_pic_of_another_kind_is_refused() {
    let good = disc(2048);
    let file = pic(b"BOOT.BIN");
    assert_eq!(load(&file[1..], &good), Err(Error::Pic));
    let mut other = file.clone();
    other[LAYOUT_FLAG] = 1;
    assert_eq!(load(&other, &good), Err(Error::Pic));
    assert_eq!(load(&pic(b"BOOT"), &good), Err(Error::File));
    assert_eq!(load(&file, &Disc::new()), Err(Error::Read(VOLUME)));
    for empty in [VOLUME, ROOT] {
        let mut disc = good.clone();
        disc.insert(empty, [0; SECTOR]);
        assert_eq!(load(&file, &disc), Err(Error::Volume));
    }
    let mut lost = good;
    lost.remove(&GAME);
    assert_eq!(load(&file, &lost), Err(Error::Read(GAME)));
    assert_eq!(load(&file, &disc(0)), Err(Error::Size));
    // The size is refused before a sector of the game is read.
    let mut large = disc(0);
    let mut sector = [0; SECTOR];
    let entry = record(b"GAME_ONE.BIN;1", 0, GAME, 0x2000_0001);
    sector[..entry.len()].copy_from_slice(&entry);
    large.insert(ROOT + 1, sector);
    assert_eq!(load(&file, &large), Err(Error::Size));
}

#[test]
fn the_memory_wraps_at_a_power_of_two() {
    let memory = Memory::new([1, 2, 3, 4, 5].into()).unwrap();
    let read = [0, 4, 5, 7, 8, 0x1FFF_FFF9].map(|at| memory.byte(at));
    assert_eq!(read, [1, 5, 0, 0, 1, 2]);
    assert_eq!(memory.word(7), 0x0100);
    assert!(Memory::new(Box::new([])).is_none());
}
