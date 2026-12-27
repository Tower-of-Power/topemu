// SPDX-License-Identifier: MPL-2.0
//! Synthetic firmware, discs and homebrew for the headless runner.

use top_core::psx::{ConsoleProfile, MainBoard, button};
use top_host_api::{Probe, SourceId, StepUnit};
use top_runtime::launch::psx::ConsoleFirmware;

use super::*;

fn parse(args: &str) -> Result<Options, &'static str> {
    Options::parse(args.split_whitespace().map(OsString::from))
}

#[test]
fn psx_rejects_bad_options_before_opening_media() {
    for args in [
        "--empty 0 --bios rom",
        "--empty 1",
        "--empty 1 --bios rom --bios-dir folder",
        "--empty 1 --bios rom --region pal",
        "--empty 1 --bios rom --region usa --region japan",
        "--empty 1 --bios rom --pad 0:0:cross",
        "--empty 1 --bios rom --pad 0:3:up",
        "--empty 1 --bios rom --pad 0:2:start+",
        "--empty 1 --bios rom --pad 0:2:unknown",
        "--empty 1 --bios rom --pad 0:1:up --pad 0:1:down",
        "--empty 1 --bios rom --pad 1:1:up",
        "--empty 1 --bios rom --exe 1 game",
        "--empty 1 --bios rom --exe 0",
        "--empty 1 --bios rom --exe 0 game --exe 0 game",
        "--empty 1 --bios rom --capture out --every 0",
        "--empty 1 --bios rom --every 2",
        "--empty 1 --bios rom --capture --every",
        "--empty 1 --bios rom --bogus value",
    ] {
        assert!(parse(args).is_err(), "{args}");
    }
}

/// Initialise RAM, paint the top two VRAM rows red and green and select
/// either interlaced NTSC or progressive PAL. Then wait in a branch loop.
fn fixture(region: ConsoleRegion) -> PsxStart {
    let (lines, mode) = if region == ConsoleRegion::Europe {
        (0x0704_8c23, 0x0800_0009)
    } else {
        (0x0704_0010, 0x0800_0025)
    };
    let mut code = vec![0x3c08_1f80_u32]; // LUI t0, 0x1f80
    for (offset, value) in [
        (0x1060_u32, 0x0b88_u32),
        (0x1810, 0x0200_00f8),
        (0x1810, 0),
        (0x1810, 0x0001_0140),
        (0x1810, 0x0200_f800),
        (0x1810, 0x0001_0000),
        (0x1810, 0x0001_0140),
        (0x1814, 0x06c6_0260),
        (0x1814, lines),
        (0x1814, mode),
        (0x1814, 0x0300_0000),
    ] {
        code.extend([
            0x3c09_0000 | value >> 16,      // LUI t1, high
            0x3529_0000 | (value & 0xffff), // ORI t1, t1, low
            0xad09_0000 | offset,           // SW t1, offset(t0)
        ]);
    }
    code.extend([0x1000_ffff, 0]);
    let mut image = vec![0; 0x8_0000];
    for (bytes, word) in image.chunks_exact_mut(4).zip(code) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    PsxStart {
        firmware: ConsoleFirmware {
            bytes: image.into(),
            profile: ConsoleProfile::new(MainBoard::Pu18, region),
            version: "test",
            path: PathBuf::new(),
        },
        discs: Vec::new(),
        initial: 0,
        saves: None,
        cards: [Choice::Default; 2],
    }
}

