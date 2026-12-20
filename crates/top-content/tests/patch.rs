// SPDX-License-Identifier: MPL-2.0
//! Synthetic vectors for the single-source format contracts in `crates/top-content/src/patch.rs`.
use sha1::Sha1;
use sha2::{Digest, Sha256};
use top_content::patch::{
    HashSubject, MAX_OUTPUT_BYTES, PatchError, PatchFormat, apply, apply_verified,
    apply_verified_sha256, detect,
};

fn integer(mut value: u64, out: &mut Vec<u8>) {
    loop {
        let digit = u8::try_from(value & 127).unwrap();
        value >>= 7;
        if value == 0 {
            out.push(digit | 128);
            break;
        }
        out.push(digit);
        value -= 1;
    }
}

fn finish(mut patch: Vec<u8>, base: &[u8], result: &[u8]) -> Vec<u8> {
    patch.extend(crc32fast::hash(base).to_le_bytes());
    patch.extend(crc32fast::hash(result).to_le_bytes());
    repair_crc(&mut patch, false);
    patch
}

fn repair_crc(patch: &mut Vec<u8>, has_crc: bool) {
    if has_crc {
        patch.truncate(patch.len() - 4);
    }
    patch.extend(crc32fast::hash(patch).to_le_bytes());
}

fn header(magic: &[u8], source: u64, target: u64) -> Vec<u8> {
    let mut patch = magic.to_vec();
    integer(source, &mut patch);
    integer(target, &mut patch);
    patch
}

fn bps(base: &[u8], result: &[u8], actions: &[u8]) -> Vec<u8> {
    let mut patch = header(b"BPS1", base.len() as u64, result.len() as u64);
    integer(3, &mut patch);
    patch.extend(b"abc"); // Opaque metadata.
    patch.extend(actions);
    finish(patch, base, result)
}

fn action(mode: u64, len: u64, out: &mut Vec<u8>) {
    integer(((len - 1) << 2) | mode, out);
}

fn ups(base: &[u8], result: &[u8]) -> Vec<u8> {
    let mut patch = header(b"UPS1", base.len() as u64, result.len() as u64);
    let mut cursor = 0;
    let mut previous = 0;
    let extent = base.len().max(result.len());
    while cursor < extent {
        let xor = |i| base.get(i).copied().unwrap_or(0) ^ result.get(i).copied().unwrap_or(0);
        if xor(cursor) == 0 {
            cursor += 1;
            continue;
        }
        integer((cursor - previous) as u64, &mut patch);
        while cursor < extent && xor(cursor) != 0 {
            patch.push(xor(cursor));
            cursor += 1;
        }
        patch.push(0);
        cursor += 1;
        previous = cursor;
    }
    finish(patch, base, result)
}

#[test]
fn magic_and_wrong_format() {
    for (magic, format) in [
        (b"PATCH".as_slice(), PatchFormat::Ips),
        (b"BPS1".as_slice(), PatchFormat::Bps),
        (b"UPS1".as_slice(), PatchFormat::Ups),
    ] {
        assert_eq!(detect(magic), Some(format));
        assert_eq!(detect(&magic[..magic.len() - 1]), None);
    }
    assert_eq!(
        apply(PatchFormat::Ips, b"", b"BPS1"),
        Err(PatchError::WrongMagic)
    );
}

#[test]
fn ips_literals_rle_growth_overlap_and_truncation() {
    let patch = b"PATCH\0\0\x01\0\x02xy\0\0\x05\0\0\0\x03z\0\0\x02\0\x01!EOF";
    assert_eq!(
        apply(PatchFormat::Ips, b"abc", patch).unwrap(),
        b"ax!\0\0zzz"
    );
    let mut truncate = patch.to_vec();
    truncate.extend([0, 0, 2]);
    assert_eq!(apply(PatchFormat::Ips, b"abc", &truncate).unwrap(), b"ax");
    assert_eq!(
        apply(PatchFormat::Ips, b"a", b"PATCHEOF\0\0\x03").unwrap(),
        b"a\0\0"
    );
    assert_eq!(
        apply(PatchFormat::Ips, b"abc", b"PATCHEOF\0\0\0").unwrap(),
        b""
    );
    assert_eq!(
        apply(PatchFormat::Ips, b"abc", b"PATCHEOF").unwrap(),
        b"abc"
    );
    assert!(apply(PatchFormat::Ips, b"", b"PATCHEOFx").is_err());
    assert!(apply(PatchFormat::Ips, b"", b"PATCHEOF\0\0\0x").is_err());
    for end in 5..patch.len() - 3 {
        assert!(apply(PatchFormat::Ips, b"abc", &patch[..end]).is_err());
    }
}

