// SPDX-License-Identifier: MPL-2.0
//! Synthetic images only.

use alloc::{vec, vec::Vec};

use super::{
    HeaderEvidence, HeaderRejection, Provenance, ResolveError, Scheme, choose, forty,
    needs_full_digest, resolve,
};

fn headered(id: u32, payload: &[u8]) -> Vec<u8> {
    let sum: u32 = payload.iter().map(|&b| u32::from(b)).sum();
    let mut image = b"CART".to_vec();
    image.extend(id.to_be_bytes());
    image.extend(sum.to_be_bytes());
    image.extend([0; 4]);
    image.extend(payload);
    image
}

#[test]
fn valid_header_selects_each_sixteen_kib_wiring() {
    let payload = vec![0; 0x4000];
    for scheme in [Scheme::Linear16TwoChip, Scheme::Linear16OneChip] {
        let image = headered(scheme.cart_type(), &payload);
        let found = resolve(&image, None).unwrap();
        assert_eq!(
            (found.scheme, found.provenance),
            (scheme, Provenance::Header)
        );
        assert_eq!(found.payload, payload);
        assert_eq!(found.header, HeaderEvidence::Valid(scheme));
    }
}

#[test]
fn rejected_header_reports_its_reason_beside_the_accepted_scheme() {
    let payload = vec![1; 0x8000];
    let good = headered(4, &payload);
    for (at, byte, reason) in [
        (15, 1, HeaderRejection::ReservedNotZero),
        (7, 99, HeaderRejection::UnsupportedType(99)),
        (7, 19, HeaderRejection::Length),
        (11, 1, HeaderRejection::Checksum),
    ] {
        let mut image = good.clone();
        image[at] = byte;
        let found = resolve(&image, None).unwrap();
        assert_eq!(found.header, HeaderEvidence::Rejected(reason));
        assert_eq!(found.provenance, Provenance::Heuristic);
        assert_eq!(found.scheme, Scheme::Linear32);
    }
    assert_eq!(
        resolve(b"CART\0\0\0\x04", None),
        Err(ResolveError::TruncatedHeader)
    );
}

#[test]
fn precedence_is_override_hash_header_heuristic() {
    let payload = vec![0; 0x4000];
    let (one, two) = (Scheme::Linear16OneChip, Scheme::Linear16TwoChip);
    assert_eq!(
        choose(Some(two), Some(one), Some(one), &payload),
        Ok((two, Provenance::Override))
    );
    assert_eq!(
        choose(None, Some(one), Some(two), &payload),
        Ok((one, Provenance::Hash))
    );
    assert_eq!(
        choose(None, None, Some(two), &payload),
        Ok((two, Provenance::Header))
    );
    assert_eq!(
        choose(Some(Scheme::Linear8), Some(one), None, &payload),
        Err(ResolveError::InvalidOverride {
            scheme: Scheme::Linear8,
            payload_len: 0x4000
        })
    );
    let image = headered(6, &payload);
    let found = resolve(&image, Some(one)).unwrap();
    assert!(found.conflicting_hints);
}

#[test]
fn size_shortlist_and_typed_failures() {
    for (len, scheme) in [
        (0x1000, Scheme::Linear4),
        (0x2000, Scheme::Linear8),
        (0x8000, Scheme::Linear32),
        (0x1_0000, Scheme::SuperCart64),
        (0x8_0000, Scheme::SuperCart512),
    ] {
        assert_eq!(resolve(&vec![0; len], None).unwrap().scheme, scheme);
    }
    assert_eq!(
        resolve(&[0; 100], None),
        Err(ResolveError::UnsupportedSize { payload_len: 100 })
    );
    for len in [0x4000, 0xa000] {
        let error = resolve(&vec![0; len], None).unwrap_err();
        assert!(matches!(
            error,
            ResolveError::Ambiguous { candidates, payload_len }
                if candidates.len() == 2 && payload_len == len
        ));
    }
}

#[test]
fn entry_point_stores_pick_the_sixteen_kib_wiring() {
    // Entry $A000 is offset $2000 on both wirings; the code jumps nowhere.
    // Put the stores where only one wiring reads them: entry $8000 is offset
    // 0 on one-chip and $2000 on two-chip.
    for (at, scheme) in [
        (0, Scheme::Linear16OneChip),
        (0x2000, Scheme::Linear16TwoChip),
    ] {
        let mut payload = vec![0xea; 0x4000];
        for i in 0..6 {
            payload[at + i * 3..][..3].copy_from_slice(&[0x8d, 0x00, 0xe8]);
        }
        payload[0x3ffe..].copy_from_slice(&[0x00, 0x80]);
        assert_eq!(resolve(&payload, None).unwrap().scheme, scheme);
    }
}

#[test]
fn jump_targets_pick_the_sixteen_kib_wiring() {
    for (targets, scheme) in [
        ([0x80, 0xa0], Scheme::Linear16OneChip),
        ([0x40, 0x80], Scheme::Linear16TwoChip),
    ] {
        let mut payload = vec![0; 0x4000];
        for (i, high) in targets.into_iter().enumerate() {
            payload[i * 3..][..3].copy_from_slice(&[0x4c, 0x00, high]);
        }
        assert_eq!(resolve(&payload, None).unwrap().scheme, scheme);
    }
}

#[test]
fn forty_kib_needs_exactly_one_boot_trailer() {
    // "GAME" in mode 7 codes, year "83", entry $8000.
    let mut trailer = [0; 24];
    trailer[..4].copy_from_slice(&[0x27, 0x21, 0x2d, 0x25]);
    trailer[20..].copy_from_slice(&[0x18, 0x13, 0x00, 0x80]);
    let mut payload = vec![0; 0xa000];
    assert_eq!(forty(&payload), None);
    payload[0x1fe8..0x2000].copy_from_slice(&trailer);
    assert_eq!(forty(&payload), Some(Scheme::BountyBobFixedFirst));
    payload[0x9fe8..].copy_from_slice(&trailer);
    assert_eq!(forty(&payload), None);
    payload[0x1fe8..0x2000].fill(0);
    assert_eq!(forty(&payload), Some(Scheme::BountyBob));
}

#[test]
fn full_digest_covers_long_raw_and_headered_images() {
    for len in [0x8010, 0xa000, 0xa010, 0x8_0000, 0x8_0010] {
        assert!(needs_full_digest(len), "{len:#x}");
    }
    for len in [0x4010, 0x8000, 0x9000, 0x10_0000] {
        assert!(!needs_full_digest(len), "{len:#x}");
    }
}