fn number(line: &str, key: &str) -> u64 {
    line.split_whitespace()
        .find_map(|part| part.strip_prefix(key))
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn psx_capture_preserves_interlaced_fields_pcm_and_final_state() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("capture");
    let start = fixture(ConsoleRegion::NorthAmerica);
    let mut options = parse("--empty 3 --bios rom").unwrap();
    let mut plain = Vec::new();
    launch(&start, &options, &mut plain).unwrap();
    options.capture = Some(out.clone());
    let mut captured = Vec::new();
    launch(&start, &options, &mut captured).unwrap();
    assert_eq!(plain, captured);
    let log = String::from_utf8(captured).unwrap();
    let mut rows = log.lines();
    let header = rows.next().unwrap();
    assert!(header.contains("ticks_per_second=529200000000 bios_sha256="));
    assert!(header.ends_with(" disc=empty"));
    let mut end = 0;
    let mut samples = 0;
    for (index, parity) in ["Progressive", "Odd", "Even"].into_iter().enumerate() {
        let row = rows.next().unwrap();
        assert_eq!(number(row, "field="), index as u64);
        assert!(row.contains(&format!("parity={parity} ")), "{row}");
        assert_eq!(number(row, "start="), end);
        end = number(row, "end=");
        assert_eq!(number(row, "first="), samples);
        samples += number(row, "samples=");
        assert_eq!(samples, end.div_ceil(11_025_000));
        for key in ["vid2=", "aud1="] {
            let hash = row
                .split_once(key)
                .unwrap()
                .1
                .split_whitespace()
                .next()
                .unwrap();
            assert_eq!(hash.len(), 16);
            assert!(u64::from_str_radix(hash, 16).is_ok());
        }
    }
    let final_row = rows.next().unwrap();
    assert!(final_row.starts_with("psx fields=3 cut=") && final_row.contains(" state="));
    assert_eq!(number(final_row, "cut="), end);
    assert_eq!(rows.next(), None);
    let audio = fs::read(out.join("audio.s16le")).unwrap();
    assert_eq!(audio.len() as u64, samples * 4);
    assert!(audio.iter().all(|&byte| byte == 0));
    for (field, rgb) in [(1, [0, 248, 0]), (2, [248, 0, 0])] {
        let file = fs::read(out.join(format!("field-{field:06}.ppm"))).unwrap();
        let pixels = file.strip_prefix(b"P6\n320 240\n255\n").unwrap();
        assert_eq!(pixels.len(), 320 * 240 * 3);
        assert_eq!(&pixels[..3], &rgb);
        assert_eq!(&pixels[320 * 3..][..3], &[0; 3]);
    }
}

#[test]
fn psx_pal_picture_interval_keeps_all_audio_and_disc_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.iso");
    let mut iso = vec![0; 32 * 2048];
    let text = b"Licensed by Sony Computer Entertainment Euro pe";
    iso[4 * 2048..][..text.len()].copy_from_slice(text);
    fs::write(&path, iso).unwrap();
    let disc = open_disc(&path).unwrap();
    assert_eq!(disc_region(&disc), Some(ConsoleRegion::Europe));
    let mut start = fixture(ConsoleRegion::Europe);
    start.discs.push(disc);
    let mut options = parse("test.iso 3 --bios-dir bios --every 2 --capture out").unwrap();
    let out = dir.path().join("out");
    options.capture = Some(out.clone());
    let mut log = Vec::new();
    launch(&start, &options, &mut log).unwrap();
    let log = String::from_utf8(log).unwrap();
    let first = log.lines().next().unwrap();
    assert_eq!(first.split_once(" disc=").unwrap().1.len(), 64);
    assert!(first.contains("ticks_per_second=949681152000"));
    assert!(out.join("field-000000.ppm").exists());
    assert!(!out.join("field-000001.ppm").exists());
    let picture = fs::read(out.join("field-000002.ppm")).unwrap();
    assert!(picture.starts_with(b"P6\n320 288\n255\n"));
    let samples: u64 = log
        .lines()
        .filter(|row| row.starts_with("psx field="))
        .map(|row| number(row, "samples="))
        .sum();
    assert!(samples > 2_500);
    assert_eq!(
        fs::metadata(out.join("audio.s16le")).unwrap().len(),
        samples * 4
    );
}

