// SPDX-License-Identifier: MPL-2.0
//! Synthetic GBS files and the project-authored player shell on the real core.

use std::{env, ffi::OsStr, fs, num::NonZeroU64, path::Path, process::Command};

use sha2::{Digest, Sha256};
use top_core::gb::{
    GbExt, GbProfile,
    gbs::{GbsError, GbsFile, GbsFrame, GbsPlayer, PCM_RATE},
};
use top_time::GbTimebase;

const HEADER: usize = 0x70;
const BANK: usize = 0x4000;
const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

fn fixture(load: u16, init: u16, play: u16, tma: u8, tac: u8, code: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; HEADER];
    bytes[..6].copy_from_slice(b"GBS\x01\x02\x02");
    bytes[6..8].copy_from_slice(&load.to_le_bytes());
    bytes[8..10].copy_from_slice(&init.to_le_bytes());
    bytes[10..12].copy_from_slice(&play.to_le_bytes());
    bytes[12..14].copy_from_slice(&0xfffeu16.to_le_bytes());
    bytes[14] = tma;
    bytes[15] = tac;
    bytes.extend_from_slice(code);
    bytes
}

#[test]
fn parses_v1_header_and_decodes_fixed_width_text() {
    let mut bytes = fixture(0x0400, 0x0401, 0x0402, 0xab, 0x85, &[0; 3]);
    bytes[0x10..0x30].fill(b'T');
    bytes[0x30..0x37].copy_from_slice("José\0!".as_bytes());
    bytes[0x50..0x53].copy_from_slice(b"A\xffB");

    let file = GbsFile::parse(&bytes).unwrap();
    let header = file.header();
    assert_eq!((header.song_count, header.first_song), (2, 2));
    assert_eq!(
        (
            header.load_address,
            header.init_address,
            header.play_address
        ),
        (0x0400, 0x0401, 0x0402)
    );
    assert_eq!(header.stack_pointer, 0xfffe);
    assert_eq!((header.tma, header.tac), (0xab, 0x85));
    assert_eq!(header.profile(), GbProfile::CgbE);
    assert_eq!(header.title, "T".repeat(32));
    assert_eq!(header.author, "José");
    assert_eq!(header.copyright, "A\u{fffd}B");
}

#[test]
fn rejects_malformed_headers_and_unmapped_entries() {
    let valid = fixture(0x0400, 0x0400, 0x0400, 0, 0, &[0xc9]);
    for len in 0..=HEADER {
        assert!(matches!(
            GbsFile::parse(&valid[..len]),
            Err(GbsError::Truncated)
        ));
    }

    let invalid_fields = [
        (0, 0),
        (3, 2),
        (4, 0),
        (5, 0),
        (5, 3),
        (6, 1), // LOAD $0401 is beyond both entry points
        (7, 3), // LOAD $0300 overlaps reserved space
        (7, 0x80),
        (8, 1), // INIT $0401 is beyond EOF
        (9, 3),
        (9, 0x80),
        (10, 1),
        (11, 3),
        (11, 0x80),
        (15, 0x44), // extension with its own vectors
    ];
    for (offset, value) in invalid_fields {
        let mut bytes = valid.clone();
        bytes[offset] = value;
        let error = GbsFile::parse(&bytes).unwrap_err();
        match offset {
            0 => assert!(matches!(error, GbsError::InvalidMagic)),
            3 => assert!(matches!(error, GbsError::UnsupportedVersion(2))),
            4 => assert!(matches!(error, GbsError::NoSongs)),
            5 => assert!(matches!(error, GbsError::InvalidFirstSong(_))),
            15 => assert!(matches!(error, GbsError::UnsupportedTimerControl(0x44))),
            _ => assert!(matches!(error, GbsError::InvalidAddress { .. })),
        }
    }

    let mut oversize = valid;
    oversize.resize(HEADER + 256 * BANK - 0x0400 + 1, 0);
    assert!(matches!(
        GbsFile::parse(&oversize),
        Err(GbsError::PayloadTooLarge)
    ));
}