#[test]
fn bps_all_actions_signed_offsets_and_overlap() {
    let base = b"abcdef";
    let mut actions = Vec::new();
    action(0, 2, &mut actions); // SourceRead ab
    action(1, 1, &mut actions);
    actions.push(b'!');
    action(2, 2, &mut actions);
    integer(8, &mut actions); // SourceCopy +4: ef
    action(2, 2, &mut actions);
    integer(11, &mut actions); // -5: bc
    action(3, 2, &mut actions);
    integer(4, &mut actions); // TargetCopy +2: !e
    action(3, 2, &mut actions);
    integer(5, &mut actions); // Rewind -2: !e
    action(3, 6, &mut actions);
    integer(6, &mut actions); // Advance +3 to index 7, overlapping !e repeats
    let result = b"ab!efbc!e!e!e!e!e";
    let patch = bps(base, result, &actions);
    assert_eq!(apply(PatchFormat::Bps, base, &patch).unwrap(), result);

    let repeat = bps(b"", b"xxxxx", &[0x81, b'x', 0x8f, 0x80]);
    assert_eq!(apply(PatchFormat::Bps, b"", &repeat).unwrap(), b"xxxxx");
    assert_eq!(
        apply(PatchFormat::Bps, b"", &bps(b"", b"", &[])).unwrap(),
        b""
    );
}

#[test]
fn ups_both_directions_growth_shrink_and_zero_padding() {
    for (base, result) in [
        (b"abcdef".as_slice(), b"aXYdef".as_slice()),
        (b"ab".as_slice(), b"ax\0y\0".as_slice()),
        (b"abcde".as_slice(), b"z".as_slice()),
        (b"".as_slice(), b"xyz".as_slice()),
        (b"same".as_slice(), b"same".as_slice()),
        (b"".as_slice(), b"".as_slice()),
    ] {
        let patch = ups(base, result);
        assert_eq!(apply(PatchFormat::Ups, base, &patch).unwrap(), result);
        assert_eq!(apply(PatchFormat::Ups, result, &patch).unwrap(), base);
    }
    // Two separated runs; terminators skip one unchanged byte.
    let patch = ups(b"abcdef", b"xbydez");
    assert_eq!(
        apply(PatchFormat::Ups, b"abcdef", &patch).unwrap(),
        b"xbydez"
    );
}

#[test]
fn embedded_checksums_are_all_enforced() {
    for (format, patch) in [
        (
            PatchFormat::Bps,
            bps(b"abc", b"xyz", &[0x89, b'x', b'y', b'z']),
        ),
        (PatchFormat::Ups, ups(b"abc", b"xyz")),
    ] {
        let mut bad = patch.clone();
        let end = bad.len();
        bad[end - 1] ^= 1;
        assert_eq!(
            apply(format, b"abc", &bad),
            Err(PatchError::CrcMismatch(HashSubject::Patch))
        );
        for (offset, subject) in [(12, HashSubject::Base), (8, HashSubject::Result)] {
            let mut bad = patch.clone();
            let end = bad.len();
            bad[end - offset] ^= 1;
            repair_crc(&mut bad, true);
            assert_eq!(
                apply(format, b"abc", &bad),
                Err(PatchError::CrcMismatch(subject))
            );
        }
        assert_eq!(
            apply(format, b"bad", &patch),
            Err(PatchError::CrcMismatch(HashSubject::Base))
        );
        assert_eq!(apply(format, b"", &patch), Err(PatchError::SizeMismatch));
        for end in 4..16 {
            assert!(apply(format, b"abc", &patch[..end.min(patch.len())]).is_err());
        }
    }
}

#[test]
fn verified_hashes_and_order() {
    let base = b"abc";
    let patch = b"PATCHEOF";
    let digest = |bytes: &[u8]| <[u8; 20]>::from(Sha1::digest(bytes));
    let hashes = [digest(patch), digest(base), digest(base)];
    assert_eq!(
        apply_verified(base, patch, hashes[0], hashes[1], hashes[2]).unwrap(),
        base
    );
    for (i, subject) in [HashSubject::Patch, HashSubject::Base, HashSubject::Result]
        .into_iter()
        .enumerate()
    {
        let mut bad = hashes;
        bad[i][0] ^= 1;
        assert_eq!(
            apply_verified(base, patch, bad[0], bad[1], bad[2]),
            Err(PatchError::Sha1Mismatch(subject))
        );
    }
    assert_eq!(
        apply_verified(b"", b"?", digest(b"?"), digest(b""), digest(b"")),
        Err(PatchError::UnknownFormat)
    );
}