#[test]
fn psx_script_holds_changes_and_releases_each_pad_independently() {
    let options = parse(
        "--empty 3 --bios rom --pad 2:1: --pad 0:2:up+circle --pad 0:1:start+cross --pad 1:2:r2",
    )
    .unwrap();
    let mut console = fixture(ConsoleRegion::Japan).open().unwrap();
    for (at, expected) in [
        [button::START | button::CROSS, button::UP | button::CIRCLE],
        [button::START | button::CROSS, button::R2],
        [0, button::R2],
    ]
    .into_iter()
    .enumerate()
    {
        options
            .before_field(&mut console.session, at as u64, &mut Vec::new())
            .unwrap();
        let machine = console.session.system().machine();
        assert_eq!([0, 1].map(|port| machine.buttons(port).unwrap()), expected);
    }
}

#[test]
fn psx_homebrew_enters_after_the_requested_firmware_fields() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.exe");
    let mut image = vec![0; 0x1000];
    image[..8].copy_from_slice(b"PS-X EXE");
    for (offset, word) in [
        (0x10, 0x8001_0000_u32),
        (0x18, 0x8001_0000),
        (0x1c, 0x800),
        (0x800, 0x240a_0123), // ADDIU t2, zero, 0x123
        (0x804, 0x1000_ffff), // BEQ zero, zero, -1
    ] {
        image[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }
    fs::write(&path, image).unwrap();
    let mut options = parse("--empty 2 --bios rom --exe 1 test.exe").unwrap();
    options.executable = Some((1, path.clone()));
    let start = fixture(ConsoleRegion::NorthAmerica);
    let mut console = start.open().unwrap();
    let mut log = Vec::new();
    run(&mut console.session, &options, &mut log).unwrap();
    assert_eq!(console.session.psx_cpu().unwrap().gpr[10], 0x123);
    let rows = std::str::from_utf8(&log)
        .unwrap()
        .lines()
        .collect::<Vec<_>>();
    assert!(rows[0].starts_with("psx field=0 "));
    assert!(rows[1].starts_with("psx exe_field=1 exe_sha256="));
    assert!(rows[2].starts_with("psx field=1 "));

    fs::write(path, b"truncated").unwrap();
    log.clear();
    let error = launch(&start, &options, &mut log).unwrap_err();
    assert!(error.to_string().contains("PS-X EXE at field 1"));
    let log = String::from_utf8(log).unwrap();
    assert!(log.contains("psx field=0 "));
    assert!(!log.contains("psx field=1 ") && !log.contains("state="));
}

#[test]
fn psx_capture_never_reuses_an_existing_directory() {
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join("audio.s16le");
    fs::write(&audio, b"previous capture").unwrap();
    let mut options = parse("--empty 1 --bios rom").unwrap();
    options.capture = Some(dir.path().to_owned());
    let mut console = fixture(ConsoleRegion::Japan).open().unwrap();
    let error = run(&mut console.session, &options, &mut Vec::new()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(console.session.cut().edge, 0);
    assert_eq!(fs::read(audio).unwrap(), b"previous capture");
}

#[test]
fn psx_debugger_stop_is_not_reported_as_a_complete_field() {
    let mut console = fixture(ConsoleRegion::Japan).open().unwrap();
    let options = parse("--empty 1 --bios rom").unwrap();
    console
        .session
        .step(StepUnit::Instruction {
            master: SourceId(u32::from(top_core::psx::debug::CPU)),
        })
        .unwrap();
    let mut log = Vec::new();
    let error = run(&mut console.session, &options, &mut log).unwrap_err();
    assert!(error.to_string().contains("Stopped at field 0"));
    assert!(log.is_empty());
}

#[test]
fn psx_pcm_is_signed_little_endian_left_then_right() {
    let mut bytes = Vec::new();
    write_pcm(&mut bytes, &[[0x1234, -2], [i16::MIN, i16::MAX]]).unwrap();
    assert_eq!(bytes, [0x34, 0x12, 0xfe, 0xff, 0, 0x80, 0xff, 0x7f]);
}

#[test]
fn psx_rejects_an_identified_disc_of_another_family() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("other.iso");
    let mut iso = vec![0; 32 * 2048];
    let signature = b"SEGADISCSYSTEM";
    iso[..signature.len()].copy_from_slice(signature);
    fs::write(&path, iso).unwrap();
    let error = open_disc(&path).err().unwrap();
    assert!(error.contains("Mega CD"), "{error}");
}
