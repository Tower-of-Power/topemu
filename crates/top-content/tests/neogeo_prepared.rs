// SPDX-License-Identifier: MPL-2.0
//! Round-trip and rejection tests for the prepared Neo Geo image container.

use top_content::neogeo::{FORMAT_VERSION, PreparedError, PreparedImage, RECIPE_MAX, Region};

fn sample() -> PreparedImage {
    let mut image = PreparedImage::new("synthetic-test.v1", 2048).unwrap();
    image.set_region(Region::P, (0..=255).collect()).unwrap();
    image.set_region(Region::S, vec![0x11; 96]).unwrap();
    image.set_region(Region::M1, vec![0xc3, 0, 1]).unwrap();
    image.set_region(Region::VA, vec![7; 33]).unwrap();
    image.set_region(Region::C, vec![0xa5; 128]).unwrap();
    image
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in bytes {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex(&Sha256::digest(bytes))
}

#[test]
fn round_trip_preserves_every_field() {
    let image = sample();
    let decoded = PreparedImage::decode(&image.encode()).unwrap();
    assert_eq!(decoded, image);
    assert_eq!(decoded.recipe(), "synthetic-test.v1");
    assert_eq!(decoded.cart_ram_bytes(), 2048);
    assert_eq!(decoded.region(Region::M1), Some(&[0xc3, 0, 1][..]));
    assert_eq!(decoded.manifest(), image.manifest());
}

#[test]
fn absent_and_empty_regions_stay_distinct() {
    let mut image = PreparedImage::new("empty-vs-absent", 0).unwrap();
    image.set_region(Region::VB, Vec::new()).unwrap();
    let decoded = PreparedImage::decode(&image.encode()).unwrap();
    assert_eq!(decoded.region(Region::VB), Some(&[][..]));
    assert_eq!(decoded.region(Region::VA), None);
    let none = PreparedImage::new("empty-vs-absent", 0).unwrap();
    assert_ne!(none.encode(), image.encode());
}

#[test]
fn encoding_ignores_the_order_regions_were_set_in() {
    let forward = sample();
    let mut backward = PreparedImage::new("synthetic-test.v1", 2048).unwrap();
    for region in Region::ALL.into_iter().rev() {
        if let Some(bytes) = forward.region(region) {
            backward.set_region(region, bytes.to_vec()).unwrap();
        }
    }
    assert_eq!(forward.encode(), backward.encode());
}

#[test]
fn version_one_encoding_is_pinned() {
    // Guards the byte layout: a change here needs a new FORMAT_VERSION.
    assert_eq!(FORMAT_VERSION, 1);
    let mut image = PreparedImage::new("pin", 4).unwrap();
    image.set_region(Region::P, vec![1, 2, 3]).unwrap();
    let bytes = image.encode();
    assert_eq!(&bytes[..8], b"TOPNGPI\0");
    assert_eq!(&bytes[8..20], &[1, 0, 0, 0, 4, 0, 0, 0, 3, 0, 1, 0]);
    assert_eq!(&bytes[20..23], b"pin");
    assert_eq!(&bytes[23..27], &[1, 0, 0, 0]);
    assert_eq!(&bytes[27..31], &[3, 0, 0, 0]);
    assert_eq!(bytes.len(), 23 + 40 + 32 + 3);
    assert_eq!(&bytes[bytes.len() - 3..], &[1, 2, 3]);
    assert_eq!(
        sha256_hex(&bytes),
        "34f2be7e7688e1804bfaa5c810ec5b6ae832eac3e1ae0736a613074b6d66f301"
    );
}

#[test]
fn manifest_text_lists_every_region_and_the_digest() {
    let manifest = sample().manifest();
    let text = manifest.to_text();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "topemu-neogeo-prepared 1");
    assert_eq!(lines[1], "recipe synthetic-test.v1");
    assert_eq!(lines[2], "cart-ram 2048");
    assert_eq!(lines.len(), 3 + 5 + 1);
    assert!(lines[3].starts_with("P 256 "));
    assert!(lines[7].starts_with("C 128 "));
    assert_eq!(lines[8], format!("manifest {}", hex(&manifest.digest())));
}

#[test]
fn recipe_grammar_is_enforced() {
    for bad in ["", "Upper", "has space", "slash/ed", "é"] {
        assert_eq!(
            PreparedImage::new(bad, 0).unwrap_err(),
            PreparedError::InvalidRecipe,
            "{bad:?}"
        );
    }
    assert_eq!(
        PreparedImage::new(&"a".repeat(RECIPE_MAX + 1), 0).unwrap_err(),
        PreparedError::InvalidRecipe
    );
    assert!(PreparedImage::new(&"a".repeat(RECIPE_MAX), 0).is_ok());
}

