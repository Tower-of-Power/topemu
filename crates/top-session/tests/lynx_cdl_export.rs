// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx CDL integration and optional ca65 / ld65 round-trip tests.

use core::num::NonZeroU64;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
    sync::atomic::{AtomicUsize, Ordering},
};

use top_core::{
    cartridge::lynx::{ResolveOptions, resolve},
    lynx::{LynxBoot, LynxConfig, LynxError},
};
use top_host_api::{
    AudioSink, CdlConfig, CdlFlags, CoreSession, DebugError, Effect, EffectSink, ExecutionPhase,
    FrameOutputs, PcmBatch, RunControl, RunOutcome, VideoOut, lynx as api,
};
use top_session::{IntegrityClaim, LynxInitialSaves, LynxLaunchError, LynxSession};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const MAILBOX: &[u8] = &[
    0x78, 0xd8, // SEI; CLD
    0x64, 0x80, // Clear the completion marker
    0xa9, b'O', 0x85, 0x81, 0xa9, b'P', 0x85, 0x82, 0xa9, 1, 0x85, 0x83, 0x18, 0xa9, 0x17, 0x69,
    0x2b, 0x85, 0x84, 0xa9, b'T', 0x8d, 0x80, 0, // Publish the marker using absolute STA
    0x80, 0xfe, // Park
    0x13, 0x37, // Unreached payload bytes
];
const TRAILER: &[u8] = &[0xaa, 0x55];
const CDL: CdlConfig = CdlConfig {
    cpus: api::CPU_MASK,
};

struct Sink;

