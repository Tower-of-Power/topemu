// SPDX-License-Identifier: MPL-2.0
use std::{fs, sync::Arc};

use tempfile::TempDir;

use super::*;
use crate::pce;

type Files<'a> = &'a [(&'a str, &'a [u8])];

fn hex(bytes: &[u8]) -> String {
    Hex(&sha1(bytes)).to_string()
}

/// A pack for `base` whose manifest ends with `overlay`.
fn pack(base: &[u8], overlay: &str, files: Files<'_>) -> (TempDir, Pack) {
    let dir = tempfile::tempdir().unwrap();
    let manifest = format!(
        "format = 1\nkind = \"overlay\"\n[pack]\nid = \"test\"\nname = \"Test\"\nversion = \"1\"\n\
         [[game]]\ntitle = \"Base\"\nrom-sha1 = \"{}\"\n{overlay}",
        hex(base)
    );
    fs::write(dir.path().join("pack.toml"), manifest).unwrap();
    for (name, bytes) in files {
        fs::write(dir.path().join(name), bytes).unwrap();
    }
    let pack = Pack::open(dir.path()).unwrap_or_else(|errors| panic!("{errors:?}"));
    (dir, pack)
}

/// A `bytes` overlay of ranges in manifest order.
fn bytes(keys: &str, ranges: &[(u64, &str)]) -> String {
    use fmt::Write as _;
    let mut text = format!("[overlay]\nform = \"bytes\"\n{keys}");
    for (at, file) in ranges {
        write!(text, "[[bytes]]\nat = {at}\nfile = \"{file}\"\n").unwrap();
    }
    text
}

fn run(base: &[u8], overlay: &str, files: Files<'_>) -> Result<Vec<u8>, OverlayProblem> {
    let (_dir, mut pack) = pack(base, overlay, files);
    apply(&mut pack, base, Family::MegaDrive).map_err(|error| error.problem)
}

fn image() -> Vec<u8> {
    (0..32).collect()
}

/// A size or an operand below 128, as BPS and UPS write it.
fn small(value: usize) -> u8 {
    u8::try_from(value).unwrap() | 0x80
}

fn checked(mut patch: Vec<u8>, base: &[u8], result: &[u8]) -> Vec<u8> {
    patch.extend(crc32fast::hash(base).to_le_bytes());
    patch.extend(crc32fast::hash(result).to_le_bytes());
    patch.extend(crc32fast::hash(&patch).to_le_bytes());
    patch
}

#[test]
fn rom_overlay_bytes_and_the_ips_of_the_same_change_agree() {
    let base = image();
    let ips = b"PATCH\0\0\x04\0\x03abc\0\0\x05\0\x01Z\0\0\x24\0\x02\x01\x02EOF";
    let from_patch = run(
        &base,
        "[overlay]\nform = \"patch\"\npatch = \"a.ips\"\n",
        &[("a.ips", ips)],
    )
    .unwrap();
    let ranges = bytes("grow = true\n", &[(4, "a"), (5, "b"), (0x24, "c")]);
    let files: Files<'_> = &[("a", b"abc"), ("b", b"Z"), ("c", &[1, 2])];
    assert_eq!(run(&base, &ranges, files).unwrap(), from_patch);
    // Later ranges win, and the gap is zeros.
    assert_eq!(from_patch[4..7], *b"aZc");
    assert_eq!(from_patch[0x1f..], [0x1f, 0, 0, 0, 0, 1, 2]);
}

#[test]
fn rom_overlay_grows_only_when_asked() {
    let base = image();
    let files: Files<'_> = &[("a", b"abcd")];
    assert_eq!(
        run(&base, &bytes("", &[(28, "a")]), files).unwrap().len(),
        32
    );
    let problem = run(&base, &bytes("", &[(29, "a")]), files).unwrap_err();
    assert_eq!(
        problem,
        OverlayProblem::PastEnd {
            path: "a".into(),
            line: 12,
            end: 33,
            length: 32
        }
    );
    // The end is the one the ranges before it left.
    let both = bytes("grow = true\n", &[(40, "a"), (36, "a")]);
    let result = run(&base, &both, files).unwrap();
    assert_eq!(result[32..], *b"\0\0\0\0abcdabcd");
}

