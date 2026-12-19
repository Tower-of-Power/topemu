// SPDX-License-Identifier: MPL-2.0
//! Tests for per-region IPS, BPS and UPS patching of normalized Neo Geo
//! cartridges (F-NG-CHEATS, #954).
//!
//! Every archive and patch here is synthetic: no ROM, BIOS, dump or private
//! corpus path is used.

use sha1::{Digest as _, Sha1};
use sha2::Sha256;
use std::fmt::Write as _;
use top_content::neogeo::{
    Catalogue, Collection, Importer, LoadError, MemoryStore, PatchedImportError, PreparedImage,
    Region, RegionPatch, RegionPatchError, RegionPatchVerification, apply_cartridge_patches,
    apply_region_patch, apply_region_patches, kof98,
};
use top_content::patch::{HashSubject, PatchError, PatchFormat};

fn pattern(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| seed.wrapping_add(u8::try_from(i % 251).unwrap().wrapping_mul(7)))
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

fn sha1(bytes: &[u8]) -> [u8; 20] {
    Sha1::digest(bytes).into()
}

fn sha1_hex(bytes: &[u8]) -> String {
    hex(&sha1(bytes))
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn step(name: &str, data: &[u8], op: &str) -> String {
    format!(
        "L\t{}\t{}\t{:08x}\t{name}\t\t{op}",
        sha1_hex(data),
        data.len(),
        crc32fast::hash(data)
    )
}

fn ips_write(offset: usize, data: &[u8]) -> Vec<u8> {
    assert!(offset <= 0xff_ffff && offset != 0x45_4f46);
    assert!(!data.is_empty() && data.len() <= 0xffff);
    let mut out = Vec::with_capacity(5 + 3 + 2 + data.len() + 3);
    out.extend_from_slice(b"PATCH");
    let off = u32::try_from(offset).unwrap().to_be_bytes();
    out.extend_from_slice(&off[1..4]);
    out.extend_from_slice(&u16::try_from(data.len()).unwrap().to_be_bytes());
    out.extend_from_slice(data);
    out.extend_from_slice(b"EOF");
    out
}

fn varint(mut value: u64, out: &mut Vec<u8>) {
    loop {
        let digit = u8::try_from(value & 0x7f).unwrap();
        value >>= 7;
        if value == 0 {
            out.push(digit | 0x80);
            break;
        }
        out.push(digit);
        value -= 1;
    }
}

fn bps_target_replace(base: &[u8], result: &[u8]) -> Vec<u8> {
    let mut patch = b"BPS1".to_vec();
    varint(base.len() as u64, &mut patch);
    varint(result.len() as u64, &mut patch);
    varint(0, &mut patch); // metadata length
    varint(((result.len() as u64 - 1) << 2) | 1, &mut patch); // TargetRead
    patch.extend_from_slice(result);
    patch.extend_from_slice(&crc32fast::hash(base).to_le_bytes());
    patch.extend_from_slice(&crc32fast::hash(result).to_le_bytes());
    let patch_crc = crc32fast::hash(&patch);
    patch.extend_from_slice(&patch_crc.to_le_bytes());
    patch
}

fn ups_patch(base: &[u8], result: &[u8]) -> Vec<u8> {
    let mut patch = b"UPS1".to_vec();
    varint(base.len() as u64, &mut patch);
    varint(result.len() as u64, &mut patch);
    let mut cursor = 0usize;
    let mut previous = 0usize;
    let extent = base.len().max(result.len());
    while cursor < extent {
        let xor =
            |i: usize| base.get(i).copied().unwrap_or(0) ^ result.get(i).copied().unwrap_or(0);
        if xor(cursor) == 0 {
            cursor += 1;
            continue;
        }
        varint((cursor - previous) as u64, &mut patch);
        while cursor < extent && xor(cursor) != 0 {
            patch.push(xor(cursor));
            cursor += 1;
        }
        patch.push(0);
        cursor += 1;
        previous = cursor;
    }
    patch.extend_from_slice(&crc32fast::hash(base).to_le_bytes());
    patch.extend_from_slice(&crc32fast::hash(result).to_le_bytes());
    let patch_crc = crc32fast::hash(&patch);
    patch.extend_from_slice(&patch_crc.to_le_bytes());
    patch
}

fn synthetic_image(with_vb: bool) -> PreparedImage {
    let mut image = PreparedImage::new("synthetic-patch-v1", 0).unwrap();
    image.set_region(Region::P, pattern(1, 512)).unwrap();
    image.set_region(Region::S, pattern(2, 64)).unwrap();
    image.set_region(Region::M1, pattern(3, 16)).unwrap();
    image.set_region(Region::VA, pattern(4, 16)).unwrap();
    if with_vb {
        image.set_region(Region::VB, pattern(5, 8)).unwrap();
    }
    image.set_region(Region::C, pattern(6, 256)).unwrap();
    image
}

#[test]
fn ips_bps_and_ups_patches_apply_per_normalized_region_and_change_identity() {
    let image = synthetic_image(true);
    let base_id = image.manifest().digest();

    let p_ips = ips_write(4, &[0xaa, 0xbb]);
    let mut expected_p = image.region(Region::P).unwrap().to_vec();
    expected_p[4..6].copy_from_slice(&[0xaa, 0xbb]);

    let mut expected_s = image.region(Region::S).unwrap().to_vec();
    expected_s[32] ^= 0xff;
    let s_bps = bps_target_replace(image.region(Region::S).unwrap(), &expected_s);

    let mut expected_m1 = image.region(Region::M1).unwrap().to_vec();
    expected_m1[0] = 0x76; // HALT
    let m1_ups = ups_patch(image.region(Region::M1).unwrap(), &expected_m1);

    let patches = [
        RegionPatch {
            region: Region::P,
            format: PatchFormat::Ips,
            bytes: &p_ips,
            verification: Some(RegionPatchVerification {
                patch_sha1: sha1(&p_ips),
                base_sha1: sha1(image.region(Region::P).unwrap()),
                result_sha1: sha1(&expected_p),
            }),
        },
        RegionPatch {
            region: Region::S,
            format: PatchFormat::Bps,
            bytes: &s_bps,
            verification: Some(RegionPatchVerification {
                patch_sha1: sha1(&s_bps),
                base_sha1: sha1(image.region(Region::S).unwrap()),
                result_sha1: sha1(&expected_s),
            }),
        },
        RegionPatch {
            region: Region::M1,
            format: PatchFormat::Ups,
            bytes: &m1_ups,
            verification: None,
        },
    ];

    let patched = apply_region_patches(&image, &patches).unwrap();
    assert_ne!(patched.identity(), base_id);
    assert_eq!(patched.p(), expected_p.as_slice());
    assert_eq!(patched.s(), expected_s.as_slice());
    assert_eq!(patched.m1(), expected_m1.as_slice());
    // Untouched regions remain byte-identical.
    assert_eq!(patched.va(), image.region(Region::VA).unwrap());
    assert_eq!(patched.vb(), image.region(Region::VB));
    assert_eq!(patched.c(), image.region(Region::C).unwrap());
    // Applying an empty patch list preserves the original identity.
    let unpatched = apply_cartridge_patches(&patched, &[]).unwrap();
    assert_eq!(unpatched.identity(), patched.identity());
}

#[test]
fn region_patches_run_after_protection_transforms_and_before_cartridge_identity() {
    let raw_p = pattern(9, kof98::P_BYTES);
    let mut descrambled_p = raw_p.clone();
    kof98::descramble_p(&mut descrambled_p).unwrap();
    let s1 = pattern(3, 32);
    let m1 = pattern(4, 4);
    let v1 = pattern(5, 8);
    let c1 = pattern(6, 128);
    let c2 = pattern(7, 128);

    let p_len = kof98::P_BYTES;
    let lines = vec![
        format!(
            "R\tneogeo.kof98patchsyn.r1\tkof98patchsyn\t\t\trunnable\tstandard\t0\t\t\t{}\tkof98-overlay\t\tdraft",
            kof98::TRANSFORM_TOKEN
        ),
        format!("G\tP\t{p_len}\t{}", sha256_hex(&descrambled_p)),
        step("kof98-p.p1", &raw_p, &format!("Copy:0:{p_len}")),
        "G\tS\t32\t".to_owned(),
        step("s1.s1", &s1, "Copy:0:32"),
        "G\tM1\t4\t".to_owned(),
        step("m1.m1", &m1, "Copy:0:4"),
        "G\tVA\t8\t".to_owned(),
        step("v1.v1", &v1, "Copy:0:8"),
        "G\tC\t256\t".to_owned(),
        step("c1.c1", &c1, "Lane2:0:128"),
        step("c2.c2", &c2, "Lane2:1:128"),
    ];
    let catalogue = Catalogue::parse(&lines.join("\n")).unwrap();
    let archive = MemoryStore::new()
        .with("kof98-p.p1", &raw_p)
        .with("s1.s1", &s1)
        .with("m1.m1", &m1)
        .with("v1.v1", &v1)
        .with("c1.c1", &c1)
        .with("c2.c2", &c2);
    let collection = Collection::new("kof98patchsyn.zip", &archive);
    let importer = Importer::new(&catalogue).with_devices(&["kof98-overlay"]);

    // Patch offset $10_0000: kof98-p relocates raw $20_0000 down to $10_0000,
    // so patching BEFORE the transform would be overwritten by raw $20_0000.
    let marker = [0xca, 0xfe];
    let ips = ips_write(0x10_0000, &marker);
    let mut expected_p = descrambled_p.clone();
    expected_p[0x10_0000..0x10_0002].copy_from_slice(&marker);

    let mut wrong_order_p = raw_p.clone();
    wrong_order_p[0x10_0000..0x10_0002].copy_from_slice(&marker);
    kof98::descramble_p(&mut wrong_order_p).unwrap();

    let base_import = importer.import_set(None, &collection).unwrap();
    assert_eq!(base_import.cartridge.p(), descrambled_p.as_slice());

    let patched_import = importer
        .import_set_patched(
            None,
            &collection,
            &[RegionPatch {
                region: Region::P,
                format: PatchFormat::Ips,
                bytes: &ips,
                verification: Some(RegionPatchVerification {
                    patch_sha1: sha1(&ips),
                    base_sha1: sha1(&descrambled_p),
                    result_sha1: sha1(&expected_p),
                }),
            }],
        )
        .unwrap();

    assert_eq!(&patched_import.cartridge.p()[0x10_0000..0x10_0002], &marker);
    assert_eq!(patched_import.cartridge.p(), expected_p.as_slice());
    assert_ne!(patched_import.cartridge.p(), wrong_order_p.as_slice());
    assert_ne!(
        patched_import.cartridge.identity(),
        base_import.cartridge.identity()
    );

    // A patch verified against the pre-transform bytes fails base SHA-1 check.
    let err = importer
        .import_set_patched(
            None,
            &collection,
            &[RegionPatch {
                region: Region::P,
                format: PatchFormat::Ips,
                bytes: &ips,
                verification: Some(RegionPatchVerification {
                    patch_sha1: sha1(&ips),
                    base_sha1: sha1(&raw_p),
                    result_sha1: sha1(&expected_p),
                }),
            }],
        )
        .unwrap_err();
    assert!(matches!(
        err,
        PatchedImportError::Patch(RegionPatchError::Patch {
            region: Region::P,
            error: PatchError::Sha1Mismatch(HashSubject::Base),
        })
    ));
}

#[test]
fn region_patch_errors_refuse_placeholders_wrong_magic_missing_vb_and_bad_alignment() {
    let without_vb = synthetic_image(false);
    let base_p = without_vb.region(Region::P).unwrap();
    let ips = ips_write(0, &[0x99]);

    // All-zero placeholder hash is refused.
    let err = apply_region_patch(
        base_p,
        &RegionPatch {
            region: Region::P,
            format: PatchFormat::Ips,
            bytes: &ips,
            verification: Some(RegionPatchVerification {
                patch_sha1: [0; 20],
                base_sha1: sha1(base_p),
                result_sha1: sha1(base_p),
            }),
        },
    )
    .unwrap_err();
    assert!(matches!(err, RegionPatchError::PlaceholderHash(Region::P)));

    // Declared format disagreeing with magic is refused even with verification.
    let mut expected_p = base_p.to_vec();
    expected_p[0] = 0x99;
    let err = apply_region_patch(
        base_p,
        &RegionPatch {
            region: Region::P,
            format: PatchFormat::Bps,
            bytes: &ips,
            verification: Some(RegionPatchVerification {
                patch_sha1: sha1(&ips),
                base_sha1: sha1(base_p),
                result_sha1: sha1(&expected_p),
            }),
        },
    )
    .unwrap_err();
    assert!(matches!(
        err,
        RegionPatchError::Patch {
            region: Region::P,
            error: PatchError::WrongMagic,
        }
    ));

    // Patching absent optional VB fails explicitly without touching the source image.
    let before = without_vb.clone();
    let err = apply_region_patches(
        &without_vb,
        &[
            RegionPatch {
                region: Region::P,
                format: PatchFormat::Ips,
                bytes: &ips,
                verification: None,
            },
            RegionPatch {
                region: Region::VB,
                format: PatchFormat::Ips,
                bytes: &ips,
                verification: None,
            },
        ],
    )
    .unwrap_err();
    assert!(matches!(err, RegionPatchError::MissingRegion(Region::VB)));
    assert_eq!(without_vb, before);

    // Extending P to an odd length fails unit alignment in Cartridge::from_image.
    let odd_p_ips = ips_write(base_p.len(), &[0x42]);
    let err = apply_region_patches(
        &without_vb,
        &[RegionPatch {
            region: Region::P,
            format: PatchFormat::Ips,
            bytes: &odd_p_ips,
            verification: None,
        }],
    )
    .unwrap_err();
    assert!(matches!(
        err,
        RegionPatchError::Image(LoadError::BadRegionLength {
            region: Region::P,
            unit: 2,
            ..
        })
    ));
}