#[test]
fn banks_cross_the_load_boundary_on_both_mappers() {
    const LOAD: usize = 0x3fc0;
    for (bank, expected_type, image_size) in [(2u8, 0x02, 4 * BANK), (32, 0x1a, 64 * BANK)] {
        let bank_start = usize::from(bank) * BANK;
        let mut payload = vec![0; bank_start - LOAD + 1];
        let init = [
            0xfa, 0x00, 0x40, // LD A,[$4000] from initial bank 1
            0xea, 0x00, 0xc0, // LD [$C000],A
            0x3e, bank, 0xea, 0x00, 0x20, // switch bank
            0xfa, 0x00, 0x40, // LD A,[$4000] from selected bank
            0xea, 0x01, 0xc0, // LD [$C001],A
            0xc9,
        ];
        payload[..init.len()].copy_from_slice(&init);
        payload[0x20] = 0xc9; // PLAY
        payload[BANK - LOAD] = 0x71;
        payload[bank_start - LOAD] = 0x42;
        let bytes = fixture(0x3fc0, 0x3fc0, 0x3fe0, 0, 0, &payload);
        let file = GbsFile::parse(&bytes).unwrap();
        let rom = file.cartridge(0).unwrap();
        assert_eq!(rom.len(), image_size);
        assert_eq!(rom[0x147], expected_type);
        assert_eq!(rom[0x149], 2);
        assert!(rom[0x104..0x134].iter().all(|&byte| byte == 0));
        assert!(rom[0x400..LOAD].iter().all(|&byte| byte == 0));
        assert_eq!(&rom[LOAD..LOAD + payload.len()], payload.as_slice());
        assert!(rom[bank_start + 1..].iter().all(|&byte| byte == 0));
        assert_checksums(&rom);

        let mut player = GbsPlayer::new(file, INSTANCE).unwrap();
        for _ in 0..6 {
            player.step_frame().unwrap();
        }
        let system = player.system();
        assert_eq!(system.gb_peek(0xc000), 0x71);
        assert_eq!(system.gb_peek(0xc001), 0x42);
        assert_eq!(system.gb_peek(0x4000), 0x42);
        assert_eq!(system.gb_peek(0xa000), 0);
    }
}

fn assert_checksums(rom: &[u8]) {
    let header = rom[0x134..0x14e]
        .iter()
        .fold(0x19u8, |sum, &byte| sum.wrapping_add(byte));
    assert_eq!(header, 0);
    let global = rom[..0x14e]
        .iter()
        .chain(&rom[0x150..])
        .fold(0u16, |sum, &byte| sum.wrapping_add(u16::from(byte)));
    assert_eq!(u16::from_be_bytes([rom[0x14e], rom[0x14f]]), global);
}

fn tone(tac: u8) -> Vec<u8> {
    let mut payload = [0; 0x90];
    let rst = [
        0xfa, 0x00, 0xc0, // LD A,[$C000]
        0xe0, 0x18, // NR23 period low
        0x3e, 0x87, 0xe0, 0x19, // NR24 period high and trigger
        0xc9,
    ];
    payload[8..8 + rst.len()].copy_from_slice(&rst);
    let init = [
        0xa7, // AND A, test zero-based track
        0x3e, 0x20, 0x28, 0x02, 0x3e, 0xd0, // select tone period
        0xea, 0x00, 0xc0, // store period
        0x3e, 0x77, 0xe0, 0x24, // NR50 master volumes
        0x3e, 0x22, 0xe0, 0x25, // NR51 CH2 to both outputs
        0x3e, 0x80, 0xe0, 0x16, // NR21 duty
        0x3e, 0xf0, 0xe0, 0x17, // NR22 constant envelope
        0xc9,
    ];
    payload[0x40..0x40 + init.len()].copy_from_slice(&init);
    let play = [
        0x21, 0x01, 0xc0, 0x34, // increment PLAY count at $C001
        0xcf, // RST $08, relocated to $0448
        0xc9,
    ];
    payload[0x80..0x80 + play.len()].copy_from_slice(&play);
    fixture(0x0440, 0x0480, 0x04c0, 0xe0, tac, &payload)
}

fn capture(player: &mut GbsPlayer<'_>) -> Vec<GbsFrame> {
    (0..12).map(|_| player.step_frame().unwrap()).collect()
}

fn validate_audio(frames: &[GbsFrame]) {
    let last = frames.last().unwrap();
    let samples: usize = frames.iter().map(|frame| frame.pcm.len()).sum();
    let expected = last.cut.edge * u64::from(PCM_RATE) / GbTimebase::TICKS_PER_SECOND;
    assert!(u64::try_from(samples).unwrap().abs_diff(expected) <= 1);
    assert!(
        last.pcm
            .iter()
            .any(|&[left, right]| left != 0 && right != 0)
    );
    assert!(
        frames
            .windows(2)
            .all(|pair| pair[0].cut.edge < pair[1].cut.edge)
    );
}