#[test]
fn every_truncation_is_rejected() {
    let bytes = sample().encode();
    for len in 0..bytes.len() {
        assert!(
            PreparedImage::decode(&bytes[..len]).is_err(),
            "accepted a {len}-byte prefix"
        );
    }
}

#[test]
fn trailing_bytes_are_rejected() {
    let mut bytes = sample().encode();
    bytes.push(0);
    assert_eq!(
        PreparedImage::decode(&bytes).unwrap_err(),
        PreparedError::TrailingBytes
    );
}

#[test]
fn any_flipped_head_byte_is_rejected() {
    let image = sample();
    let bytes = image.encode();
    // Header, recipe, table and manifest digest.
    let head = 20 + image.recipe().len() + 40 * 5 + 32;
    for i in 0..head {
        let mut bad = bytes.clone();
        bad[i] ^= 0x01;
        assert!(
            PreparedImage::decode(&bad).is_err(),
            "accepted a flipped bit in head byte {i}"
        );
    }
}

#[test]
fn a_flipped_payload_byte_names_its_region() {
    let image = sample();
    let bytes = image.encode();
    let head = 20 + image.recipe().len() + 40 * 5 + 32;
    let mut offset = head;
    for region in Region::ALL {
        let Some(data) = image.region(region) else {
            continue;
        };
        let mut bad = bytes.clone();
        bad[offset + data.len() - 1] ^= 0x80;
        assert_eq!(
            PreparedImage::decode(&bad).unwrap_err(),
            PreparedError::RegionHashMismatch(region)
        );
        offset += data.len();
    }
}

#[test]
fn unknown_version_is_reported_before_anything_else() {
    let mut bytes = sample().encode();
    bytes[8] = 2;
    assert_eq!(
        PreparedImage::decode(&bytes).unwrap_err(),
        PreparedError::UnsupportedVersion(2)
    );
    bytes[0] = b'X';
    assert_eq!(
        PreparedImage::decode(&bytes).unwrap_err(),
        PreparedError::BadMagic
    );
}

/// Re-seal a hand-edited head so only the checked rule can reject it.
fn reseal(mut bytes: Vec<u8>, head: usize) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(&bytes[..head]);
    bytes[head..head + 32].copy_from_slice(&digest);
    bytes
}

#[test]
fn a_resealed_bad_table_is_still_rejected() {
    let image = sample();
    let bytes = image.encode();
    let table = 20 + image.recipe().len();
    let head = table + 40 * 5;

    let mut swapped = bytes.clone();
    let (a, b) = (table, table + 40);
    for i in 0..40 {
        swapped.swap(a + i, b + i);
    }
    assert_eq!(
        PreparedImage::decode(&reseal(swapped, head)).unwrap_err(),
        PreparedError::RegionOrder
    );

    let mut duplicated = bytes.clone();
    duplicated[table + 40] = duplicated[table];
    assert_eq!(
        PreparedImage::decode(&reseal(duplicated, head)).unwrap_err(),
        PreparedError::RegionOrder
    );

    let mut unknown = bytes.clone();
    unknown[table + 40 * 4] = 9;
    assert_eq!(
        PreparedImage::decode(&reseal(unknown, head)).unwrap_err(),
        PreparedError::UnknownRegion(9)
    );

    let mut reserved = bytes.clone();
    reserved[table + 1] = 1;
    assert_eq!(
        PreparedImage::decode(&reseal(reserved, head)).unwrap_err(),
        PreparedError::ReservedNotZero
    );

    let mut flags = bytes;
    flags[10] = 1;
    assert_eq!(
        PreparedImage::decode(&reseal(flags, head)).unwrap_err(),
        PreparedError::ReservedNotZero
    );
}

#[test]
fn a_huge_declared_length_fails_before_allocating() {
    let mut image = PreparedImage::new("huge", 0).unwrap();
    image.set_region(Region::P, vec![0; 4]).unwrap();
    let mut bytes = image.encode();
    let len_at = 20 + 4 + 4;
    bytes[len_at..len_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let head = 20 + 4 + 40;
    assert_eq!(
        PreparedImage::decode(&reseal(bytes, head)).unwrap_err(),
        PreparedError::Truncated
    );
}
