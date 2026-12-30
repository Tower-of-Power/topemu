// SPDX-License-Identifier: MPL-2.0
//! AES with periodic 68000 work RAM writes and a continuous YM2610 SSG tone.
use top_core::neogeo::{Board, Cartridge, Firmware};
use top_session::NeoGeoSession;

pub fn boot() -> NeoGeoSession {
    let mut bios = vec![0; 0x2_0000];
    bios[..8].copy_from_slice(&[0x00, 0x10, 0xf3, 0x00, 0x00, 0xc0, 0x01, 0x00]);
    // Space the watch hits far enough apart for each run to produce PCM.
    let code = [
        0x303c_u16, 999, // MOVE.W #999,D0
        0x51c8, 0xfffe, // DBRA D0,*
        0x33c0, 0x0010, 0x0000, // MOVE.W D0,$100000.l
        0x60f0, // BRA.S $c00100
    ];
    for (dst, word) in bios[0x100..].chunks_exact_mut(2).zip(code) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    let firmware = Firmware::new(
        Board::Aes,
        bios.into(),
        None,
        None,
        vec![0; 0x1_0000].into(),
    )
    .unwrap();
    let mut m1 = Vec::new();
    for (reg, value) in [(0, 120), (7, 0x3e), (8, 11)] {
        // LD A,reg / OUT ($04),A / LD A,value / OUT ($05),A
        m1.extend([0x3e, reg, 0xd3, 4, 0x3e, value, 0xd3, 5]);
    }
    m1.resize(0x1_0000, 0x76); // HALT
    let cart = Cartridge {
        p: vec![0; 0x10_0000].into(),
        m1: m1.into(),
        ..Cartridge::default()
    };
    NeoGeoSession::boot(Board::Aes, firmware, Some(cart)).unwrap()
}

pub const FIELDS: u64 = 3;

pub fn assert_watch_parity(capture: impl Fn(bool) -> Vec<[i16; 2]>) {
    let plain = capture(false);
    let grid = Board::Aes.grid();
    let expected = (FIELDS * grid.field()).div_ceil(grid.output_pair());
    assert_eq!(plain.len() as u64, expected);
    assert!(plain.windows(2).any(|pair| pair[0] != pair[1]));
    let watched = capture(true);
    assert_eq!(watched.len(), plain.len());
    for (index, (actual, expected)) in watched.iter().zip(&plain).enumerate() {
        assert_eq!(actual, expected, "stereo frame {index}");
    }
}