impl AudioSink for Sink {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

impl EffectSink for Sink {
    fn stage(&mut self, _: Effect) {}
}

fn bll_image() -> Vec<u8> {
    let len = u16::try_from(10 + MAILBOX.len()).unwrap().to_be_bytes();
    let mut image = vec![0x80, 8, 2, 0, len[0], len[1], b'B', b'S', b'9', b'3'];
    image.extend_from_slice(MAILBOX);
    image.extend_from_slice(TRAILER);
    image
}

fn boot(image: &[u8], claim: Option<IntegrityClaim>) -> Result<LynxSession, LynxLaunchError> {
    let cart = resolve(image, ResolveOptions::default()).unwrap();
    LynxSession::boot(
        &cart,
        LynxConfig::default(),
        None,
        LynxInitialSaves::default(),
        claim,
        INSTANCE,
    )
}

fn run_field(session: &mut LynxSession) {
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut Sink,
        effects: &mut Sink,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
}

#[test]
fn probe_exports_cdl_and_symbols_without_changing_canonical_state() {
    let image = bll_image();
    let mut plain = boot(&image, None).unwrap();
    let mut observed = boot(&image, None).unwrap();
    assert_eq!(
        observed.probe().unwrap().cdl_export_source(),
        Err(DebugError::Unavailable)
    );
    observed
        .add_lyxass_symbols("mailbox.sym", "Start = $0200")
        .unwrap();
    observed
        .probe()
        .unwrap()
        .set_cdl_logging(Some(CDL))
        .unwrap();

    run_field(&mut plain);
    run_field(&mut observed);
    let probe = observed.probe().unwrap();
    assert_eq!(
        probe.cdl_read(api::DRAM, 0x0200, 1).unwrap(),
        [CdlFlags::CODE]
    );
    let mut mailbox = [0; 5];
    probe.peek(api::DRAM, 0x80, &mut mailbox).unwrap();
    assert_eq!(mailbox, [b'T', b'O', b'P', 1, 0x42]);
    let source = probe.cdl_export_source().unwrap();
    assert_eq!(source, observed.cdl_export_source().unwrap());
    for line in [
        "sym_Start:\n    SEI",
        "    STZ $80",
        "    STA a:$0080",
        "    BRA loc_021C",
        ".byte $13, $37 ; unreached",
        ".segment \"BLLTAIL\"\n    .byte $AA, $55",
    ] {
        assert!(source.contains(line), "{line:?} missing from\n{source}");
    }
    assert_eq!(observed.cut(), plain.cut());
    assert!(observed.digests().is_some());
    assert_eq!(observed.digests(), plain.digests());
    assert_eq!(observed.state_hash().unwrap(), plain.state_hash().unwrap());
    observed.probe().unwrap().set_cdl_logging(None).unwrap();
    assert_eq!(observed.cdl_export_source(), Err(DebugError::Unavailable));
}

#[test]
fn bll_media_cannot_be_launched_under_any_integrity_claim() {
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert!(matches!(
            boot(&bll_image(), Some(claim)),
            Err(LynxLaunchError::Machine(LynxError::ClaimRefused { .. }))
        ));
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let count = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = env::temp_dir().join(format!("topemu-lynx-cdl-{}-{count}", process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("create {}: {error}", dir.display()),
            }
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tools_available() -> bool {
    ["ca65", "ld65"].iter().all(|tool| {
        Command::new(tool)
            .arg("-V")
            .output()
            .is_ok_and(|out| out.status.success())
    })
}

fn assemble(dir: &Path, source: &str, config: &str) -> Vec<u8> {
    fs::write(dir.join("test.s"), source).unwrap();
    fs::write(dir.join("test.cfg"), config).unwrap();
    for (tool, args) in [
        ("ca65", &["-o", "test.obj", "test.s"][..]),
        (
            "ld65",
            &["-C", "test.cfg", "-o", "test.bin", "test.obj"][..],
        ),
    ] {
        let out = Command::new(tool)
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{tool} failed:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    fs::read(dir.join("test.bin")).unwrap()
}

fn exported_config(source: &str) -> String {
    use std::fmt::Write as _;

    let mut config = String::new();
    for line in source
        .lines()
        .filter_map(|line| line.strip_prefix("; ld65 | "))
    {
        writeln!(config, "{line}").unwrap();
    }
    config
}

#[test]
fn project_mailbox_and_synthetic_bll_round_trip_with_cc65() {
    if !tools_available() {
        eprintln!("ca65 / ld65 round-trip skipped because tools are unavailable on PATH");
        return;
    }
    let dir = TempDir::new();
    let mailbox = include_str!("../../../testroms/lynx/mailbox.s");
    let config = include_str!("../../../testroms/lynx/bll.cfg");
    let fixture = assemble(&dir.0, mailbox, config);
    let mut session = boot(&fixture, None).unwrap();
    session.probe().unwrap().set_cdl_logging(Some(CDL)).unwrap();
    run_field(&mut session);
    let source = session.probe().unwrap().cdl_export_source().unwrap();
    assert!(source.contains("BRA loc_041B"), "{source}");
    assert_eq!(assemble(&dir.0, &source, config), fixture);

    let synthetic = bll_image();
    let mut session = boot(&synthetic, None).unwrap();
    session.probe().unwrap().set_cdl_logging(Some(CDL)).unwrap();
    run_field(&mut session);
    let source = session.cdl_export_source().unwrap();
    assert_eq!(
        assemble(&dir.0, &source, &exported_config(&source)),
        synthetic
    );
}

#[test]
fn cartridge_export_preserves_the_header_and_serial_rom_coverage() {
    let mut image = vec![0; 64 + 0x4ab];
    image[..10].copy_from_slice(b"LYNX\x00\x04\x00\x00\x01\x00");
    image[64] = 0x99;
    image[64 + 0x400] = 0x66;
    let cart = resolve(&image, ResolveOptions::default()).unwrap();

    // Read one byte from the cartridge's reset position, then park.
    let mut boot_rom = [0; 512];
    boot_rom[..5].copy_from_slice(&[0xad, 0xb2, 0xfc, 0x80, 0xfe]);
    boot_rom[0x1fc..0x1fe].copy_from_slice(&0xfe00_u16.to_le_bytes());
    let mut session = LynxSession::boot(
        &cart,
        LynxConfig::default(),
        Some(LynxBoot::synthetic(boot_rom)),
        LynxInitialSaves::default(),
        None,
        INSTANCE,
    )
    .unwrap();
    session.probe().unwrap().set_cdl_logging(Some(CDL)).unwrap();
    run_field(&mut session);

    let probe = session.probe().unwrap();
    assert_eq!(
        probe.cdl_read(api::CART_ROM, 0, 1).unwrap(),
        [CdlFlags::DATA_READ]
    );
    let source = probe.cdl_export_source().unwrap();
    assert!(source.contains(".segment \"EXEHDR\"\n    .byte $4C, $59, $4E, $58"));
    assert!(source.contains("Bank 0, page $01, ROM offset $000400\n    .byte $66"));
    assert!(source.contains("contains cartridge data reads or writes"));
    if tools_available() {
        let dir = TempDir::new();
        assert_eq!(assemble(&dir.0, &source, &exported_config(&source)), image);
    }
}