#[test]
fn rom_overlay_keeps_the_size_limit_of_patches() {
    let limit = patch::MAX_OUTPUT_BYTES as u64;
    let max = i64::MAX.unsigned_abs();
    for at in [limit, max] {
        let overlay = bytes("grow = true\n", &[(at, "a")]);
        assert_eq!(
            run(&image(), &overlay, &[("a", b"a")]),
            Err(OverlayProblem::Size(PatchError::OutputTooLarge))
        );
    }
}

fn mega_drive() -> Vec<u8> {
    let mut image: Vec<u8> = (0..0x400_u32)
        .map(|at| (at * 7 + (at >> 8)).to_le_bytes()[0])
        .collect();
    image[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    image
}

#[test]
fn rom_overlay_fixes_the_mega_drive_checksum_after_the_ranges() {
    let base = mega_drive();
    // The second range is where the checksum goes: the calculation wins.
    let overlay = bytes("md-checksum = \"fix\"\n", &[(0x210, "a"), (0x18e, "b")]);
    let files: Files<'_> = &[("a", &[0xde, 0xad, 0xbe, 0xef]), ("b", &[0, 0])];
    let result = run(&base, &overlay, files).unwrap();
    // `testroms/fix_checksum.py` wrote these two bytes on the same image.
    assert_eq!(result[0x18e..0x190], [0xaa, 0x1c]);
    let mut expected = base;
    expected[0x210..0x214].copy_from_slice(&[0xde, 0xad, 0xbe, 0xef]);
    expected[0x18e..0x190].copy_from_slice(&[0xaa, 0x1c]);
    assert_eq!(result, expected);
}

#[test]
fn rom_overlay_refuses_a_checksum_without_a_mega_drive_header() {
    let base = mega_drive();
    let overlay = bytes("md-checksum = \"fix\"\ngrow = true\n", &[(0x210, "a")]);
    for family in [Family::S32x, Family::MasterSystem] {
        let (_dir, mut pack) = pack(&base, &overlay, &[("a", b"a")]);
        assert_eq!(
            apply(&mut pack, &base, family).unwrap_err().problem,
            OverlayProblem::NotMegaDrive(family)
        );
    }
    let odd = bytes("md-checksum = \"fix\"\ngrow = true\n", &[(0x400, "a")]);
    assert_eq!(
        run(&base, &odd, &[("a", b"a")]),
        Err(OverlayProblem::NoChecksum { length: 0x401 })
    );
    let short = bytes("md-checksum = \"fix\"\n", &[(0, "a")]);
    assert_eq!(
        run(&image(), &short, &[("a", b"a")]),
        Err(OverlayProblem::NoChecksum { length: 32 })
    );
    let mut swapped = base;
    for word in swapped.as_chunks_mut::<2>().0 {
        word.swap(0, 1);
    }
    assert_eq!(
        run(&swapped, &overlay, &[("a", b"a")]),
        Err(OverlayProblem::NotBusOrder)
    );
}

#[test]
fn rom_overlay_refuses_another_rom_and_another_result() {
    let base = image();
    let files: Files<'_> = &[("a", b"abcd")];
    let (_dir, mut other) = pack(&base, &bytes("", &[(0, "a")]), files);
    let mut wrong = base.clone();
    wrong[0] ^= 1;
    let error = apply(&mut other, &wrong, Family::MegaDrive).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "Test: this overlay is for another ROM. Yours is `{}`. It lists: `{}` (Base).",
            hex(&wrong),
            hex(&base)
        )
    );

    let mut result = base.clone();
    result[..4].copy_from_slice(b"abcd");
    let requiring = |sha1: &str| bytes(&format!("result = \"{sha1}\"\n"), &[(0, "a")]);
    assert_eq!(
        run(&base, &requiring(&hex(&result)), files),
        Ok(result.clone())
    );
    assert_eq!(
        run(&base, &requiring(&hex(&base)), files),
        Err(OverlayProblem::OtherResult {
            found: sha1(&result),
            expected: sha1(&base)
        })
    );
}

