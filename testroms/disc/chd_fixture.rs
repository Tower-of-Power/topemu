// SPDX-License-Identifier: MPL-2.0
//! Uncompressed standalone CD CHD v5 test fixture writer.

use std::{fs, path::Path};

const UNIT: u32 = 2448;

pub fn synthetic(path: &Path, metadata: &[&str], units: u32) {
    // Minimal standalone uncompressed v5, authored here rather than an
    // encoder dependency. Four-unit hunks; each map word is a hunk offset.
    let hunk = 4 * UNIT as usize;
    let count = units.div_ceil(4) as usize;
    let meta = 124 + 4 * count;
    let metadata_len: usize = metadata.iter().map(|text| 17 + text.len()).sum();
    let first = (meta + metadata_len).div_ceil(hunk);
    let mut bytes = vec![0; first * hunk];
    bytes[..8].copy_from_slice(b"MComprHD");
    bytes[8..12].copy_from_slice(&124u32.to_be_bytes());
    bytes[12..16].copy_from_slice(&5u32.to_be_bytes());
    bytes[32..40].copy_from_slice(&(u64::from(units) * u64::from(UNIT)).to_be_bytes());
    bytes[40..48].copy_from_slice(&124u64.to_be_bytes());
    bytes[48..56].copy_from_slice(&(meta as u64).to_be_bytes());
    bytes[56..60].copy_from_slice(&u32::try_from(hunk).unwrap().to_be_bytes());
    bytes[60..64].copy_from_slice(&UNIT.to_be_bytes());
    bytes[84..104].copy_from_slice(&[0x5a; 20]);
    for i in 0..count {
        bytes[124 + 4 * i..128 + 4 * i]
            .copy_from_slice(&u32::try_from(i + first).unwrap().to_be_bytes());
    }
    let mut at = meta;
    for (i, text) in metadata.iter().enumerate() {
        let end = at + 16 + text.len() + 1;
        let tag = if text.starts_with("SESSION:") {
            b"CHSE"
        } else {
            b"CHT2"
        };
        bytes[at..at + 4].copy_from_slice(tag);
        bytes[at + 4..at + 8].copy_from_slice(
            &(0x0100_0000u32 | (u32::try_from(text.len()).unwrap() + 1)).to_be_bytes(),
        );
        if i + 1 < metadata.len() {
            bytes[at + 8..at + 16].copy_from_slice(&(end as u64).to_be_bytes());
        }
        bytes[at + 16..end - 1].copy_from_slice(text.as_bytes());
        at = end;
    }
    fs::write(path, bytes).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_len(((first + count) * hunk) as u64)
        .unwrap();
}

pub fn synthetic_with_data(path: &Path, metadata: &[&str], data: &[u8]) {
    let units = u32::try_from(data.len() / UNIT as usize).unwrap();
    synthetic(path, metadata, units);
    let hunk = 4 * UNIT as usize;
    let count = units.div_ceil(4) as usize;
    let meta = 124 + 4 * count;
    let metadata_len: usize = metadata.iter().map(|text| 17 + text.len()).sum();
    let first = (meta + metadata_len).div_ceil(hunk);
    let mut file = fs::read(path).unwrap();
    file[first * hunk..first * hunk + data.len()].copy_from_slice(data);
    fs::write(path, file).unwrap();
}
