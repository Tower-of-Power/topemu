// SPDX-License-Identifier: MPL-2.0
//! Integration tests for project-authored open DMG and MGB boot ROMs (`firmware/gb-boot`, `#793`).
//!
//! Assembles `dmg.asm` and `mgb.asm` with `firmware/gb-boot/build.sh` into a
//! temporary directory (or loads pre-built images from `TOP_OPEN_GB_DMG_BUILD`
//! / `TOP_OPEN_GB_MGB_BUILD`), verifies exact size/SHA-1/SHA-256 identity and
//! ADR-0005 claim ineligibility, and executes full cold-boot handover checks on
//! `System<Gb>` including malformed-header acceptance.

use std::{
    env,
    fmt::Write as _,
    fs,
    num::NonZeroU64,
    path::{Path, PathBuf},
    process::Command,
};

use sha1::{Digest, Sha1};
use sha2::Sha256;
use top_core::{
    Play, RunOutcome, System, Time,
    gb::{
        BootClass, BootError, BootRole, BootRom, BootSource, Gb, GbConfig, GbProfile,
        MONO_BOOT_LEN, OFFICIAL_CATALOG,
        boot::{OPEN_CATALOG, resolve_open},
        handover_state, resolve_official,
    },
};
use top_time::GbTimebase;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const FIELD: u64 = GbTimebase::FIELD;
const LINE: u64 = GbTimebase::LINE;
const M_CYCLE: u64 = 16;

/// Project-original hollow-circle mark glyph at tile `$19` (`$8190–$819F`).
const EXPECTED_MARK_TILE: [u8; 16] = [
    0x00, 0x00, 0x3c, 0x00, 0x42, 0x00, 0x5a, 0x00, 0x42, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// Expected R-BOOT/R-SYS handover window for the 20-VBlank open splash (in `DomainId::Gb` ticks).
const MIN_HANDOVER_TICKS: u64 = 1_350_000 * 4;
const MAX_HANDOVER_TICKS: u64 = 1_750_000 * 4;

fn firmware_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/gb-boot")
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn build_open_boot(role: &str) -> Vec<u8> {
    let env_key = match role {
        "dmg" => "TOP_OPEN_GB_DMG_BUILD",
        "mgb" => "TOP_OPEN_GB_MGB_BUILD",
        other => panic!("unexpected open boot role: {other}"),
    };
    if let Some(prebuilt) = env::var_os(env_key) {
        let bytes = fs::read(&prebuilt).unwrap_or_else(|err| {
            panic!("read {env_key} ({}): {err}", Path::new(&prebuilt).display())
        });
        assert_eq!(bytes.len(), MONO_BOOT_LEN);
        return bytes;
    }
    let dir = tempfile::tempdir().expect("create tempdir for open boot build");
    let out = dir.path().join(format!("{role}.bin"));
    let script = firmware_dir().join("build.sh");
    let status = Command::new("bash")
        .arg(&script)
        .arg(role)
        .arg(&out)
        .status()
        .unwrap_or_else(|err| panic!("run {}: {err}", script.display()));
    assert!(
        status.success(),
        "firmware/gb-boot/build.sh {role} failed with status {status}"
    );
    let bytes = fs::read(&out).expect("read assembled open boot image");
    assert_eq!(bytes.len(), MONO_BOOT_LEN);
    bytes
}

fn read_manifest(name: &str) -> Vec<(String, String)> {
    let path = firmware_dir().join(name);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("read manifest {}: {err}", path.display()));
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut parts = line.split_whitespace();
            let digest = parts.next().expect("manifest digest").to_owned();
            let file = parts.next().expect("manifest filename").to_owned();
            assert!(parts.next().is_none(), "unexpected trailing manifest token");
            (digest, file)
        })
        .collect()
}

fn synthetic_logo() -> [u8; 48] {
    let mut logo = [0u8; 48];
    for (i, slot) in logo.iter_mut().enumerate() {
        let idx = u8::try_from(i).expect("logo index fits u8");
        *slot = idx.wrapping_mul(7).wrapping_add(3);
    }
    logo
}

