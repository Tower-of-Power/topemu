// SPDX-License-Identifier: MPL-2.0
//! Integration tests for project-authored open Game Boy boot ROMs
//! (`firmware/gb-boot`: `#793` DMG/MGB and `#804` CGB/AGB).
//!
//! Assembles `dmg.asm`, `mgb.asm`, `cgb.asm`, and `agb.asm` with
//! `firmware/gb-boot/build.sh` into a temporary directory (or loads pre-built
//! images from `TOP_OPEN_GB_{DMG,MGB,CGB,AGB}_BUILD`), verifies exact size,
//! SHA-1/SHA-256 identity, and ADR-0005 claim ineligibility, and executes full
//! cold-boot handover and DMG colourisation checks on `System<Gb>`.

use std::{
    collections::BTreeMap,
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
        BootClass, BootError, BootRole, BootRom, BootSource, COLOR_BOOT_LEN, Gb, GbConfig, GbInput,
        GbProfile, MONO_BOOT_LEN, OFFICIAL_CATALOG,
        boot::{OPEN_CATALOG, resolve_open},
        gb_buttons, handover_state, resolve_official,
    },
};
use top_time::GbTimebase;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const FIELD: u64 = GbTimebase::FIELD;
const LINE: u64 = GbTimebase::LINE;
const M_CYCLE: u64 = 16;
const TEST_SEED: u64 = 0x546f_7765_724f_6650;

