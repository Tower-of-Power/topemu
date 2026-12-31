// SPDX-License-Identifier: MPL-2.0
//! A Neo Geo that starts without real firmware. The BIOS and the game are a
//! few instructions written for these tests.
use std::{fs, path::Path};

use top_content::{
    firmware::neogeo::{CATALOG, Entry},
    neogeo::neo_format::NeoFile,
};
use top_runtime::{NeoGeoBoard, NeoGeoFirmware};

use crate::folders::Folders;

const BIOS: &str = "neogeo-fixture.rom";

fn words(out: &mut [u8], at: usize, code: &[u16]) {
    for (word, slot) in code.iter().zip(out[at..].as_chunks_mut::<2>().0) {
        slot.copy_from_slice(&word.to_be_bytes());
    }
}

/// Put the BIOS in the BIOS folder of the desktop at `root`.
pub(crate) fn install(root: &Path) {
    let mut bios = vec![0; 0x2_0000];
    // SP = $10F300, PC = $C00100.
    words(&mut bios, 0, &[0x0010, 0xf300, 0x00c0, 0x0100]);
    words(
        &mut bios,
        0x100,
        &[
            0x13fc, 0, 0x003a, 0x0013, // MOVE.B #0,$3A0013: the game's vectors
            0x4ef9, 0, 0x0100, // JMP $000100
        ],
    );
    let folder = Folders::legacy(root.to_owned()).default_bios();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(BIOS), bios).unwrap();
}

/// The set that [`install`] put in `folder`. No catalogue row describes it, so
/// it borrows the name and the class of the first stock BIOS.
pub(super) fn firmware(folder: &Path, board: NeoGeoBoard) -> Option<(Entry, NeoGeoFirmware)> {
    let bios = fs::read(folder.join(BIOS)).ok()?;
    let mvs = board == NeoGeoBoard::Mvs;
    let firmware = NeoGeoFirmware::new(
        board,
        bios.into(),
        mvs.then(|| vec![0x76; 0x2_0000].into()),
        mvs.then(|| vec![0; 0x2_0000].into()),
        vec![0; 0x1_0000].into(),
    )
    .unwrap();
    Some((CATALOG[0], firmware))
}

/// A `.neo` file. Its game adds up what it reads from the first player for
/// ever, so its work RAM depends on when a button changed.
pub(crate) fn cartridge() -> Vec<u8> {
    let mut p = vec![0; 0x10_0000];
    words(
        &mut p,
        0x100,
        &[
            0x7000, 0x7200, // MOVEQ #0,D0; MOVEQ #0,D1
            0x1039, 0x0030, 0x0000, // MOVE.B $300000,D0
            0xd280, // ADD.L D0,D1
            0x23c1, 0x0010, 0x0000, // MOVE.L D1,$100000
            0x13fc, 0, 0x0030, 0x0001, // MOVE.B #0,$300001: the watchdog
            0x60e8, // BRA.S to the read
        ],
    );
    let game = NeoFile {
        ngh: 0xfff0,
        year: 0,
        genre: 0,
        screenshot: 0,
        name: "Fixture".into(),
        manufacturer: String::new(),
        p,
        s: vec![0; 0x2_0000],
        m1: vec![0x76; 0x1_0000],
        va: vec![0; 0x1_0000],
        vb: None,
        c: vec![0; 0x10_0000],
    };
    game.encode().unwrap()
}