fn expand_logo_2x(logo: &[u8; 48]) -> [u8; 384] {
    let mut out = [0u8; 384];
    for (i, &byte) in logo.iter().enumerate() {
        for (nibble_idx, shift) in [4u8, 0u8].into_iter().enumerate() {
            let nibble = (byte >> shift) & 0x0f;
            let mut row = 0u8;
            for bit in 0..4u8 {
                row <<= 2;
                if ((nibble >> (3 - bit)) & 1) != 0 {
                    row |= 0x03;
                }
            }
            let base = i * 8 + nibble_idx * 4;
            out[base] = row;
            out[base + 1] = 0x00;
            out[base + 2] = row;
            out[base + 3] = 0x00;
        }
    }
    out
}

fn compute_header_checksum(rom: &[u8]) -> u8 {
    let mut sum = 0u8;
    for &byte in &rom[0x0134..=0x014c] {
        sum = sum.wrapping_sub(byte).wrapping_sub(1);
    }
    sum
}

/// Build a 32 KiB synthetic ROM-only cartridge with zero copyrighted bytes.
/// Places a sentinel `$AA` at `$0000` (hidden until `$FF50` unmaps the overlay)
/// and installs `cart_code` at `$0100` (or `$0150` via `jp $0150`).
fn make_cart(
    logo: &[u8; 48],
    title_seed: u8,
    checksum_override: Option<u8>,
    cart_code: &[u8],
) -> Box<[u8]> {
    let mut rom = vec![0x00_u8; 0x8000];
    rom[0x0000] = 0xaa;
    rom[0x0104..0x0134].copy_from_slice(logo);
    rom[0x0134] = title_seed;
    rom[0x0147] = 0x00; // ROM-only
    rom[0x0148] = 0x00; // 32 KiB
    rom[0x0149] = 0x00; // no RAM
    rom[0x014d] = checksum_override.unwrap_or_else(|| compute_header_checksum(&rom));
    if !cart_code.is_empty() {
        if cart_code.len() <= 4 {
            rom[0x0100..0x0100 + cart_code.len()].copy_from_slice(cart_code);
        } else {
            rom[0x0100] = 0xc3; // jp $0150
            rom[0x0101] = 0x50;
            rom[0x0102] = 0x01;
            rom[0x0150..0x0150 + cart_code.len()].copy_from_slice(cart_code);
        }
    }
    rom.into_boxed_slice()
}

/// Cartridge payload that attempts to remap `$FF50` (must stay disabled),
/// writes `$5A` to WRAM `$C000`, and spins forever.
const POST_HANDOVER_CART_CODE: &[u8] = &[
    0xaf, // xor a
    0xe0, 0x50, // ldh [$ff50], a (must NOT re-enable boot overlay)
    0x3e, 0x5a, // ld a, $5a
    0xea, 0x00, 0xc0, // ld [$c000], a
    0x18, 0xfe, // jr -2
];

fn run_to_handover(sys: &mut System<Gb>) -> u64 {
    let mut work = sys.slot();
    let mut prev = sys.slot();
    let mut tick = 0u64;
    let max_ticks = 30 * FIELD;
    for step in [FIELD, LINE, M_CYCLE] {
        while sys.gb_board().boot_overlay && tick < max_ticks {
            sys.save(&mut prev).expect("save checkpoint");
            let next = tick + step;
            assert_eq!(
                sys.run_until(&mut Play, Time::gb(next), &mut work),
                RunOutcome::Reached(Time::gb(next))
            );
            if !sys.gb_board().boot_overlay {
                if step == M_CYCLE {
                    return next;
                }
                sys.load(&mut prev).expect("restore checkpoint");
                break;
            }
            tick = next;
        }
    }
    panic!("open boot ROM did not unmap within {max_ticks} ticks");
}