/// Project-original hollow-circle mark glyph at tile `$19` (`$8190–$819F`).
const EXPECTED_MARK_TILE: [u8; 16] = [
    0x00, 0x00, 0x3c, 0x00, 0x42, 0x00, 0x5a, 0x00, 0x42, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// Expected R-BOOT/R-SYS handover window for the 20-VBlank DMG/MGB open splash.
const MIN_HANDOVER_TICKS: u64 = 1_350_000 * 4;
const MAX_HANDOVER_TICKS: u64 = 1_750_000 * 4;

/// Expected handover window for the CGB/AGB open splash (nominal 19 VBlanks up to holdoff).
const MIN_COLOR_HANDOVER_TICKS: u64 = 1_200_000 * 4;
const MAX_COLOR_HANDOVER_TICKS: u64 = 3_200_000 * 4;

/// Resolved RGB555 `(BG0, OBJ0, OBJ1)` compatibility palette triplet.
type PaletteTriplet = ([u16; 4], [u16; 4], [u16; 4]);

/// Parsed colourisation fact tables from `firmware/gb-boot/README.md`.
struct ColorFactTables {
    configs: BTreeMap<String, PaletteTriplet>,
    auto: Vec<(u8, String)>,
    collisions: Vec<(u8, u8, String)>,
    manual: Vec<(u8, PaletteTriplet)>,
}

/// Parameters for building a synthetic CGB/DMG test cartridge header.
#[derive(Clone, Copy)]
struct ColorCartSpec {
    logo: [u8; 48],
    title: [u8; 16],
    cgb_flag: u8,
    old_licensee: u8,
    new_licensee: [u8; 2],
    checksum_override: Option<u8>,
}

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
    let (env_key, expected_len) = match role {
        "dmg" => ("TOP_OPEN_GB_DMG_BUILD", MONO_BOOT_LEN),
        "mgb" => ("TOP_OPEN_GB_MGB_BUILD", MONO_BOOT_LEN),
        "cgb" => ("TOP_OPEN_GB_CGB_BUILD", COLOR_BOOT_LEN),
        "agb" => ("TOP_OPEN_GB_AGB_BUILD", COLOR_BOOT_LEN),
        other => panic!("unexpected open boot role: {other}"),
    };
    if let Some(prebuilt) = env::var_os(env_key) {
        let bytes = fs::read(&prebuilt).unwrap_or_else(|err| {
            panic!("read {env_key} ({}): {err}", Path::new(&prebuilt).display())
        });
        assert_eq!(bytes.len(), expected_len);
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
    assert_eq!(bytes.len(), expected_len);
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
    let mut title = [0u8; 16];
    title[0] = title_seed;
    make_color_cart(
        &ColorCartSpec {
            logo: *logo,
            title,
            cgb_flag: 0x00,
            old_licensee: 0x00,
            new_licensee: [0x00, 0x00],
            checksum_override,
        },
        cart_code,
    )
}

fn make_color_cart(spec: &ColorCartSpec, cart_code: &[u8]) -> Box<[u8]> {
    let mut rom = vec![0x00_u8; 0x8000];
    rom[0x0000] = 0xaa;
    rom[0x0104..0x0134].copy_from_slice(&spec.logo);
    rom[0x0134..0x0144].copy_from_slice(&spec.title);
    rom[0x0143] = spec.cgb_flag;
    rom[0x0144..0x0146].copy_from_slice(&spec.new_licensee);
    rom[0x0147] = 0x00; // ROM-only
    rom[0x0148] = 0x00; // 32 KiB
    rom[0x0149] = 0x00; // no RAM
    rom[0x014b] = spec.old_licensee;
    rom[0x014d] = spec
        .checksum_override
        .unwrap_or_else(|| compute_header_checksum(&rom));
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

/// Build a 16-byte title (`$0134–$0143`) whose modulo-256 sum equals `target_sum`
/// with `$0137 = char4` and `$0143 = cgb_flag`.
fn title_for_sum(target_sum: u8, char4: u8, cgb_flag: u8) -> [u8; 16] {
    let mut title = [0u8; 16];
    title[3] = char4;
    title[15] = cgb_flag;
    title[0] = target_sum.wrapping_sub(char4).wrapping_sub(cgb_flag);
    title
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
    let max_ticks = 40 * FIELD;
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

fn assert_color_vram_and_ram_footprint(sys: &System<Gb>, logo: &[u8; 48], expect_dmg_map: bool) {
    let vram = sys.gb_vram();
    assert_eq!(vram.len(), 0x4000);
    assert_eq!(&vram[0x0000..0x0010], [0u8; 16].as_slice());
    let expanded = expand_logo_2x(logo);
    assert_eq!(&vram[0x0010..0x0190], expanded.as_slice());
    assert_eq!(&vram[0x0190..0x01a0], EXPECTED_MARK_TILE.as_slice());
    if expect_dmg_map {
        assert!(vram[0x01a0..0x1904].iter().all(|&b| b == 0));
        let expected_row0: [u8; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let expected_row1: [u8; 12] = [13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24];
        assert_eq!(&vram[0x1904..0x1910], expected_row0.as_slice());
        assert_eq!(vram[0x1910], 0x19);
        assert!(vram[0x1911..0x1924].iter().all(|&b| b == 0));
        assert_eq!(&vram[0x1924..0x1930], expected_row1.as_slice());
        assert!(vram[0x1930..0x2000].iter().all(|&b| b == 0));
    } else {
        assert!(vram[0x01a0..0x2000].iter().all(|&b| b == 0));
    }
    assert!(
        vram[0x2000..0x4000].iter().all(|&b| b == 0),
        "VRAM bank 1 must be cleared via GDMA"
    );
    assert!(sys.gb_oam().iter().all(|&b| b == 0), "OAM must be cleared");
    assert!(
        sys.gb_wram()[0x2000..0x3000].iter().all(|&b| b == 0),
        "WRAM bank 2 must be cleared"
    );
    assert_eq!(
        &sys.gb_hram()[0..48],
        logo.as_slice(),
        "HRAM $FF80-$FFAF must retain cartridge header logo copy"
    );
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

fn assert_color_io_and_apu_common(sys: &System<Gb>) {
    assert!(!sys.gb_board().boot_overlay);
    assert!(!sys.gb_ime());
    assert_eq!(sys.gb_peek(0xff50), 0xff);
    assert_eq!(sys.gb_peek(0x0000), 0xaa);
    assert_eq!(sys.gb_peek(0xff00), 0xcf);
    assert_eq!(sys.gb_peek(0xff01), 0x00);
    assert_eq!(sys.gb_peek(0xff05), 0x00);
    assert_eq!(sys.gb_peek(0xff06), 0x00);
    assert_eq!(sys.gb_peek(0xff07), 0xf8);
    assert_eq!(sys.gb_peek(0xff0f), 0xe1);
    assert_eq!(sys.gb_peek(0xffff), 0x00);
    assert_eq!(sys.gb_peek(0xff40), 0x91);
    assert_eq!(sys.gb_peek(0xff42), 0x00);
    assert_eq!(sys.gb_peek(0xff43), 0x00);
    assert_eq!(sys.gb_peek(0xff45), 0x00);
    assert_eq!(sys.gb_peek(0xff46), 0x00);
    assert_eq!(sys.gb_peek(0xff47), 0xfc);
    assert_eq!(sys.gb_peek(0xff48), 0x00);
    assert_eq!(sys.gb_peek(0xff49), 0x00);
    assert_eq!(sys.gb_peek(0xff4a), 0x00);
    assert_eq!(sys.gb_peek(0xff4b), 0x00);
    assert_eq!(sys.gb_peek(0xff4c), 0xff);
    assert_eq!(sys.gb_peek(0xff4f), 0xfe);
    assert_eq!(sys.gb_peek(0xff55), 0xff);

    let expected_apu = handover_state(GbProfile::DmgB, 0x00).apu_regs;
    for (offset, &expected_reg) in expected_apu.iter().enumerate() {
        let addr = 0xff10 + u16::try_from(offset).expect("APU offset fits u16");
        assert_eq!(
            sys.gb_peek(addr),
            expected_reg,
            "colour APU register ${addr:04X} mismatch"
        );
    }
    for offset in 0u16..16 {
        let expected_wave = if (offset & 1) == 0 { 0x00 } else { 0xff };
        assert_eq!(
            sys.gb_peek(0xff30 + offset),
            expected_wave,
            "Wave RAM byte {offset} must alternate $00/$FF"
        );
    }
}

fn read_bg_palette(sys: &System<Gb>, pal: u8) -> [u16; 4] {
    let cgb = sys.gb_ppu().cgb;
    [
        cgb.bg_color(pal, 0),
        cgb.bg_color(pal, 1),
        cgb.bg_color(pal, 2),
        cgb.bg_color(pal, 3),
    ]
}

fn read_obj_palette(sys: &System<Gb>, pal: u8) -> [u16; 4] {
    let cgb = sys.gb_ppu().cgb;
    [
        cgb.obj_color(pal, 0),
        cgb.obj_color(pal, 1),
        cgb.obj_color(pal, 2),
        cgb.obj_color(pal, 3),
    ]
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
            seed: TEST_SEED,
            boot: BootSource::Open(boot_bytes.to_vec().into_boxed_slice()),
        },
        rom,
        None,
        INSTANCE,
    )
    .expect("power on with verified open boot ROM");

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

fn boot_color_system(
    profile: GbProfile,
    boot_bytes: &[u8],
    spec: &ColorCartSpec,
    inputs: &[(u64, u8)],
) -> (System<Gb>, u64) {
    let rom = make_color_cart(spec, POST_HANDOVER_CART_CODE);
    let mut sys = System::<Gb>::gb_power_on(
        GbConfig {
            profile,
            seed: TEST_SEED,
            boot: BootSource::Open(boot_bytes.to_vec().into_boxed_slice()),
        },
        rom,
        None,
        INSTANCE,
    )
    .expect("power on colour profile with verified open boot ROM");

    assert!(sys.gb_board().boot_overlay);
    assert_eq!(sys.gb_peek(0x0000), 0x31);
    assert_eq!(sys.gb_peek(0x0143), spec.cgb_flag);
    assert_eq!(sys.gb_peek(0xff50), 0xfe);

    for &(tick, mask) in inputs {
        sys.gb_submit_input(Time::gb(tick), GbInput::Buttons(mask))
            .expect("enqueue boot button input");
    }

    let handover_at = run_to_handover(&mut sys);
    assert!(
        (MIN_COLOR_HANDOVER_TICKS..=MAX_COLOR_HANDOVER_TICKS).contains(&handover_at),
        "unexpected colour open boot handover duration: {handover_at} ticks"
    );
    (sys, handover_at)
}

fn verify_post_handover_cart_execution(sys: &mut System<Gb>, handover_at: u64) {
    let mut slot = sys.slot();
    let after = Time::gb(handover_at + 32 * M_CYCLE);
    assert_eq!(
        sys.run_until(&mut Play, after, &mut slot),
        RunOutcome::Reached(after)
    );
    assert!(!sys.gb_board().boot_overlay);
    assert_eq!(sys.gb_peek(0xff50), 0xff);
    assert_eq!(sys.gb_wram()[0], 0x5a);
}

fn parse_rgb555_quad(cell: &str) -> [u16; 4] {
    let cleaned = cell.trim().trim_matches('`');
    let mut vals = [0u16; 4];
    let mut count = 0usize;
    for tok in cleaned.split_whitespace() {
        vals[count] = u16::from_str_radix(tok, 16).expect("RGB555 hex word");
        count += 1;
    }
    assert_eq!(count, 4, "expected four RGB555 colours in {cleaned}");
    vals
}

fn parse_button_combo(held: &str) -> u8 {
    let mut mask = 0u8;
    for part in held.split('+') {
        mask |= match part.trim() {
            "Right" => gb_buttons::RIGHT,
            "Left" => gb_buttons::LEFT,
            "Up" => gb_buttons::UP,
            "Down" => gb_buttons::DOWN,
            "A" => gb_buttons::A,
            "B" => gb_buttons::B,
            other => panic!("unexpected button token: {other}"),
        };
    }
    mask
}

fn parse_rgb_configs(readme: &str) -> BTreeMap<String, PaletteTriplet> {
    let rgb_sec = readme
        .split("### RGB555 by configuration")
        .nth(1)
        .expect("RGB555 section")
        .split("## Open firmware contract")
        .next()
        .expect("RGB555 section end");
    let mut configs = BTreeMap::new();
    for line in rgb_sec.lines().filter(|l| l.starts_with("| `")) {
        let cells: Vec<&str> = line.trim().trim_matches('|').split('|').collect();
        let cfg = cells[0].trim().trim_matches('`').to_owned();
        let triplet = (
            parse_rgb555_quad(cells[1]),
            parse_rgb555_quad(cells[2]),
            parse_rgb555_quad(cells[3]),
        );
        assert!(configs.insert(cfg, triplet).is_none());
    }
    assert_eq!(configs.len(), 51);
    configs
}

fn parse_auto_and_collisions(readme: &str) -> (Vec<(u8, String)>, Vec<(u8, u8, String)>) {
    let auto_sec = readme
        .split("### Automatic selector")
        .nth(1)
        .expect("Automatic selector section")
        .split("### Fourth-byte collision table")
        .next()
        .expect("Automatic selector end");
    let mut auto = Vec::new();
    for line in auto_sec.lines().filter(|l| l.starts_with("| `")) {
        let cells: Vec<&str> = line.trim().trim_matches('|').split('|').collect();
        let chk = u8::from_str_radix(cells[1].trim().trim_matches('`'), 16).expect("chk");
        let cfg = cells[2].trim().trim_matches('`').to_owned();
        auto.push((chk, cfg));
    }

    let coll_sec = readme
        .split("### Fourth-byte collision table")
        .nth(1)
        .expect("Collision section")
        .split("### Manual selection")
        .next()
        .expect("Collision end");
    let mut collisions = Vec::new();
    for line in coll_sec.lines().filter(|l| l.starts_with("| `")) {
        let cells: Vec<&str> = line.trim().trim_matches('|').split('|').collect();
        let chk = u8::from_str_radix(cells[0].trim().trim_matches('`'), 16).expect("coll chk");
        for cell in &cells[1..] {
            let trimmed = cell.trim();
            if trimmed.is_empty() {
                continue;
            }
            let parts: Vec<&str> = trimmed.split('→').collect();
            assert_eq!(parts.len(), 3, "expected char -> slot -> cfg in {trimmed}");
            let ch_tok = parts[0].trim().trim_matches('`');
            let char4 = if ch_tok == "SP" {
                0x20
            } else {
                let bytes = ch_tok.as_bytes();
                assert_eq!(bytes.len(), 1);
                bytes[0]
            };
            let cfg = parts[2].trim().trim_matches('`').to_owned();
            collisions.push((chk, char4, cfg));
        }
    }

    assert_eq!(auto.len(), 65);
    assert_eq!(collisions.len(), 29);
    (auto, collisions)
}

fn parse_manual_overrides(
    readme: &str,
    configs: &BTreeMap<String, PaletteTriplet>,
) -> Vec<(u8, PaletteTriplet)> {
    let man_sec = readme
        .split("### Manual selection")
        .nth(1)
        .expect("Manual section")
        .split("### RGB555 by configuration")
        .next()
        .expect("Manual end");
    let mut manual = Vec::new();
    for line in man_sec.lines() {
        if !line.starts_with("| ") || line.starts_with("| Held") || line.starts_with("| ---") {
            continue;
        }
        let cells: Vec<&str> = line.trim().trim_matches('|').split('|').collect();
        let mask = parse_button_combo(cells[0].trim());
        let cfg = cells[1].trim().trim_matches('`');
        let triplet = (
            parse_rgb555_quad(cells[3]),
            parse_rgb555_quad(cells[4]),
            parse_rgb555_quad(cells[5]),
        );
        assert_eq!(configs.get(cfg), Some(&triplet));
        manual.push((mask, triplet));
    }
    assert_eq!(manual.len(), 12);
    manual
}

fn parse_color_fact_tables() -> ColorFactTables {
    let readme =
        fs::read_to_string(firmware_dir().join("README.md")).expect("read firmware README.md");
    let configs = parse_rgb_configs(&readme);
    let (auto, collisions) = parse_auto_and_collisions(&readme);
    let manual = parse_manual_overrides(&readme, &configs);
    ColorFactTables {
        configs,
        auto,
        collisions,
        manual,
    }
}

fn assert_compat_handover_registers(sys: &System<Gb>, profile: GbProfile, title_sum: u8) {
    let regs = sys.gb_registers();
    let expected_hl: u16 = if title_sum == 0x43 || title_sum == 0x58 {
        0x991a
    } else {
        0x007c
    };
    let [exp_h, exp_l] = expected_hl.to_be_bytes();
    assert_eq!(regs.a, 0x11);
    assert_eq!(regs.c, 0x00);
    assert_eq!(regs.d, 0x00);
    assert_eq!(regs.e, 0x08);
    assert_eq!(regs.h, exp_h);
    assert_eq!(regs.l, exp_l);
    assert_eq!(regs.sp, 0xfffe);
    assert_eq!(regs.pc, 0x0100);
    if matches!(profile, GbProfile::Agb) {
        let exp_b = title_sum.wrapping_add(1);
        let exp_f = if exp_b == 0 { 0x80 } else { 0x00 }
            | if (title_sum & 0x0f) == 0x0f {
                0x20
            } else {
                0x00
            };
        assert_eq!(regs.b, exp_b);
        assert_eq!(regs.f, exp_f);
    } else {
        assert_eq!(regs.b, title_sum);
        assert_eq!(regs.f, 0x80);
    }
}

fn assert_compat_mode_io_and_palettes(sys: &System<Gb>, expected: PaletteTriplet) {
    let cgb = sys.gb_ppu().cgb;
    assert!(!cgb.cgb_native);
    assert_eq!(cgb.key0, 0x04);
    assert!(cgb.boot_locked);
    assert!(cgb.opri_coord);
    assert!(cgb.opri_reg);
    assert_eq!(sys.gb_peek(0xff02), 0x7e);
    assert_eq!(sys.gb_peek(0xff4d), 0xff);
    assert_eq!(sys.gb_peek(0xff68), 0xc8);
    assert_eq!(sys.gb_peek(0xff69), 0xff);
    assert_eq!(sys.gb_peek(0xff6a), 0xd0);
    assert_eq!(sys.gb_peek(0xff6b), 0xff);
    assert_eq!(sys.gb_peek(0xff6c), 0xff);
    assert_eq!(sys.gb_peek(0xff70), 0xff);
    assert_eq!(read_bg_palette(sys, 0), expected.0);
    assert_eq!(read_obj_palette(sys, 0), expected.1);
    assert_eq!(read_obj_palette(sys, 1), expected.2);
}

#[test]
fn open_boot_builds_reproducibly_and_matches_manifests_and_catalog() {
    let dmg_a = build_open_boot("dmg");
    let dmg_b = build_open_boot("dmg");
    let mgb_a = build_open_boot("mgb");
    let mgb_b = build_open_boot("mgb");
    let cgb_a = build_open_boot("cgb");
    let cgb_b = build_open_boot("cgb");
    let agb_a = build_open_boot("agb");
    let agb_b = build_open_boot("agb");

    assert_eq!(dmg_a, dmg_b, "gb-dmg build must be byte-reproducible");
    assert_eq!(mgb_a, mgb_b, "gb-mgb build must be byte-reproducible");
    assert_eq!(cgb_a, cgb_b, "gb-cgb build must be byte-reproducible");
    assert_eq!(agb_a, agb_b, "gb-agb build must be byte-reproducible");
    assert_ne!(dmg_a, mgb_a, "gb-dmg and gb-mgb must be distinct images");
    assert_ne!(cgb_a, agb_a, "gb-cgb and gb-agb must be distinct images");
    for image in [&dmg_a, &mgb_a, &cgb_a, &agb_a] {
        assert_eq!(&image[0xfe..0x100], [0xe0, 0x50].as_slice());
    }
    assert!(cgb_a[0x0100..0x0200].iter().all(|&b| b == 0));
    assert!(agb_a[0x0100..0x0200].iter().all(|&b| b == 0));

    let sha1_manifest = read_manifest("sha1");
    let sha256_manifest = read_manifest("sha256");
    assert_eq!(sha1_manifest.len(), 4);
    assert_eq!(sha256_manifest.len(), 4);

    let roles = [
        (BootRole::Dmg, GbProfile::DmgB, "dmg.bin", dmg_a.as_slice()),
        (BootRole::Mgb, GbProfile::Mgb, "mgb.bin", mgb_a.as_slice()),
        (BootRole::Cgb, GbProfile::CgbE, "cgb.bin", cgb_a.as_slice()),
        (BootRole::Agb, GbProfile::Agb, "agb.bin", agb_a.as_slice()),
    ];
    for (idx, (role, profile, filename, bytes)) in roles.into_iter().enumerate() {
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

    assert_open_boot_rejection(&dmg_a, &mgb_a, &cgb_a, &agb_a);
}

fn assert_open_boot_rejection(dmg: &[u8], mgb: &[u8], cgb: &[u8], agb: &[u8]) {
    assert_eq!(
        resolve_open(BootRole::Dmg, mgb),
        Err(BootError::WrongRole {
            expected: BootRole::Dmg,
            found: BootRole::Mgb,
        })
    );
    assert_eq!(
        resolve_open(BootRole::Mgb, dmg),
        Err(BootError::WrongRole {
            expected: BootRole::Mgb,
            found: BootRole::Dmg,
        })
    );
    assert_eq!(
        resolve_open(BootRole::Cgb, agb),
        Err(BootError::WrongRole {
            expected: BootRole::Cgb,
            found: BootRole::Agb,
        })
    );
    assert_eq!(
        resolve_open(BootRole::Agb, cgb),
        Err(BootError::WrongRole {
            expected: BootRole::Agb,
            found: BootRole::Cgb,
        })
    );
    assert_eq!(
        resolve_open(BootRole::Dmg, &[0u8; 128]),
        Err(BootError::WrongLength {
            expected: MONO_BOOT_LEN,
            found: 128,
        })
    );
    assert_eq!(
        resolve_open(BootRole::Cgb, &[0u8; 2048]),
        Err(BootError::WrongLength {
            expected: COLOR_BOOT_LEN,
            found: 2048,
        })
    );
    assert!(matches!(
        resolve_open(BootRole::Dmg, &[0u8; MONO_BOOT_LEN]),
        Err(BootError::UnknownDigest(_))
    ));
    assert!(matches!(
        resolve_open(BootRole::Agb, &[0u8; COLOR_BOOT_LEN]),
        Err(BootError::UnknownDigest(_))
    ));
}

#[test]
fn open_dmg_and_mgb_handover_zero_and_nonzero_checksum() {
    let dmg_boot = build_open_boot("dmg");
    let mgb_boot = build_open_boot("mgb");
    let logo = synthetic_logo();

    let (dmg_nz_at, dmg_nz_div) = boot_and_verify(GbProfile::DmgB, &dmg_boot, &logo, 0x41, None);
    let (dmg_z_at, dmg_z_div) = boot_and_verify(GbProfile::DmgB, &dmg_boot, &logo, 0xe7, None);
    let (mgb_nz_at, mgb_nz_div) = boot_and_verify(GbProfile::Mgb, &mgb_boot, &logo, 0x41, None);
    let (mgb_z_at, mgb_z_div) = boot_and_verify(GbProfile::Mgb, &mgb_boot, &logo, 0xe7, None);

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

    let (base_at, base_div) = boot_and_verify(GbProfile::DmgB, &dmg_boot, &good_logo, 0x41, None);

    for (profile, boot) in [
        (GbProfile::DmgB, dmg_boot.as_slice()),
        (GbProfile::Mgb, mgb_boot.as_slice()),
    ] {
        let (at_zero_logo, div_zero_logo) = boot_and_verify(profile, boot, &zero_logo, 0x41, None);
        let (at_ones_logo, div_ones_logo) = boot_and_verify(profile, boot, &ones_logo, 0x41, None);
        assert_eq!((at_zero_logo, div_zero_logo), (base_at, base_div));
        assert_eq!((at_ones_logo, div_ones_logo), (base_at, base_div));

        let (at_bad_nz, div_bad_nz) = boot_and_verify(profile, boot, &good_logo, 0x41, Some(0x99));
        let (at_bad_z, div_bad_z) = boot_and_verify(profile, boot, &good_logo, 0x41, Some(0x00));
        assert_eq!((at_bad_nz, div_bad_nz), (base_at, base_div));
        assert_eq!((at_bad_z, div_bad_z), (base_at, base_div));

        let (at_both, div_both) = boot_and_verify(profile, boot, &ones_logo, 0x41, Some(0x55));
        assert_eq!((at_both, div_both), (base_at, base_div));
    }
}

#[test]
fn open_cgb_and_agb_native_handover_and_malformed_headers() {
    let cgb_boot = build_open_boot("cgb");
    let agb_boot = build_open_boot("agb");
    let good_logo = synthetic_logo();
    let mut alt_logo = good_logo;
    alt_logo[0] ^= 0xff; // first-half change
    alt_logo[47] ^= 0xff; // second-half change

    let no_input: &[(u64, u8)] = &[];
    let down_input: &[(u64, u8)] = &[(0, gb_buttons::DOWN), (4 * FIELD, 0)];
    let cases = [
        (0x80_u8, good_logo, None, no_input),
        (0xc0_u8, good_logo, None, no_input),
        (0x80_u8, alt_logo, Some(0x55), no_input),
        (0xc0_u8, [0xff_u8; 48], Some(0x00), down_input),
    ];

    for (profile, boot) in [
        (GbProfile::CgbE, cgb_boot.as_slice()),
        (GbProfile::Agb, agb_boot.as_slice()),
    ] {
        for (cgb_flag, logo, checksum_override, inputs) in cases {
            let spec = ColorCartSpec {
                logo,
                title: title_for_sum(0x43, b'A', cgb_flag),
                cgb_flag,
                old_licensee: 0x01,
                new_licensee: [0x00, 0x00],
                checksum_override,
            };
            let (mut sys, handover_at) = boot_color_system(profile, boot, &spec, inputs);
            assert_color_io_and_apu_common(&sys);
            assert_color_vram_and_ram_footprint(&sys, &logo, false);

            let regs = sys.gb_registers();
            assert_eq!(regs.a, 0x11);
            assert_eq!(
                regs.f,
                if matches!(profile, GbProfile::Agb) {
                    0x00
                } else {
                    0x80
                }
            );
            assert_eq!(regs.b, u8::from(matches!(profile, GbProfile::Agb)));
            assert_eq!(regs.c, 0x00);
            assert_eq!(regs.d, 0xff);
            assert_eq!(regs.e, 0x56);
            assert_eq!(regs.h, 0x00);
            assert_eq!(regs.l, 0x0d);
            assert_eq!(regs.sp, 0xfffe);
            assert_eq!(regs.pc, 0x0100);

            let cgb = sys.gb_ppu().cgb;
            assert!(cgb.cgb_native);
            assert_eq!(cgb.key0, cgb_flag);
            assert!(cgb.boot_locked);
            assert!(!cgb.opri_coord);
            assert!(!cgb.opri_reg);
            assert_eq!(sys.gb_peek(0xff02), 0x7f);
            assert_eq!(sys.gb_peek(0xff44), 0x90);
            assert_eq!(sys.gb_peek(0xff4d), 0x7e);
            assert_eq!(sys.gb_peek(0xff6c), 0xfe);
            assert_eq!(sys.gb_peek(0xff70), 0xf8);
            for pal in 0u8..8 {
                assert_eq!(read_bg_palette(&sys, pal), [0x7fff; 4]);
            }
            assert_eq!(cgb.obj_cram[0], 0x00);

            verify_post_handover_cart_execution(&mut sys, handover_at);
        }
    }
}

#[test]
fn open_cgb_and_agb_dmg_compat_handover_edge_cases() {
    let cgb_boot = build_open_boot("cgb");
    let agb_boot = build_open_boot("agb");
    let tables = parse_color_fact_tables();
    let default_triplet = tables.configs["1C/3"];
    let good_logo = synthetic_logo();
    let mut bad_logo = good_logo;
    bad_logo[2] ^= 0xaa;
    bad_logo[40] ^= 0x55;

    for (profile, boot) in [
        (GbProfile::CgbE, cgb_boot.as_slice()),
        (GbProfile::Agb, agb_boot.as_slice()),
    ] {
        // 1. Gated-out licensee ($00 and $33+"02") with title sum $43 -> s=0, default 1C/3, no map.
        for (old_lic, new_lic) in [(0x00, [0x00, 0x00]), (0x33, *b"02")] {
            let spec = ColorCartSpec {
                logo: good_logo,
                title: title_for_sum(0x43, b'A', 0x00),
                cgb_flag: 0x00,
                old_licensee: old_lic,
                new_licensee: new_lic,
                checksum_override: None,
            };
            let (mut sys, at) = boot_color_system(profile, boot, &spec, &[]);
            assert_color_io_and_apu_common(&sys);
            assert_compat_handover_registers(&sys, profile, 0x00);
            assert_compat_mode_io_and_palettes(&sys, default_triplet);
            assert_color_vram_and_ram_footprint(&sys, &good_logo, false);
            verify_post_handover_cart_execution(&mut sys, at);
        }

        // 2. Unlisted eligible checksums (including AGB increment wrap $0F -> $10/H and $FF -> $00/ZH)
        //    plus unmatched fourth byte on collision checksum $B3 + 'Z', with malformed logo & checksum.
        for (sum, char4, cfg_name, logo, chk) in [
            (0x02_u8, b'A', "1C/3", good_logo, None),
            (0x0f_u8, b'A', "1C/3", bad_logo, Some(0x99)),
            (0xff_u8, b'A', "06/0", bad_logo, Some(0x00)),
            (0xb3_u8, b'Z', "1C/3", good_logo, None),
            (0x43_u8, b'A', "0F/3", bad_logo, Some(0x42)),
            (0x58_u8, b'A', "16/0", good_logo, None),
        ] {
            let spec = ColorCartSpec {
                logo,
                title: title_for_sum(sum, char4, 0x00),
                cgb_flag: 0x00,
                old_licensee: 0x33,
                new_licensee: *b"01",
                checksum_override: chk,
            };
            let (mut sys, at) = boot_color_system(profile, boot, &spec, &[]);
            assert_color_io_and_apu_common(&sys);
            assert_compat_handover_registers(&sys, profile, sum);
            assert_compat_mode_io_and_palettes(&sys, tables.configs[cfg_name]);
            assert_color_vram_and_ram_footprint(&sys, &logo, sum == 0x43 || sum == 0x58);
            verify_post_handover_cart_execution(&mut sys, at);
        }
    }
}

#[test]
fn open_cgb_dmg_colourisation_covers_all_94_automatic_fact_table_entries() {
    let cgb_boot = build_open_boot("cgb");
    let tables = parse_color_fact_tables();
    let logo = synthetic_logo();

    // All 65 unambiguous automatic selectors (alternating old licensee $01 and $33 + "01").
    for (idx, (chk, cfg)) in tables.auto.iter().enumerate() {
        let chk = *chk;
        let use_new = (idx & 1) == 1;
        let spec = ColorCartSpec {
            logo,
            title: title_for_sum(chk, b'A', 0x00),
            cgb_flag: 0x00,
            old_licensee: if use_new { 0x33 } else { 0x01 },
            new_licensee: if use_new { *b"01" } else { [0x00, 0x00] },
            checksum_override: None,
        };
        let (sys, _) = boot_color_system(GbProfile::CgbE, &cgb_boot, &spec, &[]);
        assert_compat_handover_registers(&sys, GbProfile::CgbE, chk);
        assert_compat_mode_io_and_palettes(&sys, tables.configs[cfg.as_str()]);
        assert_color_vram_and_ram_footprint(&sys, &logo, chk == 0x43 || chk == 0x58);
    }

    // All 29 fourth-byte ($0137) collision selectors (including ASCII space $20 and hyphen $2D).
    for (chk, char4, cfg) in &tables.collisions {
        let chk = *chk;
        let spec = ColorCartSpec {
            logo,
            title: title_for_sum(chk, *char4, 0x00),
            cgb_flag: 0x00,
            old_licensee: 0x01,
            new_licensee: [0x00, 0x00],
            checksum_override: None,
        };
        let (sys, _) = boot_color_system(GbProfile::CgbE, &cgb_boot, &spec, &[]);
        assert_compat_handover_registers(&sys, GbProfile::CgbE, chk);
        assert_compat_mode_io_and_palettes(&sys, tables.configs[cfg.as_str()]);
        assert_color_vram_and_ram_footprint(&sys, &logo, false);
    }
}

#[test]
fn open_cgb_and_agb_dmg_colourisation_covers_all_12_manual_overrides_and_holdoff() {
    let cgb_boot = build_open_boot("cgb");
    let agb_boot = build_open_boot("agb");
    let tables = parse_color_fact_tables();
    let logo = synthetic_logo();

    // Eligible sum $43 (auto config 0F/3) verifies manual override replaces palettes
    // while retaining gated sum $43, HL = $991A, and the DMG logo tilemap.
    let spec_43 = ColorCartSpec {
        logo,
        title: title_for_sum(0x43, b'A', 0x00),
        cgb_flag: 0x00,
        old_licensee: 0x01,
        new_licensee: [0x00, 0x00],
        checksum_override: None,
    };

    for &(mask, expected_triplet) in &tables.manual {
        let inputs = [(0, mask), (12 * FIELD, 0)];
        let (sys, _) = boot_color_system(GbProfile::CgbE, &cgb_boot, &spec_43, &inputs);
        assert_color_io_and_apu_common(&sys);
        assert_compat_handover_registers(&sys, GbProfile::CgbE, 0x43);
        assert_compat_mode_io_and_palettes(&sys, expected_triplet);
        assert_color_vram_and_ram_footprint(&sys, &logo, true);
    }

    // AGB manual override preserves AGB B=(s+1) and F increment flags.
    let (agb_sys, _) = boot_color_system(
        GbProfile::Agb,
        &agb_boot,
        &spec_43,
        &[(0, gb_buttons::RIGHT | gb_buttons::B), (12 * FIELD, 0)],
    );
    assert_compat_handover_registers(&agb_sys, GbProfile::Agb, 0x43);
    assert_compat_mode_io_and_palettes(&agb_sys, tables.configs["13/0"]);

    // Invalid combinations (A+B, multiple directions, extra Select/Start, bare A/B) are ignored.
    for bad_mask in [
        gb_buttons::UP | gb_buttons::A | gb_buttons::B,
        gb_buttons::UP | gb_buttons::RIGHT,
        gb_buttons::UP | gb_buttons::SELECT,
        gb_buttons::DOWN | gb_buttons::START,
        gb_buttons::A,
        gb_buttons::B,
    ] {
        let inputs = [(0, bad_mask), (12 * FIELD, 0)];
        let (sys, _) = boot_color_system(GbProfile::CgbE, &cgb_boot, &spec_43, &inputs);
        assert_compat_mode_io_and_palettes(&sys, tables.configs["0F/3"]);
    }

    // Late palette change near animation end extends holdoff and release retains choice.
    let spec_00 = ColorCartSpec {
        logo,
        title: title_for_sum(0x00, b'A', 0x00),
        cgb_flag: 0x00,
        old_licensee: 0x01,
        new_licensee: [0x00, 0x00],
        checksum_override: None,
    };
    let (_, base_at) = boot_color_system(GbProfile::CgbE, &cgb_boot, &spec_00, &[]);
    let (late_sys, late_at) = boot_color_system(
        GbProfile::CgbE,
        &cgb_boot,
        &spec_00,
        &[(10 * FIELD, gb_buttons::DOWN), (13 * FIELD, 0)],
    );
    assert!(
        late_at > base_at,
        "late manual selection must extend holdoff ({late_at} <= {base_at})"
    );
    assert_compat_mode_io_and_palettes(&late_sys, tables.configs["17/0"]);
}
