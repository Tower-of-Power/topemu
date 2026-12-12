// SPDX-License-Identifier: MPL-2.0
//! C1/MSU-MD regression golden, measured on the pre-P1 importer as well as P1.
//! Pre-P1 baseline: 78b89df8c50366576bba61665b3aa71d4e5e66b7.
//! Synthetic square tones only. REM loop comments stay inert on this path.
use sha2::{Digest, Sha256};
use std::fs;
use top_content::{ImportOptions, import_cue};

#[test]
fn msu_md_import_is_bit_identical_to_pre_mdplus() {
    let dir = tempfile::tempdir().unwrap();
    let mut wave = b"RIFF".to_vec();
    wave.extend((36u32 + 2352).to_le_bytes());
    wave.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    wave.extend(44100u32.to_le_bytes());
    wave.extend(176_400u32.to_le_bytes());
    wave.extend(b"\x04\0\x10\0data");
    wave.extend(2352u32.to_le_bytes());
    for i in 0..588 {
        let left: i16 = if i % 100 < 50 { 12000 } else { -12000 };
        wave.extend(left.to_le_bytes());
        wave.extend((-left / 2).to_le_bytes());
    }
    fs::write(dir.path().join("tone.wav"), &wave).unwrap();
    for kind in ["WAVE", "BINARY"] {
        let path = dir.path().join("pack.cue");
        fs::write(&path, format!("FILE tone.wav {kind}\nTRACK 01 AUDIO\nREM LOOP 999\nREM NOLOOP\nINDEX 01 00:00:00\n")).unwrap();
        let disc = import_cue(&path, &ImportOptions::new()).unwrap();
        let mut bytes = Sha256::new();
        bytes.update(disc.fingerprint());
        bytes.update(disc.toc().media_digest());
        for sector in disc.toc().sectors() {
            bytes.update(sector.raw);
            bytes.update(sector.subcode);
        }
        let expected = if kind == "WAVE" {
            "4c3015c5935eb172215f73848a82d51c32f2679970576bb47693a06c8c8f95a7"
        } else {
            "06e18328a9c132304442ac297d32908d407c86d09534833b2d40d1a948e34ce9"
        };
        assert_eq!(format!("{:x}", bytes.finalize()), expected, "{kind}");
        assert_eq!(disc.manifest().provenance.texts.len(), 2);
    }
}
