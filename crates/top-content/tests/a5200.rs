// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 archive and bare-file resolution (issue #507). Synthetic images
//! only; the corpus check needs the owner's dumps.

use std::{
    fs,
    io::{Cursor, Write},
    path::PathBuf,
};

use top_content::{
    Family, FamilyChoice, HEAD, Source,
    a5200::{Cartridge, CartridgeError, Introspect, Provenance, ResolveError, Scheme, resolve},
    read_prefix,
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn car(scheme: Scheme) -> Vec<u8> {
    let payload: Vec<u8> = (0..scheme.payload_len())
        .map(|i| u8::try_from(i >> 13).unwrap())
        .collect();
    let sum: u32 = payload.iter().map(|&b| u32::from(b)).sum();
    let mut image = b"CART".to_vec();
    image.extend(scheme.cart_type().to_be_bytes());
    image.extend(sum.to_be_bytes());
    image.extend([0; 4]);
    image.extend(payload);
    image
}

/// Open `image` both bare and zipped, and return the bytes each route yields.
fn open(image: &[u8]) -> [Vec<u8>; 2] {
    let dir = tempfile::tempdir().unwrap();
    let bare = dir.path().join("game.car");
    fs::write(&bare, image).unwrap();
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("game.car", SimpleFileOptions::default())
        .unwrap();
    writer.write_all(image).unwrap();
    let zipped = dir.path().join("game.zip");
    fs::write(&zipped, writer.finish().unwrap().into_inner()).unwrap();
    [bare, zipped].map(|path: PathBuf| {
        let (bytes, _, family) = Source::file(path)
            .read_family(FamilyChoice::Auto, None)
            .unwrap();
        assert_eq!(family.family, Family::Atari5200);
        bytes
    })
}

#[test]
fn headered_images_resolve_alike_bare_and_archived() {
    for scheme in [
        Scheme::Linear16TwoChip,
        Scheme::Linear16OneChip,
        Scheme::Linear32,
    ] {
        for bytes in open(&car(scheme)) {
            let found = resolve(&bytes, None).unwrap();
            assert_eq!(
                (found.scheme, found.provenance),
                (scheme, Provenance::Header)
            );
            let cart = Cartridge::new(found.scheme, found.payload.into()).unwrap();
            assert_eq!(cart.scheme(), scheme);
        }
    }
}

#[test]
fn above_the_scan_prefix_the_whole_image_is_read_and_refused_by_type() {
    for scheme in [Scheme::BountyBob, Scheme::SuperCart512] {
        let image = car(scheme);
        assert!(image.len() > HEAD);
        let prefix = read_prefix(&mut image.as_slice(), image.len() as u64).unwrap();
        assert_eq!(prefix, image);
        for bytes in open(&image) {
            let found = resolve(&bytes, None).unwrap();
            assert_eq!(found.scheme, scheme);
            assert_eq!(
                Cartridge::new(found.scheme, found.payload.into()).unwrap_err(),
                CartridgeError::UnsupportedScheme(scheme)
            );
        }
    }
}

/// `TOP_A5200_CORPUS` is a directory of extracted or zipped No-Intro members.
/// A catalogued payload must resolve to a concrete scheme or, for a `6|16`
/// row, to the typed ambiguity.
#[test]
#[ignore = "M-A52 general check: needs the No-Intro corpus"]
fn every_corpus_dump_resolves() {
    let dir = std::env::var_os("TOP_A5200_CORPUS").expect("TOP_A5200_CORPUS");
    let mut seen = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let (bytes, _, _) = Source::file(&path)
            .read_family(FamilyChoice::Explicit(Family::Atari5200), None)
            .unwrap();
        match resolve(&bytes, None) {
            Ok(_) => {}
            Err(ResolveError::Ambiguous {
                payload_len: 0x4000,
                ..
            }) => eprintln!("ambiguous 16 KiB: {}", path.display()),
            Err(error) => panic!("{}: {error}", path.display()),
        }
        seen += 1;
    }
    assert!(seen > 0);
}