fn assert_vram_footprint(sys: &System<Gb>, logo: &[u8; 48]) {
    let vram = sys.gb_vram();
    assert_eq!(vram.len(), 0x2000);
    assert_eq!(
        &vram[0x0000..0x0010],
        [0u8; 16].as_slice(),
        "tile 0 must be blank"
    );
    let expanded = expand_logo_2x(logo);
    assert_eq!(
        &vram[0x0010..0x0190],
        expanded.as_slice(),
        "expanded cartridge header logo mismatch at $8010-$818F"
    );
    assert_eq!(
        &vram[0x0190..0x01a0],
        EXPECTED_MARK_TILE.as_slice(),
        "project-original mark tile mismatch at $8190-$819F"
    );
    assert!(
        vram[0x01a0..0x1904].iter().all(|&b| b == 0),
        "unexpected non-zero VRAM before tilemap row 8"
    );
    let expected_row0: [u8; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let expected_row1: [u8; 12] = [13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24];
    assert_eq!(&vram[0x1904..0x1910], expected_row0.as_slice());
    assert_eq!(vram[0x1910], 0x19);
    assert!(vram[0x1911..0x1924].iter().all(|&b| b == 0));
    assert_eq!(&vram[0x1924..0x1930], expected_row1.as_slice());
    assert!(vram[0x1930..].iter().all(|&b| b == 0));
}

fn assert_handover_state(
    sys: &System<Gb>,
    profile: GbProfile,
    logo: &[u8; 48],
    header_checksum: u8,
) {
    let expected = handover_state(profile, header_checksum);

    assert!(!sys.gb_board().boot_overlay);
    assert_eq!(sys.gb_peek(0xff50), 0xff);
    assert_eq!(sys.gb_peek(0x0000), 0xaa);
    assert!(!sys.gb_ime());
    assert_eq!(sys.gb_registers(), expected.registers);

    // Timer, serial, joypad, IRQ.
    assert_eq!(sys.gb_peek(0xff00), 0xcf);
    assert_eq!(sys.gb_peek(0xff01), 0x00);
    assert_eq!(sys.gb_peek(0xff02), 0x7e);
    let div = sys.gb_timer().div_counter;
    assert_ne!(div, 0);
    assert_eq!(sys.gb_peek(0xff04), div.to_be_bytes()[0]);
    assert_eq!(sys.gb_peek(0xff05), 0x00);
    assert_eq!(sys.gb_peek(0xff06), 0x00);
    assert_eq!(sys.gb_peek(0xff07), 0xf8);
    assert_eq!(sys.gb_peek(0xff0f), 0xe1);
    assert_eq!(sys.gb_peek(0xffff), 0x00);

    // PPU registers at line-153 handover window.
    assert_eq!(sys.gb_peek(0xff40), 0x91);
    assert_eq!(sys.gb_peek(0xff41), 0x85);
    assert_eq!(sys.gb_peek(0xff42), 0x00);
    assert_eq!(sys.gb_peek(0xff43), 0x00);
    assert_eq!(sys.gb_peek(0xff44), 0x00);
    assert_eq!(sys.gb_peek(0xff45), 0x00);
    assert_eq!(sys.gb_peek(0xff46), 0xff);
    assert_eq!(sys.gb_peek(0xff47), 0xfc);
    assert_eq!(sys.gb_peek(0xff48), 0xff);
    assert_eq!(sys.gb_peek(0xff49), 0xff);
    assert_eq!(sys.gb_peek(0xff4a), 0x00);
    assert_eq!(sys.gb_peek(0xff4b), 0x00);

    // APU registers $FF10-$FF25 match R-BOOT/R-SYS exactly; NR52 bit 0 is
    // 1 under full APU (#788) and 0 under CORE1's provisional APU latch.
    for (offset, &expected_reg) in expected.apu_regs[..22].iter().enumerate() {
        let addr = 0xff10 + u16::try_from(offset).expect("APU offset fits u16");
        assert_eq!(
            sys.gb_peek(addr),
            expected_reg,
            "APU register ${addr:04X} mismatch"
        );
    }
    assert_eq!(sys.gb_peek(0xff26) & 0xfe, 0xf0);

    assert_vram_footprint(sys, logo);
}

fn boot_and_verify(
    profile: GbProfile,
    boot_bytes: &[u8],
    logo: &[u8; 48],
    title_seed: u8,
    checksum_override: Option<u8>,
) -> (u64, u16) {
    let rom = make_cart(logo, title_seed, checksum_override, POST_HANDOVER_CART_CODE);
    let hdr_chk = rom[0x014d];
    let mut sys = System::<Gb>::gb_power_on(
        GbConfig {
            profile,
            seed: 0x546f_7765_724f_6650,
            boot: BootSource::Open(boot_bytes.to_vec().into_boxed_slice()),
        },
        rom,
        None,
        INSTANCE,
    )
    .expect("power on with verified open boot ROM");

    // Before handover: boot overlay active, $0000 is `ld sp, $fffe` ($31), $014D is live cart.
    assert!(sys.gb_board().boot_overlay);
    assert_eq!(sys.gb_peek(0x0000), 0x31);
    assert_eq!(sys.gb_peek(0x014d), hdr_chk);
    assert_eq!(sys.gb_peek(0xff50), 0xfe);

    let handover_at = run_to_handover(&mut sys);
    assert!(
        (MIN_HANDOVER_TICKS..=MAX_HANDOVER_TICKS).contains(&handover_at),
        "unexpected open boot handover duration: {handover_at} ticks"
    );
    let div_at_cut = sys.gb_timer().div_counter;
    assert_handover_state(&sys, profile, logo, hdr_chk);

    // Let cartridge code execute past handover: overlay stays permanently disabled
    // and WRAM $C000 receives sentinel $5A from cartridge code.
    let mut slot = sys.slot();
    let after = Time::gb(handover_at + 32 * M_CYCLE);
    assert_eq!(
        sys.run_until(&mut Play, after, &mut slot),
        RunOutcome::Reached(after)
    );
    assert!(!sys.gb_board().boot_overlay);
    assert_eq!(sys.gb_peek(0xff50), 0xff);
    assert_eq!(sys.gb_wram()[0], 0x5a);

    (handover_at, div_at_cut)
}

#[test]
fn open_boot_builds_reproducibly_and_matches_manifests_and_catalog() {
    let dmg_a = build_open_boot("dmg");
    let dmg_b = build_open_boot("dmg");
    let mgb_a = build_open_boot("mgb");
    let mgb_b = build_open_boot("mgb");

    assert_eq!(dmg_a, dmg_b, "gb-dmg build must be byte-reproducible");
    assert_eq!(mgb_a, mgb_b, "gb-mgb build must be byte-reproducible");
    assert_ne!(dmg_a, mgb_a, "gb-dmg and gb-mgb must be distinct images");
    assert_eq!(&dmg_a[0xfe..0x100], [0xe0, 0x50].as_slice());
    assert_eq!(&mgb_a[0xfe..0x100], [0xe0, 0x50].as_slice());

    let sha1_manifest = read_manifest("sha1");
    let sha256_manifest = read_manifest("sha256");
    assert_eq!(sha1_manifest.len(), 2);
    assert_eq!(sha256_manifest.len(), 2);

    for (idx, (role, profile, filename, bytes)) in [
        (BootRole::Dmg, GbProfile::DmgB, "dmg.bin", dmg_a.as_slice()),
        (BootRole::Mgb, GbProfile::Mgb, "mgb.bin", mgb_a.as_slice()),
    ]
    .into_iter()
    .enumerate()
    {
        let sha1: [u8; 20] = Sha1::digest(bytes).into();
        let sha256: [u8; 32] = Sha256::digest(bytes).into();
        assert_eq!(sha1_manifest[idx], (hex_encode(&sha1), filename.to_owned()));
        assert_eq!(
            sha256_manifest[idx],
            (hex_encode(&sha256), filename.to_owned())
        );

        let entry = resolve_open(role, bytes).expect("open boot image must validate");
        assert_eq!(entry, OPEN_CATALOG[idx]);
        assert!(!entry.claim_eligible);
        assert_eq!(entry.sha1, sha1);
        assert_eq!(entry.sha256, sha256);

        // Distinct from every official image; official resolver must refuse open images.
        assert!(
            OFFICIAL_CATALOG
                .iter()
                .all(|official| official.sha1 != sha1)
        );
        assert_eq!(
            resolve_official(role, bytes),
            Err(BootError::UnknownDigest(sha1))
        );

        let resolved =
            BootRom::resolve(profile, BootSource::Open(bytes.to_vec().into_boxed_slice()))
                .expect("BootRom::resolve accepts verified open image");
        assert_eq!(resolved.role, role);
        assert_eq!(resolved.class, BootClass::Open);
        assert!(!resolved.claim_eligible());
        assert!(resolved.has_rom());
    }

    // Cross-role, wrong-size, and unknown-digest rejection.
    assert_eq!(
        resolve_open(BootRole::Dmg, &mgb_a),
        Err(BootError::WrongRole {
            expected: BootRole::Dmg,
            found: BootRole::Mgb,
        })
    );
    assert_eq!(
        resolve_open(BootRole::Mgb, &dmg_a),
        Err(BootError::WrongRole {
            expected: BootRole::Mgb,
            found: BootRole::Dmg,
        })
    );
    assert_eq!(
        resolve_open(BootRole::Dmg, &[0u8; 128]),
        Err(BootError::WrongLength {
            expected: MONO_BOOT_LEN,
            found: 128,
        })
    );
    assert!(matches!(
        resolve_open(BootRole::Dmg, &[0u8; MONO_BOOT_LEN]),
        Err(BootError::UnknownDigest(_))
    ));
}

#[test]
fn open_dmg_and_mgb_handover_zero_and_nonzero_checksum() {
    let dmg_boot = build_open_boot("dmg");
    let mgb_boot = build_open_boot("mgb");
    let logo = synthetic_logo();

    // Choose title_seed values so one valid header checksum is nonzero and one is exact $00.
    // sum($0134..=$014C) with only $0134 = title_seed:
    // checksum = 0u8.wrapping_sub(title_seed).wrapping_sub(25) -> 0 when title_seed = 231 ($E7).
    let (dmg_nz_at, dmg_nz_div) = boot_and_verify(GbProfile::DmgB, &dmg_boot, &logo, 0x41, None);
    let (dmg_z_at, dmg_z_div) = boot_and_verify(GbProfile::DmgB, &dmg_boot, &logo, 0xe7, None);
    let (mgb_nz_at, mgb_nz_div) = boot_and_verify(GbProfile::Mgb, &mgb_boot, &logo, 0x41, None);
    let (mgb_z_at, mgb_z_div) = boot_and_verify(GbProfile::Mgb, &mgb_boot, &logo, 0xe7, None);

    // Constant-time timing across DMG, MGB, zero checksum, and nonzero checksum.
    assert_eq!(dmg_nz_at, dmg_z_at);
    assert_eq!(dmg_nz_at, mgb_nz_at);
    assert_eq!(dmg_nz_at, mgb_z_at);
    assert_eq!(dmg_nz_div, dmg_z_div);
    assert_eq!(dmg_nz_div, mgb_nz_div);
    assert_eq!(dmg_nz_div, mgb_z_div);
}

#[test]
fn open_dmg_and_mgb_accept_malformed_headers_without_lockup() {
    let dmg_boot = build_open_boot("dmg");
    let mgb_boot = build_open_boot("mgb");
    let good_logo = synthetic_logo();
    let zero_logo = [0x00_u8; 48];
    let ones_logo = [0xff_u8; 48];

    // Establish baseline elapsed ticks and DIV for constant-time comparison.
    let (base_at, base_div) = boot_and_verify(GbProfile::DmgB, &dmg_boot, &good_logo, 0x41, None);

    for (profile, boot) in [
        (GbProfile::DmgB, dmg_boot.as_slice()),
        (GbProfile::Mgb, mgb_boot.as_slice()),
    ] {
        // 1. Malformed logo only (all $00 and all $FF), valid header checksum.
        let (at_zero_logo, div_zero_logo) = boot_and_verify(profile, boot, &zero_logo, 0x41, None);
        let (at_ones_logo, div_ones_logo) = boot_and_verify(profile, boot, &ones_logo, 0x41, None);
        assert_eq!((at_zero_logo, div_zero_logo), (base_at, base_div));
        assert_eq!((at_ones_logo, div_ones_logo), (base_at, base_div));

        // 2. Malformed $014D checksum only (both nonzero wrong byte and $00 wrong byte).
        let (at_bad_nz, div_bad_nz) = boot_and_verify(profile, boot, &good_logo, 0x41, Some(0x99));
        let (at_bad_z, div_bad_z) = boot_and_verify(profile, boot, &good_logo, 0x41, Some(0x00));
        assert_eq!((at_bad_nz, div_bad_nz), (base_at, base_div));
        assert_eq!((at_bad_z, div_bad_z), (base_at, base_div));

        // 3. Both malformed logo AND malformed $014D checksum together.
        let (at_both, div_both) = boot_and_verify(profile, boot, &ones_logo, 0x41, Some(0x55));
        assert_eq!((at_both, div_both), (base_at, base_div));
    }
}