#[test]
fn vblank_and_timer_playback_are_deterministic_and_select_tracks() {
    let mut calls = Vec::new();
    for tac in [0, 0x04, 0x84] {
        let bytes = tone(tac);
        let file = GbsFile::parse(&bytes).unwrap();
        let mut player = GbsPlayer::new(file, INSTANCE).unwrap();
        assert_eq!(player.track(), 1);
        let first = capture(&mut player);
        validate_audio(&first);

        let timer = tac & 4 != 0;
        let double_speed = tac & 0x80 != 0;
        let system = player.system();
        assert_eq!(
            system.gb_profile(),
            if double_speed {
                GbProfile::CgbE
            } else {
                GbProfile::DmgC
            }
        );
        assert_eq!(system.gb_board().double_speed, double_speed);
        assert_eq!(system.gb_peek(0xffff), if timer { 4 } else { 1 });
        assert_eq!(system.gb_peek(0xff06), 0xe0);
        assert_eq!(system.gb_peek(0xff07) & 7, tac & 7);
        let play_calls = system.gb_peek(0xc001);
        assert!(play_calls > 0);
        calls.push(play_calls);
        assert_eq!(system.gb_peek(0xc000), 0xd0);

        let cut = player.system().cut();
        assert!(matches!(
            player.select_track(2),
            Err(GbsError::TrackOutOfRange(2))
        ));
        assert_eq!(player.system().cut(), cut);
        assert_eq!(player.track(), 1);
        player.restart().unwrap();
        assert_eq!(capture(&mut player), first);

        player.select_track(0).unwrap();
        let second = capture(&mut player);
        validate_audio(&second);
        assert_eq!(player.system().gb_peek(0xc000), 0x20);
        assert_ne!(
            first.last().unwrap().pcm_digest(),
            second.last().unwrap().pcm_digest()
        );
    }
    // CGB double speed doubles the TIMA clock (~12 VBlank < ~25 timer < ~51 at 2x per 12 full fields).
    assert!(calls.windows(2).all(|pair| pair[0] < pair[1]), "{calls:?}");
}

#[test]
fn embedded_shell_matches_manifest_and_rgbds_assembly_when_available() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/gb-gbs");
    let bytes = fixture(0x7fff, 0x7fff, 0x7fff, 1, 4, &[0xc9]);
    let rom = GbsFile::parse(&bytes).unwrap().cartridge(1).unwrap();
    assert_eq!(&rom[..3], &[0xc3, 0xff, 0x7f]); // RST $00
    assert_eq!(rom[8], 0xc9); // RST $08 falls outside the CPU ROM window
    assert_eq!(rom[0x40], 0xd9);
    assert_eq!(&rom[0x50..0x53], &[0xc3, 0x00, 0x02]);
    assert_eq!(&rom[0x150..0x153], &[1, 1, 4]);
    assert_eq!(&rom[0x1ce..0x1d4], &[0x31, 0xfe, 0xff, 0xcd, 0xff, 0x7f]);
    assert_eq!(&rom[0x204..0x207], &[0xcd, 0xff, 0x7f]);

    // Restore the patch sites to their documented template defaults.
    let mut shell = rom[..0x400].to_vec();
    shell[..3].copy_from_slice(&[0xc9, 0, 0]);
    shell[0x50..0x53].copy_from_slice(&[0xd9, 0, 0]);
    for gap in [0x104..0x153, 0x1cf..0x1d1, 0x1d2..0x1d4, 0x205..0x207] {
        shell[gap].fill(0);
    }
    let digest = Sha256::digest(&shell);
    let manifest = fs::read_to_string(root.join("sha256")).unwrap();
    assert_eq!(manifest.trim_end(), format!("{digest:x}  player.bin"));

    if has_rgbds() {
        let first = assemble(&root);
        let second = assemble(&root);
        assert_eq!(first, shell);
        assert_eq!(second, shell);
    }
}

fn has_rgbds() -> bool {
    let sdk = env::var_os("TOP_RGBDS").map_or_else(
        || Path::new(&env::var_os("HOME").unwrap_or_default()).join(".local/opt/top-rgbds-1.0.4"),
        std::path::PathBuf::from,
    );
    let pinned = sdk.join("bin/rgbasm");
    let asm = if pinned.is_file() {
        pinned.as_os_str()
    } else {
        OsStr::new("rgbasm")
    };
    Command::new(asm)
        .arg("--version")
        .output()
        .is_ok_and(|output| {
            output.status.success() && output.stdout.as_slice() == b"rgbasm v1.0.4\n"
        })
}

fn assemble(root: &Path) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("player.bin");
    assert!(
        Command::new(root.join("build.sh"))
            .env("TMPDIR", dir.path())
            .arg(&out)
            .status()
            .unwrap()
            .success()
    );
    fs::read(out).unwrap()
}