#[test]
fn verified_sha256_hashes_and_order() {
    let source = b"abc";
    let patch = b"PATCHEOF";
    let digest = |bytes: &[u8]| <[u8; 32]>::from(Sha256::digest(bytes));
    let hashes = [digest(patch), digest(source), digest(source)];
    assert_eq!(
        apply_verified_sha256(source, patch, Some(hashes[0]), hashes[1], Some(hashes[2])).unwrap(),
        source
    );
    assert_eq!(
        apply_verified_sha256(source, patch, None, hashes[1], None).unwrap(),
        source
    );
    for (i, subject) in [HashSubject::Patch, HashSubject::Base, HashSubject::Result]
        .into_iter()
        .enumerate()
    {
        let mut tampered = hashes;
        tampered[i][0] ^= 1;
        assert_eq!(
            apply_verified_sha256(
                source,
                patch,
                Some(tampered[0]),
                tampered[1],
                Some(tampered[2])
            ),
            Err(PatchError::Sha256Mismatch(subject))
        );
    }
    assert_eq!(
        apply_verified_sha256(b"", b"?", Some(digest(b"?")), digest(b""), None),
        Err(PatchError::UnknownFormat)
    );
}

#[test]
fn malformed_bps_ranges_and_overflows() {
    for actions in [
        vec![0x80],       // SourceRead beyond empty base.
        vec![0x82, 0x81], // Negative source cursor.
        vec![0x83, 0x80], // Target copy before any output.
        vec![0x85, 1, 2], // Output overrun.
        vec![],           // Incomplete output.
        vec![0x81],       // Missing literal.
        vec![0x82],       // Missing offset.
        vec![0; 20],      // Varint overflow.
    ] {
        assert!(apply(PatchFormat::Bps, b"", &bps(b"", b"x", &actions)).is_err());
    }
    let mut actions = vec![0x82];
    integer(u64::MAX - 1, &mut actions);
    assert!(apply(PatchFormat::Bps, b"a", &bps(b"a", b"x", &actions)).is_err());
    // Metadata length must not consume the checksum footer.
    let patch = finish(header(b"BPS1", 0, 0), b"", b"");
    assert!(apply(PatchFormat::Bps, b"", &patch).is_err());
}

#[test]
fn malformed_ups_ranges_and_overflows() {
    for data in [vec![0x82, 1, 0], vec![0x80, 1], vec![0; 20], vec![0x82, 0]] {
        let mut patch = header(b"UPS1", 1, 1);
        patch.extend(data);
        assert!(apply(PatchFormat::Ups, b"a", &finish(patch, b"a", b"b")).is_err());
    }
    let mut overflow = header(b"UPS1", 1, 1);
    overflow.extend([0x80, 0]); // Cursor advances to one.
    integer(u64::MAX, &mut overflow);
    overflow.push(0);
    assert_eq!(
        apply(PatchFormat::Ups, b"a", &finish(overflow, b"a", b"b")),
        Err(PatchError::OffsetOverflow)
    );

    let mut patch = header(b"UPS1", 1, 1);
    integer(u64::MAX, &mut patch);
    patch.extend([0, 0x81, 0]);
    assert_eq!(
        apply(PatchFormat::Ups, b"a", &finish(patch, b"a", b"b")),
        Err(PatchError::InvalidData("UPS terminator range"))
    );
}

#[test]
fn output_limit_precedes_allocation() {
    for magic in [b"BPS1", b"UPS1"] {
        let patch = finish(header(magic, 0, MAX_OUTPUT_BYTES as u64 + 1), b"", b"");
        assert_eq!(
            apply(detect(magic).unwrap(), b"", &patch),
            Err(PatchError::OutputTooLarge)
        );
    }
    let base = vec![0; MAX_OUTPUT_BYTES + 1];
    assert_eq!(
        apply(PatchFormat::Ips, &base, b"PATCHEOF"),
        Err(PatchError::OutputTooLarge)
    );
}

#[test]
fn bounded_fuzz_style_roundtrips_and_mutations() {
    // Fixed seed and bounded synthetic inputs; no external property-test crate.
    let mut state = 0x1234_5678u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state.to_le_bytes()[0]
    };
    for n in 0..256 {
        let base: Vec<_> = (0..n % 97).map(|_| next()).collect();
        let result: Vec<_> = (0..n % 113).map(|_| next()).collect();
        let up = ups(&base, &result);
        assert_eq!(apply(PatchFormat::Ups, &base, &up).unwrap(), result);
        assert_eq!(apply(PatchFormat::Ups, &result, &up).unwrap(), base);
        let mut actions = Vec::new();
        if !result.is_empty() {
            action(1, result.len() as u64, &mut actions);
            actions.extend(&result);
        }
        let bp = bps(&base, &result, &actions);
        assert_eq!(apply(PatchFormat::Bps, &base, &bp).unwrap(), result);
        for mut patch in [up, bp, b"PATCH\0\0\0\0\x01xEOF".to_vec()] {
            for _ in 0..8 {
                let index = usize::from(next()) % patch.len();
                patch[index] ^= next();
                if matches!(detect(&patch), Some(PatchFormat::Bps | PatchFormat::Ups)) {
                    repair_crc(&mut patch, true);
                }
                // Any returned image still obeys the cap, and no input panics.
                if let Ok(output) = apply(detect(&patch).unwrap_or(PatchFormat::Ips), &base, &patch)
                {
                    assert!(output.len() <= MAX_OUTPUT_BYTES);
                }
            }
        }
    }
}