#[test]
fn rom_overlay_applies_wrapped_bps_ups_and_xdelta_patches() {
    let base = image();
    let mut result = base.clone();
    result[4..6].copy_from_slice(b"XY");
    let size = small(base.len());

    // No metadata, then one action that reads the whole target.
    let mut bps = b"BPS1".to_vec();
    bps.extend([size, size, 0x80, small(((base.len() - 1) << 2) | 1)]);
    bps.extend(&result);
    let bps = checked(bps, &base, &result);

    let mut ups = b"UPS1".to_vec();
    ups.extend([size, size, small(4), 4 ^ b'X', 5 ^ b'Y', 0]);
    let ups = checked(ups, &base, &result);

    // One window over the whole base: copy 4 bytes, add 2, copy 26 from 6.
    let mut xdelta = b"\xd6\xc3\xc4\0\0".to_vec();
    xdelta.extend([1, 32, 0, 13, 32, 0, 2, 4, 2]);
    xdelta.extend([b'X', b'Y', 20, 3, 19, 26, 0, 6]);

    let overlay = "[overlay]\nform = \"patch\"\npatch = \"a.patch\"\n";
    for patch in [&bps, &ups, &xdelta] {
        assert_eq!(run(&base, overlay, &[("a.patch", patch)]).unwrap(), result);
    }
    assert_eq!(
        run(&base, overlay, &[("a.patch", b"text")]),
        Err(OverlayProblem::Patch {
            path: "a.patch".into(),
            error: PatchError::UnknownFormat
        })
    );
}

#[test]
fn rom_overlay_chain_checks_the_image_beneath_each_link() {
    let base = image();
    let files: Files<'_> = &[("a", b"abcd")];
    let first = run(&base, &bytes("", &[(0, "a")]), files).unwrap();
    let second = bytes("", &[(8, "a")]);
    let (_one, mut above) = pack(&first, &second, files);
    let result = apply(&mut above, &first, Family::MegaDrive).unwrap();
    assert_eq!(result[..12], *b"abcd\x04\x05\x06\x07abcd");
    // The same link on the base of the chain is on the wrong ROM.
    assert!(matches!(
        apply(&mut above, &base, Family::MegaDrive)
            .unwrap_err()
            .problem,
        OverlayProblem::OtherRom { .. }
    ));
}

#[test]
fn rom_overlay_refuses_the_forms_of_a_disc() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = format!(
        "format = 1\nkind = \"overlay\"\n[pack]\nid = \"test\"\nname = \"Test\"\nversion = \"1\"\n\
         [[game]]\ndisc = \"{}\"\n[overlay]\nform = \"sectors\"\n[[sectors]]\nlba = 0\n\
         mode = \"raw\"\nfile = \"a\"\n",
        "0".repeat(64)
    );
    fs::write(dir.path().join("pack.toml"), manifest).unwrap();
    fs::write(dir.path().join("a"), b"a").unwrap();
    let mut pack = Pack::open(dir.path()).unwrap();
    assert_eq!(
        apply(&mut pack, &image(), Family::MegaDrive)
            .unwrap_err()
            .problem,
        OverlayProblem::NeedsDisc
    );
}

#[test]
fn rom_overlay_base_of_a_pc_engine_card_has_no_copier_header() {
    let mut card = vec![1; 0x8000];
    card[0x1ffe..0x2000].copy_from_slice(&[0x00, 0xe0]);
    let mut dump = vec![0; 512];
    dump.extend(&card);
    let dump = Arc::new(dump);
    let options = pce::Options::default();

    let base = patch::base_image(Arc::clone(&dump), Family::PcEngine, options).unwrap();
    assert_eq!(*base.bytes, card);
    assert_eq!(base.card.unwrap().encoding, Some(pce::Encoding::CpuOrder));

    // Every other system hashes the file as it is.
    let base = patch::base_image(Arc::clone(&dump), Family::Snes, options).unwrap();
    assert!(Arc::ptr_eq(&base.bytes, &dump));
    assert!(base.card.is_none());
}
