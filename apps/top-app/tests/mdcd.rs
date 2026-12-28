// SPDX-License-Identifier: MPL-2.0
//! Authored cartridge, sub-CPU program, CD-DA and firmware stand-ins, plus
//! an opt-in field comparison with a locally supplied BIOS.
use std::{fs, num::NonZeroU64, path::Path, process::Command};
use top_core::{
    Board, CdBios, CdBiosStatus, CdModel, CdRegion, CdToc, MdCd, MdOptions, Mode1Config, Play,
    System, Time,
    av::{FieldWriter, PixelCode, SourceLine, SourceSpan, audio_digest},
};
use top_host_api::{
    CoreSession, ExecutionPhase, FrameOutputs, ResetKind, RunControl, RunOutcome, StateContext,
    StateError, StateSink, StateSource, VideoOut,
};
use top_runtime::{MdCdLaunch, build_mdcd_session};
use top_session::{Format, FrameDigests, MdSettings, NativeSession};

#[test]
fn headless_cd_refuses_an_sms_extension_with_automatic_system_selection() {
    let dir = tempfile::tempdir().unwrap();
    // Valid native MD bytes must still go through the filename guard.
    let rom = dir.path().join("cart.sms");
    fs::write(&rom, cartridge()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_topemu"))
        .env("TOP_DATA_DIR", dir.path())
        .arg("--headless-cd")
        .arg(&rom)
        .arg("-")
        .arg(dir.path().join("bios.bin"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("A companion CD requires a Mega Drive cartridge.")
    );
}

#[test]
fn no_disc_trace_cli_runs_exactly_the_requested_fields() {
    let dir = tempfile::tempdir().unwrap();
    let bios = dir.path().join("authored.bin");
    let mut bytes = vec![0; top_core::CD_BIOS_LEN];
    bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    bytes[0x70..0x72].copy_from_slice(&[0xff, 0xff]);
    bytes[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
    fs::write(&bios, bytes).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_topemu"))
        .current_dir(dir.path())
        .env("TOP_DATA_DIR", dir.path())
        .arg("--headless-mega-cd")
        .arg(&bios)
        .arg("2")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let transcript: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(transcript["frames"].as_array().unwrap().len(), 2);
    assert_eq!(transcript["window_attempts"], 0);
    assert_eq!(transcript["audio_device_attempts"], 0);
    let prepared =
        top_runtime::mdcd::NoDiscMedia::prepare(&MdSettings::default(), &bios, false).unwrap();
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .any(|line| line == prepared.launch_line())
    );
    assert!(!dir.path().join("Saves/mega-cd-usa.brm").exists());
}

#[test]
fn l8_stock_headless_no_disc_usa() {
    regional_no_disc_launch("usa", CdRegion::Usa);
}

#[test]
fn l8_stock_headless_no_disc_europe() {
    regional_no_disc_launch("europe", CdRegion::Europe);
}

#[test]
fn l8_stock_headless_no_disc_japan() {
    regional_no_disc_launch("japan", CdRegion::Japan);
}

#[test]
fn europe_bios_pad_input_changes_the_display_with_or_without_audio_cd() {
    use sha2::Digest;
    use top_host_api::{HostEvent, HostEventKind};
    use top_runtime::{input::Button, mdcd::NoDiscMedia};

    let Some(bios) = std::env::var_os("TOP_MCD_EUROPE_BIOS").map(std::path::PathBuf::from) else {
        return;
    };
    if !bios.is_file() {
        return;
    }
    assert_eq!(
        format!("{:x}", sha2::Sha256::digest(fs::read(&bios).unwrap())),
        "16735df92fcc1d0fc6a1eced244867e95281c5006340926082b74e363e073dc4"
    );
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("audio.cue");
    fs::write(
        &cue,
        b"FILE \"audio.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
    )
    .unwrap();
    fs::write(dir.path().join("audio.bin"), vec![0; 2352 * 75 * 12]).unwrap();

    let mut settings = MdSettings::default();
    settings.set_cd_region(CdRegion::Europe);
    let empty = NoDiscMedia::prepare(&settings, &bios, false).unwrap();
    let audio_cd = empty
        .clone()
        .with_discs(
            &cue,
            &top_content::ImportOptions::new(),
            &top_content::StreamOptions::default(),
        )
        .unwrap();
    for media in [empty, audio_cd] {
        let mut session = media.session(None).unwrap();
        for _ in 0..1200 {
            field(&mut session);
        }
        let checkpoint = save(&mut session, StateContext::SameBinary);
        let mut run = |with_input| {
            session
                .load_state(StateContext::SameBinary, StateSource::Bytes(&checkpoint))
                .unwrap();
            (0..80)
                .map(|index| {
                    if with_input
                        && let Some(buttons) = match index {
                            0 => Some(1 << Button::Start as u8),
                            20 => Some(1 << Button::Down as u8),
                            40 => Some(1 << Button::Y as u8), // MD A
                            8 | 28 | 48 => Some(0),
                            _ => None,
                        }
                    {
                        session
                            .push_event(HostEvent {
                                at: Some(session.cut()),
                                kind: HostEventKind::Pad { port: 0, buttons },
                            })
                            .unwrap();
                    }
                    field(&mut session);
                    session.digests().map(|d| d.vid2)
                })
                .collect::<Vec<_>>()
        };
        let control = run(false);
        let pressed = run(true);
        assert!(
            control
                .into_iter()
                .zip(pressed)
                .any(|(a, b)| matches!((a, b), (Some(a), Some(b)) if a != b)),
            "{}: input never changed a complete field",
            media.short_status()
        );
    }
}

/// `TOP_MCD_BIOS_DIR` holds 128 KiB images named by the player. Each one boots
/// with an empty tray, an audio CD and an authored data disc, with Start
/// pressed, and must not look for a 32X.
#[test]
fn no_retail_firmware_looks_for_a_32x() {
    use sha2::Digest as _;
    let Some(folder) = std::env::var_os("TOP_MCD_BIOS_DIR") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut sector = vec![0; 2048];
    sector[..14].copy_from_slice(b"SEGADISCSYSTEM");
    fs::write(dir.path().join("data.iso"), sector.repeat(75 * 10)).unwrap();
    fs::write(
        dir.path().join("audio.cue"),
        b"FILE \"audio.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
    )
    .unwrap();
    fs::write(dir.path().join("audio.bin"), vec![0; 2352 * 75 * 12]).unwrap();
    let images: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            // The LaserActive's firmware needs its own board.
            let bytes = fs::read(path).unwrap();
            bytes.len() == top_core::CD_BIOS_LEN && !bytes[0x120..].starts_with(b"MEGA-LD")
        })
        .collect();
    assert!(!images.is_empty());
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(bios) =
                    images.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let searches =
                        [None, Some("audio.cue"), Some("data.iso")].map(|name: Option<&str>| {
                            let disc = name.map(|name| dir.path().join(name));
                            searches_for_a_32x(bios, disc.as_deref())
                        });
                    let hash = sha2::Sha256::digest(fs::read(bios).unwrap());
                    println!("{hash:x}: no disc, audio CD, data disc: {searches:?}");
                    assert_eq!(searches, [0; 3], "{}", bios.display());
                }
            });
        }
    });
    println!("{} firmware images", images.len());
}

fn searches_for_a_32x(bios: &Path, disc: Option<&Path>) -> usize {
    use top_host_api::{Effect, EffectKind, HostEvent, HostEventKind};
    use top_runtime::{input::Button, mdcd::NoDiscMedia};

    struct Sought(usize);
    impl top_host_api::EffectSink for Sought {
        fn stage(&mut self, effect: Effect) {
            self.0 += usize::from(effect.kind == EffectKind::X32Sought);
        }
    }
    let mut settings = MdSettings::default();
    settings.set_cd_region(match fs::read(bios).unwrap()[0x1f0] {
        b'E' => CdRegion::Europe,
        b'J' => CdRegion::Japan,
        _ => CdRegion::Usa,
    });
    let mut media = NoDiscMedia::prepare(&settings, bios, false).unwrap();
    if let Some(disc) = disc {
        media = media
            .with_discs(
                disc,
                &top_content::ImportOptions::new(),
                &top_content::StreamOptions::default(),
            )
            .unwrap();
    }
    let mut session = media.session(None).unwrap();
    let mut sought = Sought(0);
    let quiet = RunControl {
        video: false,
        audio: false,
        ..RUN
    };
    // Twenty seconds: the start-up test, the logo, and the control panel.
    for index in 0..1200 {
        if index >= 600 && matches!(index % 150, 0 | 10) {
            let buttons = u16::from(index % 150 == 0) << Button::Start as u8;
            session
                .push_event(HostEvent {
                    at: Some(session.cut()),
                    kind: HostEventKind::Pad { port: 0, buttons },
                })
                .unwrap();
        }
        let mut outputs = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Audio::default(),
            effects: &mut sought,
        };
        assert_eq!(
            session.run_frame(quiet, &mut outputs),
            RunOutcome::FrameDone
        );
    }
    sought.0
}

fn regional_no_disc_launch(name: &str, region: CdRegion) {
    let dir = tempfile::tempdir().unwrap();
    let bios = dir.path().join("authored.bin");
    let mut bytes = vec![0; top_core::CD_BIOS_LEN];
    bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    bytes[0x70..0x72].copy_from_slice(&[0xff, 0xff]);
    bytes[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
    fs::write(&bios, bytes).unwrap();
    let mut settings = MdSettings::default();
    settings.set_cd_region(region);
    let expected = top_runtime::mdcd::NoDiscMedia::prepare(&settings, &bios, false)
        .unwrap()
        .launch_line();
    // Only the requested slot exists. A fallback to USA must fail for JP/EU.
    let mut config = top_runtime::config::Config::default();
    config
        .bios
        .insert(format!("mega_cd_{name}"), bios.to_str().unwrap().into());
    // Explicit region wins even over the opposite configured video standard.
    config.options.insert(
        "md_region".into(),
        if region == CdRegion::Europe {
            "ntsc"
        } else {
            "pal"
        }
        .into(),
    );
    fs::write(
        dir.path().join("config.toml"),
        toml::to_string(&config).unwrap(),
    )
    .unwrap();
    let script = dir.path().join("launch.json");
    for explicit in [false, true] {
        let mut open = serde_json::json!({"op": "open_mega_cd", "region": name});
        if explicit {
            open["bios"] = serde_json::json!(bios);
        }
        fs::write(
            &script,
            serde_json::to_vec(&serde_json::json!({
                "config": "config.toml",
                "commands": [open, {"op": "play", "fields": 2}, {"op": "quit"}]
            }))
            .unwrap(),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_topemu"))
            .current_dir(dir.path())
            .env("TOP_DATA_DIR", dir.path())
            .args(["--headless", "--script"])
            .arg(&script)
            .output()
            .unwrap();
        assert_regional_no_disc_output(&output, &expected);
    }
    let output = Command::new(env!("CARGO_BIN_EXE_topemu"))
        .current_dir(dir.path())
        .env("TOP_DATA_DIR", dir.path())
        .arg("--headless-mega-cd")
        .arg(&bios)
        .args(["2", "--region", name])
        .output()
        .unwrap();
    assert_regional_no_disc_output(&output, &expected);
    assert!(
        !dir.path()
            .join(format!("Saves/mega-cd-{name}.brm"))
            .exists()
    );
}

fn assert_regional_no_disc_output(output: &std::process::Output, expected: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.lines().any(|line| line == expected), "{stderr}");
    let transcript: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(transcript["frames"].as_array().unwrap().len(), 2);
    assert_eq!(transcript["window_attempts"], 0);
    assert_eq!(transcript["audio_device_attempts"], 0);
}

fn write_word(code: &mut Vec<u16>, value: u16, address: u32) {
    let [a, b, c, d] = address.to_be_bytes();
    code.extend([
        0x33fc,
        value,
        u16::from_be_bytes([a, b]),
        u16::from_be_bytes([c, d]),
    ]);
}

fn cartridge() -> Vec<u8> {
    // Sub enables the drive, requests PLAY 00:02:00, waits for the audio
    // flag, then fades to 1/4 gain. Both CPUs finally STOP with IRQs masked.
    let mut sub = vec![0x0007, 0xfff0, 0, 8];
    for (offset, value) in [
        (0x36, 4),
        (0x42, 0x0300),
        (0x44, 0),
        (0x46, 2),
        (0x48, 0),
        (0x4a, 10),
    ] {
        write_word(&mut sub, value, 0xff_8000 + offset);
    }
    sub.extend([0x0839, 0, 0x00ff, 0x8036, 0x66f6]); // BTST #0,$ff8036 (DATA); BNE
    write_word(&mut sub, 0x1000, 0xff_8034);
    sub.extend([0x4e72, 0x2700]);
    let mut main = Vec::new();
    for (i, word) in sub.into_iter().enumerate() {
        write_word(&mut main, word, 0x42_0000 + 2 * u32::try_from(i).unwrap());
    }
    main.extend([0x13fc, 1, 0x00a1, 0x2001, 0x4e72, 0x2700]); // release Sub reset
    let mut rom = vec![0u8; 0x800];
    rom[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    for (dst, word) in rom[0x200..].as_chunks_mut::<2>().0.iter_mut().zip(main) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    rom
}

fn pack(dir: &Path) {
    fs::write(dir.join("cart.md"), cartridge()).unwrap();
    fs::write(
        dir.join("cart.CUE"),
        "FILE \"audio.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
    )
    .unwrap();
    let pair = [0x00, 0x40, 0x00, 0xc0]; // +16384 / -16384, little endian
    fs::write(dir.join("audio.bin"), pair.repeat(588 * 32)).unwrap();
    fs::write(dir.join("stand-in.bin"), vec![0u8; top_core::CD_BIOS_LEN]).unwrap();
}

fn launch(dir: &Path) -> NativeSession<MdCd> {
    build_mdcd_session(MdCdLaunch {
        settings: &MdSettings::default(),
        rom: &cartridge(),
        format: Format::Raw,
        tmss: Box::default(),
        svp_path: None,
        save: None,
        cue: &dir.join("cart.CUE"),
        streaming: &top_content::StreamOptions::default(),
        bios: &dir.join("stand-in.bin"),
        instance: NonZeroU64::MIN,
    })
    .unwrap()
    .session
}

fn direct(toc: CdToc, bios_byte: u8) -> System<MdCd> {
    let bios = CdBios::new(
        vec![bios_byte; top_core::CD_BIOS_LEN].into(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    System::load_mode1(
        Mode1Config {
            board: Board::EARLY_NTSC,
            options: MdOptions::default(),
            bios,
            toc,
            phase: 0,
            drive_phase: 0,
            strict: false,
            word: top_core::WordRamProfile::default(),
        },
        &cartridge(),
        Format::Raw,
        Box::default(),
        &[],
        None,
        NonZeroU64::new(2).unwrap(),
    )
    .unwrap()
}

#[derive(Default)]
struct Audio(Vec<[i16; 2]>);
impl top_core::av::AudioSink for Audio {
    fn push(&mut self, pcm: top_core::av::PcmBatch<'_>) {
        self.0.extend_from_slice(pcm.frames);
    }
}
impl top_host_api::AudioSink for Audio {
    fn push(&mut self, pcm: top_host_api::PcmBatch<'_>) {
        self.0.extend_from_slice(pcm.frames);
    }
}
struct Effects;
impl top_host_api::EffectSink for Effects {
    fn stage(&mut self, _: top_host_api::Effect) {
        unreachable!()
    }
}
const RUN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

fn field(session: &mut dyn CoreSession) -> Audio {
    let mut audio = Audio::default();
    let mut outputs = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut Effects,
    };
    assert_eq!(session.run_frame(RUN, &mut outputs), RunOutcome::FrameDone);
    assert!(matches!(outputs.video, VideoOut::Software(_)));
    audio
}
#[derive(Default)]
struct Bytes(Vec<u8>);
impl StateSink for Bytes {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}
fn save(session: &mut dyn CoreSession, ctx: StateContext) -> Vec<u8> {
    let mut bytes = Bytes::default();
    session.save_state(ctx, &mut bytes).unwrap();
    bytes.0
}

fn assert_audio_phases(levels: &[Vec<i32>]) {
    assert!(
        levels[1..7].iter().flatten().all(|&v| v == 0),
        "seek should be silent"
    );
    let peak = levels.iter().flatten().max().copied().unwrap();
    let steady = *levels.last().unwrap().last().unwrap();
    assert!(
        steady > 0 && peak >= 3 * steady,
        "expected positive stereo separation after fade, peak={peak}, steady={steady}"
    );
    assert!(
        levels
            .iter()
            .any(|samples| samples.last().is_some_and(|&v| v > steady + 1 && v < peak)),
        "a restored field boundary must bisect the fade"
    );
}

#[test]
fn host_matches_direct_core_and_restores_seek_fade_and_stream() {
    let scratch = tempfile::tempdir().unwrap();
    pack(scratch.path());
    let disc = top_content::import_cue(
        &scratch.path().join("cart.CUE"),
        &top_content::ImportOptions::new(),
    )
    .unwrap();
    let mut reference = direct(disc.toc().clone(), 0);
    // Match the default session's VA3 response on the MD sources.
    // CD-DA joins downstream, so the stereo fade stays independent.
    reference.set_board_filter(top_core::MdBoardFilter::COMMON);
    let mut session = launch(scratch.path());
    assert_eq!(
        session.mounted_media().fingerprint,
        reference.cd_media_digest()
    );
    assert_eq!(
        session.mounted_media().profile,
        Some(top_core::MSU_MD_NONSTRICT_PROFILE)
    );
    let mut slot = reference.slot();
    let (mut scratch, mut cache) = reference.hash_tools();
    let mut lines = vec![SourceLine::default(); 322];
    let mut spans = vec![SourceSpan::default(); 140_000];
    let mut codes = vec![PixelCode(0); 140_000];
    let mut levels = Vec::new();
    for index in 0..15 {
        let interval = reference.predict_field().unwrap();
        let first = reference.audio_position();
        let end = Time::md(interval.end);
        let mut video = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        let mut audio = Audio::default();
        // Independent core run split at a non-field cut.
        for cut in [Time::md(reference.cut().edge + 37), end] {
            assert_eq!(
                reference.run_cd_with_sinks(&mut Play, cut, &mut slot, &mut video, &mut audio),
                top_core::RunOutcome::Reached(cut)
            );
        }
        let raster = video.finish(reference.field_info(index, interval));
        assert_eq!(field(&mut session).0, audio.0);
        assert_eq!(session.cut(), end);
        let expected = reference.state_hash(&mut scratch, &mut cache).unwrap();
        assert_eq!(session.state_hash().unwrap(), expected);
        assert_eq!(
            session.digests(),
            Some(FrameDigests {
                vid2: raster.digest().unwrap(),
                aud1: audio_digest(first, &audio.0).unwrap()
            })
        );
        levels.push(
            audio
                .0
                .iter()
                .map(|p| i32::from(p[0]) - i32::from(p[1]))
                .collect::<Vec<_>>(),
        );
        let context = if index % 2 == 0 {
            StateContext::File
        } else {
            StateContext::SameBinary
        };
        let state = save(&mut session, context);
        // Replace a different cut. The next field has to reproduce the uninterrupted core.
        session.reset(ResetKind::Soft).unwrap();
        session
            .load_state(context, StateSource::Bytes(&state))
            .unwrap();
        assert_eq!(session.state_hash().unwrap(), expected);
    }
    assert_audio_phases(&levels);
    session.reset(ResetKind::Soft).unwrap();
    reference.submit_soft_reset(reference.cut()).unwrap();
    let target = Time::md(reference.predict_field().unwrap().end);
    // The restarted Main tries to upload while Sub still owns PRG RAM.
    // The session must preserve H1's unsupported access and its exact cut.
    let top_core::RunOutcome::UnknownHardware { cut, evidence } =
        reference.run_until(&mut Play, target, &mut slot)
    else {
        panic!("expected PRG RAM contention");
    };
    assert!(evidence.contains("U-0023"));
    let RunOutcome::Stopped(stop) = session.run_frame(
        RUN,
        &mut FrameOutputs {
            video: VideoOut::None,
            audio: &mut Audio::default(),
            effects: &mut Effects,
        },
    ) else {
        panic!("missing hardware stop");
    };
    assert_eq!(stop.cut, cut);
    assert_eq!(session.cut(), cut);
    assert_eq!(stop.field_target, target);
    assert!(!stop.field_finalized);
    assert_eq!(
        stop.device_errors[0].diagnostics,
        [top_host_api::Diagnostic::Evidence(evidence)]
    );
    assert_eq!(
        session.state_hash().unwrap(),
        reference.state_hash(&mut scratch, &mut cache).unwrap()
    );
}

#[test]
fn mismatched_media_refuse_every_state_representation_transactionally() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let disc = top_content::import_cue(
        &dir.path().join("cart.CUE"),
        &top_content::ImportOptions::new(),
    )
    .unwrap();
    let mut source = launch(dir.path());
    field(&mut source);
    assert!(source.levels().is_none());
    assert_eq!(
        source.reset(ResetKind::PowerOn),
        Err(top_host_api::EventError::Unsupported)
    );
    let unbound = CdToc::new(disc.toc().tracks().into(), disc.toc().lead_out()).unwrap();
    assert!(matches!(
        NativeSession::new_cd(direct(unbound, 0)),
        Err(top_core::CdLoadError::MissingDiscFingerprint)
    ));
    let slot = source.save_slot("track one").unwrap();
    assert_eq!(
        top_session::inspect_slot(&slot, &mut top_session::Directory::try_new(1024).unwrap())
            .unwrap()
            .label,
        "track one"
    );
    let images =
        [StateContext::File, StateContext::SameBinary].map(|ctx| (ctx, save(&mut source, ctx)));
    let mut changed = disc.fingerprint();
    changed[0] ^= 1;
    for (toc, bios) in [
        (disc.toc().clone().with_fingerprint(changed), 0),
        (disc.toc().clone(), 1),
    ] {
        let mut other = NativeSession::new_cd(direct(toc, bios)).unwrap();
        let before = other.state_hash().unwrap();
        assert_eq!(
            other.load_slot(&slot).unwrap_err(),
            StateError::Incompatible
        );
        for (ctx, bytes) in &images {
            assert_eq!(
                other.load_state(*ctx, StateSource::Bytes(bytes)),
                Err(StateError::Incompatible)
            );
        }
        assert_eq!(other.cut(), Time::md(0));
        assert_eq!(other.state_hash().unwrap(), before);
    }
    assert_eq!(
        source.memory_region(top_core::MdMemoryRegion::WorkRam),
        Some(direct(disc.toc().clone(), 0).work_ram())
    );
    let at_slot = source.state_hash().unwrap();
    field(&mut source);
    let later = source.state_hash().unwrap();
    source.load_slot(&slot).unwrap();
    assert_eq!(source.state_hash().unwrap(), at_slot);
    assert!(source.load_slot(&slot[..slot.len() / 2]).is_err());
    assert_eq!(source.state_hash().unwrap(), at_slot);
    source.undo_load().unwrap();
    assert_eq!(source.state_hash().unwrap(), later);
    assert!(source.probe().is_some() && source.caps().probe);
    assert!(source.memory().descriptors().is_empty());
    assert!(source.run_ahead_depth().is_none());
    assert_eq!(source.rewind(1), Err(StateError::Unsupported));
}

#[test]
fn headless_cd_starts_with_explicit_or_same_stem_cue() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    for cue in ["cart.CUE", "-"] {
        let result = Command::new(env!("CARGO_BIN_EXE_topemu"))
            .env("TOP_DATA_DIR", dir.path())
            .current_dir(dir.path())
            .args(["--headless-cd", "cart.md", cue, "stand-in.bin", "1"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(top_core::MSU_MD_NONSTRICT_PROFILE)
        );
        let transcript: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert!(
            transcript["frames"][0]["vid2"].is_string()
                && transcript["frames"][0]["aud1"].is_string()
        );
        assert_eq!(transcript["window_attempts"], 0);
        assert_eq!(transcript["audio_device_attempts"], 0);
    }
}

#[test]
fn discovery_checks_only_direct_companion_paths() {
    let dir = tempfile::tempdir().unwrap();
    let rom = dir.path().join("cart.md");
    assert_eq!(top_runtime::companion_cue(&rom).unwrap(), None);
    let first = dir.path().join("cart.cue");
    fs::write(&first, []).unwrap();
    assert_eq!(
        top_runtime::companion_cue(&rom).unwrap(),
        Some(first.clone())
    );
    let alternate = dir.path().join("CART.CUE");
    if !alternate.exists() {
        fs::write(alternate, []).unwrap();
        assert_eq!(top_runtime::companion_cue(&rom).unwrap(), Some(first));
    }
}

#[test]
fn load_at_drive_cut_preserves_input_time_and_discards_partial_output() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let disc = top_content::import_cue(
        &dir.path().join("cart.CUE"),
        &top_content::ImportOptions::new(),
    )
    .unwrap();
    let mut system = direct(disc.toc().clone(), 0);
    let cut = Time::drive(137);
    assert_eq!(
        system.run_until(&mut Play, cut, &mut system.slot()),
        top_core::RunOutcome::Reached(cut)
    );
    let tick = system.next_md_tick();
    assert_ne!(tick.edge, cut.edge);
    let mut buf = vec![0; system.cd_positional_len()];
    system
        .encode_cd(&mut buf, &mut system.state_scratch())
        .unwrap();
    let mut session = launch(dir.path());
    session
        .load_state(StateContext::SameBinary, StateSource::Bytes(&buf))
        .unwrap();
    assert_eq!(session.cut(), cut);
    session
        .push_event(top_host_api::HostEvent {
            at: Some(cut),
            kind: top_host_api::HostEventKind::Pad {
                port: 0,
                buttons: 1,
            },
        })
        .unwrap();
    system
        .submit_input(
            tick,
            top_core::PortId::One,
            top_core::InputEvent::Pad(top_core::buttons::B),
        )
        .unwrap();
    let target = Time::md(system.predict_field().unwrap().end);
    field(&mut session);
    assert_eq!(session.cut(), target);
    assert!(session.digests().is_none() && !session.slot_ready());
    assert_eq!(
        system.run_until(&mut Play, target, &mut system.slot()),
        top_core::RunOutcome::Reached(target)
    );
    let (mut scratch, mut cache) = system.hash_tools();
    assert_eq!(
        session.state_hash().unwrap(),
        system.state_hash(&mut scratch, &mut cache).unwrap()
    );
    field(&mut session);
    assert!(session.digests().is_some() && session.slot_ready());
}

#[test]
fn plain_md_ignores_even_an_unreadable_companion() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let script = dir.path().join("plain.json");
    fs::write(&script,r#"{"commands":[{"op":"open","rom":"cart.md"},{"op":"play","fields":2},{"op":"save","path":"plain.state"},{"op":"quit"}]}"#).unwrap();
    let run = || {
        let output = Command::new(env!("CARGO_BIN_EXE_topemu"))
            .env("TOP_DATA_DIR", dir.path())
            .args(["--headless", "--script"])
            .arg(&script)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        (
            output.stdout,
            fs::read(dir.path().join("plain.state")).unwrap(),
        )
    };
    let first = run();
    fs::write(dir.path().join("cart.CUE"), "invalid cue").unwrap();
    assert_eq!(first, run());
}

#[test]
fn regional_bram_absence_raw_import_export_and_atomic_save_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let script = dir.path().join("bram.json");
    let run = |commands: &str| {
        fs::write(&script, format!(r#"{{"commands":{commands}}}"#)).unwrap();
        Command::new(env!("CARGO_BIN_EXE_topemu"))
            .env("TOP_DATA_DIR", dir.path())
            .args(["--headless", "--script"])
            .arg(&script)
            .output()
            .unwrap()
    };
    let output = run(
        r#"[{"op":"open_cd","rom":"cart.md","bios":"stand-in.bin"},{"op":"export_bram","path":"blank.brm"},{"op":"quit"}]"#,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read(dir.path().join("blank.brm")).unwrap(),
        vec![0; 8192]
    );
    let regional = dir.path().join("Saves/mega-cd-usa.brm");
    assert!(!regional.exists());
    let output = run(
        r#"[{"op":"open_cd","rom":"cart.md","bios":"stand-in.bin"},{"op":"play","fields":1},{"op":"save","path":"blank.state"},{"op":"load","path":"blank.state"},{"op":"quit"}]"#,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !regional.exists(),
        "restoring untouched zero BRAM must keep an absent file absent"
    );
    let mut image = vec![0; 8192];
    image[0] = 0x5a;
    image[8191] = 0xa5;
    fs::write(dir.path().join("seed.brm"), &image).unwrap();
    let output = run(
        r#"[{"op":"open_cd","rom":"cart.md","bios":"stand-in.bin"},{"op":"import_bram","path":"seed.brm"},{"op":"export_bram","path":"export.brm"},{"op":"quit"}]"#,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(&regional).unwrap(), image);
    assert_eq!(fs::read(dir.path().join("export.brm")).unwrap(), image);
    let output = run(
        r#"[{"op":"open_cd","rom":"cart.md","bios":"stand-in.bin"},{"op":"export_bram","path":"reload.brm"},{"op":"quit"}]"#,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read(dir.path().join("reload.brm")).unwrap(), image);
    // A replacement must read the import committed by the paused previous owner.
    let output = run(
        r#"[{"op":"open_cd","rom":"cart.md","bios":"stand-in.bin"},{"op":"import_bram","path":"blank.brm"},{"op":"open_cd","rom":"cart.md","bios":"stand-in.bin"},{"op":"export_bram","path":"reopened.brm"},{"op":"import_bram","path":"seed.brm"},{"op":"quit"}]"#,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read(dir.path().join("reopened.brm")).unwrap(),
        vec![0; 8192]
    );
    assert_eq!(fs::read(&regional).unwrap(), image);
    assert!(!dir.path().join("mega-cd-usa.brm").exists());
    fs::write(&regional, [0; 17]).unwrap();
    let output = run(r#"[{"op":"open_cd","rom":"cart.md","bios":"stand-in.bin"},{"op":"quit"}]"#);
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("mega-cd-usa.brm") && error.contains("17 bytes") && error.contains("8,192"),
        "{error}"
    );
    assert_eq!(fs::read(&regional).unwrap(), [0; 17]);
}

#[test]
fn mode1_battery_cartridge_and_regional_bram_write_separate_files() {
    let dir = tempfile::tempdir().unwrap();
    let cart_path = dir.path().join("cart.srm");
    let bram_path = dir.path().join(top_core::CdRegion::Usa.bram_filename());
    let mut main = Vec::new();
    for (i, word) in [
        0x0007, 0xfff0, 0, 8, 0x13fc, 0x005a, 0x00fe, 1, 0x4e72, 0x2700,
    ]
    .into_iter()
    .enumerate()
    {
        write_word(&mut main, word, 0x42_0000 + u32::try_from(i).unwrap() * 2);
    }
    main.extend([0x13fc, 1, 0x00a1, 0x2001]);
    main.extend([0x13fc, 1, 0x00a1, 0x30f1]);
    main.extend([0x13fc, 0x00a5, 0x0020, 1, 0x4e72, 0x2700]);
    let mut rom = vec![0; 0x800];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x1b0..0x1bc]
        .copy_from_slice(&[b'R', b'A', 0xf8, 0x20, 0, 0x20, 0, 1, 0, 0x20, 0x3f, 0xff]);
    for (dst, word) in rom[0x200..].as_chunks_mut::<2>().0.iter_mut().zip(main) {
        dst.copy_from_slice(&word.to_be_bytes());
    }
    let (runtime, _) = top_runtime::Runtime::spawn_with_bram(
        top_runtime::MonotonicClock::default(),
        Some(cart_path.clone()),
        Some(bram_path.clone()),
        top_runtime::RuntimeOptions::default(),
        move |save, bram| {
            let bios = CdBios::new(
                vec![0; top_core::CD_BIOS_LEN].into(),
                CdRegion::Usa,
                CdModel::Model1,
                CdBiosStatus::Candidate,
            )
            .unwrap();
            let mut session = NativeSession::new_cd(
                System::load_mode1(
                    Mode1Config {
                        board: Board::EARLY_NTSC,
                        options: MdOptions::default(),
                        bios,
                        toc: CdToc::default().with_fingerprint([1; 32]),
                        phase: 0,
                        drive_phase: 0,
                        strict: false,
                        word: top_core::WordRamProfile::default(),
                    },
                    &rom,
                    Format::Raw,
                    Box::default(),
                    &[],
                    save,
                    NonZeroU64::MIN,
                )
                .unwrap(),
            )
            .unwrap();
            if let Some(bram) = bram {
                session.load_initial_cd_bram(bram).unwrap();
            }
            Ok(session)
        },
    )
    .unwrap();
    assert!(!cart_path.exists() && !bram_path.exists());
    runtime.send(7, top_runtime::Command::RunField).unwrap();
    loop {
        if let top_runtime::Event::Command { tag: 7, result } = runtime.events().recv().unwrap() {
            result.unwrap();
            break;
        }
    }
    paused_bram_restore(&runtime, &bram_path);
    runtime.shutdown().unwrap();
    let cart = fs::read(cart_path).unwrap();
    let bram = fs::read(bram_path).unwrap();
    assert_eq!((cart.len(), bram.len()), (8192, 8192));
    assert_eq!((cart[0], bram[0]), (0xa5, 0x5a));
    assert!(bram[1..].iter().all(|&b| b == 0));
}

fn paused_bram_restore(runtime: &top_runtime::Runtime, bram_path: &Path) {
    let request = |command| {
        runtime.send(8, command).unwrap();
        loop {
            if let top_runtime::Event::Command { tag: 8, result } = runtime.events().recv().unwrap()
            {
                break result.unwrap();
            }
        }
    };
    request(top_runtime::Command::SetIntegrityMode(true));
    runtime
        .send(99, top_runtime::Command::ImportCdBram(vec![99; 8192]))
        .unwrap();
    loop {
        if let top_runtime::Event::Command { tag: 99, result } = runtime.events().recv().unwrap() {
            assert!(matches!(result, Err(top_runtime::CommandError::Debug(
                top_host_api::DebugError::IntegrityOption(message))) if message.contains("integrity mode")));
            break;
        }
    }
    request(top_runtime::Command::SetIntegrityMode(false));
    let top_runtime::Reply::State(saved) = request(top_runtime::Command::Save {
        label: "battery".into(),
    }) else {
        panic!("state");
    };
    request(top_runtime::Command::ImportCdBram(vec![42; 8192]));
    runtime.commit_save().unwrap().recv().unwrap().unwrap();
    assert_eq!(fs::read(bram_path).unwrap(), [42; 8192]);
    let cut = runtime.status().cut;
    request(top_runtime::Command::Load(saved.clone()));
    runtime.commit_save().unwrap().recv().unwrap().unwrap();
    assert_eq!(runtime.status().cut, cut);
    let backups = bram_path.parent().unwrap().join("backups");
    let backup = fs::read_dir(&backups)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(fs::read(backup).unwrap(), [42; 8192]);
    assert_eq!(fs::read(bram_path).unwrap()[0], 0x5a);
    request(top_runtime::Command::UndoLoad);
    runtime.commit_save().unwrap().recv().unwrap().unwrap();
    assert_eq!(fs::read_dir(backups).unwrap().count(), 2);
    assert_eq!(fs::read(bram_path).unwrap(), [42; 8192]);
    request(top_runtime::Command::Load(saved));
}

#[test]
fn no_disc_bram_shares_the_region_and_honors_an_explicit_file() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let mut bios = vec![0; top_core::CD_BIOS_LEN];
    bios[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    bios[0x70..0x72].copy_from_slice(&[0xff, 0xff]);
    bios[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
    fs::write(dir.path().join("no-disc.bin"), bios).unwrap();
    let script = dir.path().join("no-disc.json");
    let run = |commands: &str| {
        fs::write(&script, format!(r#"{{"commands":{commands}}}"#)).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_topemu"))
            .env("TOP_DATA_DIR", dir.path())
            .args(["--headless", "--script"])
            .arg(&script)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let image = vec![0x5a; top_core::CD_BRAM_LEN];
    fs::write(dir.path().join("seed.brm"), &image).unwrap();
    run(
        r#"[{"op":"open_mega_cd","bios":"no-disc.bin"},{"op":"export_bram","path":"blank.brm"},{"op":"quit"}]"#,
    );
    assert_eq!(
        fs::read(dir.path().join("blank.brm")).unwrap(),
        vec![0; top_core::CD_BRAM_LEN]
    );
    let regional = dir.path().join("Saves").join(CdRegion::Usa.bram_filename());
    assert!(!regional.exists());
    run(
        r#"[{"op":"open_mega_cd","bios":"no-disc.bin"},{"op":"import_bram","path":"seed.brm"},{"op":"open_cd","rom":"cart.md","bios":"stand-in.bin"},{"op":"export_bram","path":"mode1.brm"},{"op":"open_mega_cd","bios":"no-disc.bin"},{"op":"export_bram","path":"reload.brm"},{"op":"quit"}]"#,
    );
    for file in [
        regional,
        dir.path().join("mode1.brm"),
        dir.path().join("reload.brm"),
    ] {
        assert_eq!(fs::read(file).unwrap(), image);
    }
    fs::write(
        dir.path().join("picked.brm"),
        vec![0x33; top_core::CD_BRAM_LEN],
    )
    .unwrap();
    run(
        r#"[{"op":"open_mega_cd","bios":"no-disc.bin","bram":"picked.brm"},{"op":"export_bram","path":"picked-export.brm"},{"op":"import_bram","path":"blank.brm"},{"op":"quit"}]"#,
    );
    assert_eq!(
        fs::read(dir.path().join("picked-export.brm")).unwrap(),
        vec![0x33; top_core::CD_BRAM_LEN]
    );
    assert_eq!(
        fs::read(dir.path().join("picked.brm")).unwrap(),
        vec![0; top_core::CD_BRAM_LEN]
    );
}

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
struct FaultSource {
    media: CdToc,
    unavailable: AtomicBool,
}
impl top_core::FrameSource for FaultSource {
    fn identity(&self) -> [u8; 32] {
        self.media.fingerprint().unwrap()
    }
    fn media_digest(&self) -> [u8; 32] {
        self.media.media_digest()
    }
    fn read(&self, frame: u32, out: &mut top_core::Frame) -> Result<(), top_core::MediaFault> {
        if self.unavailable.load(Ordering::Relaxed) {
            return Err(top_core::MediaFault {
                frame,
                container: "generated BIN".into(),
                path: "audio.bin".into(),
                code: 23,
                reason: "injected read failure".into(),
            });
        }
        top_core::FrameSource::read(&self.media, frame, out)
    }
}

#[test]
fn frame_source_fault_reaches_the_host_and_resumes_from_a_saved_cut() {
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let disc = top_content::import_cue(
        &dir.path().join("cart.CUE"),
        &top_content::ImportOptions::new(),
    )
    .unwrap();
    let toc = disc.toc();
    let source = Arc::new(FaultSource {
        media: toc.clone(),
        unavailable: AtomicBool::new(true),
    });
    let adapted = toc.clone().with_frame_source(source.clone()).unwrap();
    let mut session = NativeSession::<MdCd>::new_cd(direct(adapted.clone(), 0)).unwrap();
    let mut reference = NativeSession::<MdCd>::new_cd(direct(toc.clone(), 0)).unwrap();
    let (stop, reference_audio) = (0..20)
        .find_map(|_| {
            let audio = field(&mut reference);
            match session.run_frame(
                RUN,
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut Audio::default(),
                    effects: &mut Effects,
                },
            ) {
                RunOutcome::FrameDone => None,
                RunOutcome::Stopped(stop) => Some((stop, audio)),
            }
        })
        .expect("guest must encounter the injected media failure");
    assert_eq!(stop.cut, session.cut());
    assert_eq!(stop.device_errors.len(), 1);
    assert_eq!(stop.device_errors[0].code, 23);
    assert_eq!(stop.device_errors[0].source, top_host_api::SourceId::MEDIA);
    let top_host_api::Diagnostic::Media {
        frame,
        container,
        path,
        reason,
    } = &stop.device_errors[0].diagnostics[0]
    else {
        panic!("lost media context");
    };
    assert!(*frame >= 150);
    assert_eq!(container, "generated BIN");
    assert_eq!(path, "audio.bin");
    assert_eq!(reason, "injected read failure");
    let expected_hash = session.state_hash().unwrap();
    let state = save(&mut session, StateContext::File);
    let mut copy = NativeSession::<MdCd>::new_cd(direct(adapted, 0)).unwrap();
    copy.load_state(StateContext::File, StateSource::Bytes(&state))
        .unwrap();
    assert_eq!(copy.cut(), stop.cut);
    assert_eq!(copy.state_hash().unwrap(), expected_hash);
    source.unavailable.store(false, Ordering::Relaxed);
    // Retry retains the captured field prefix. Loading at a cut discards it,
    // as in load_at_drive_cut_preserves_input_time_and_discards_partial_output.
    let resumed = field(&mut session);
    let tail = field(&mut copy);
    assert_eq!(resumed.0, reference_audio.0);
    assert!(resumed.0.ends_with(&tail.0));
    assert_eq!(
        session.state_hash().unwrap(),
        reference.state_hash().unwrap()
    );
    assert_eq!(copy.state_hash().unwrap(), reference.state_hash().unwrap());
    assert!(copy.digests().is_none());
    for _ in 0..3 {
        let expected = field(&mut reference).0;
        assert_eq!(field(&mut session).0, expected);
        assert_eq!(field(&mut copy).0, expected);
        assert_eq!(session.state_hash().unwrap(), copy.state_hash().unwrap());
        assert_eq!(session.digests(), copy.digests());
    }
}

#[derive(Default, Debug, Eq, PartialEq)]
struct StreamingVideo(Vec<(u16, u64, u32)>);
impl top_core::av::FrameSink for StreamingVideo {
    fn span(&mut self, span: top_core::av::Span, codes: &[PixelCode]) {
        self.0.extend(codes.iter().enumerate().map(|(i, value)| {
            (
                span.raster,
                span.start + u64::try_from(i).unwrap() * span.period,
                value.0,
            )
        }));
    }
}

#[test]
fn streaming_prefetch_play_exact_and_file_restore_match_at_exclusive_cuts() {
    use top_core::{Inspect, Silent, TableKind};
    let dir = tempfile::tempdir().unwrap();
    pack(dir.path());
    let cue = dir.path().join("cart.CUE");
    let resident = top_content::import_cue(&cue, &top_content::ImportOptions::new()).unwrap();
    let stream = |read_ahead| {
        top_content::stream_disc(
            &cue,
            &top_content::ImportOptions::new(),
            &top_content::StreamOptions {
                read_ahead,
                cache_dir: Some(dir.path().join("identities")),
                bypass_cache: false,
                preload: None,
            },
        )
        .unwrap()
    };
    let off = stream(false);
    let on = stream(true);
    let mut machines = vec![
        direct(resident.toc().clone(), 0),
        direct(off.toc().clone(), 0),
        direct(on.toc().clone(), 0),
        direct(on.toc().clone(), 0),
    ]
    .into_boxed_slice();
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    inspect.steps = core::num::NonZeroU32::MIN;
    let mut cuts = vec![0, 1, 383, 384, 385];
    for sector in 1..=20 {
        let edge = sector * 225_792;
        cuts.extend([edge - 1, edge, edge + 1]);
    }
    let mut saw_audio = false;
    for (index, edge) in cuts.into_iter().enumerate() {
        let cut = Time::drive(edge);
        let mut reference = None;
        let mut resident_file = None;
        for (i, machine) in machines.iter_mut().enumerate() {
            let mut video = StreamingVideo::default();
            let mut audio = Audio::default();
            let outcome = if i == 3 {
                machine.run_cd_with_sinks(
                    &mut inspect,
                    cut,
                    &mut machine.slot(),
                    &mut video,
                    &mut audio,
                )
            } else {
                machine.run_cd_with_sinks(
                    &mut Play,
                    cut,
                    &mut machine.slot(),
                    &mut video,
                    &mut audio,
                )
            };
            assert_eq!(outcome, top_core::RunOutcome::Reached(cut));
            saw_audio |= audio.0.iter().any(|pair| pair[0] != pair[1]);
            let (mut scratch, mut cache) = machine.hash_tools();
            let hash = machine.state_hash(&mut scratch, &mut cache).unwrap();
            if i < 3 {
                let result = (video, audio.0, hash);
                if let Some(expected) = &reference {
                    assert_eq!(&result, expected, "machine {i} cut {cut:?}");
                } else {
                    reference = Some(result);
                }
                // File restore at a non-field cut discards host caches and retains
                // the same identity across resident and both streaming policies.
                if index == 40 {
                    let mut tools = machine.cd_file_tools().unwrap();
                    if i == 0 {
                        let mut bytes = vec![0; tools.size_bound()];
                        let len = machine.save_cd_file(&mut bytes, &mut tools).unwrap();
                        bytes.truncate(len);
                        resident_file = Some(bytes);
                    }
                    machine
                        .load_cd_file(resident_file.as_ref().unwrap(), &mut tools)
                        .unwrap();
                }
            }
        }
    }
    assert!(
        saw_audio,
        "the authored guest must actually reach CD-DA playback"
    );
}

#[test]
fn shared_desktop_and_headless_media_open_accepts_a_cooked_iso() {
    let dir = tempfile::tempdir().unwrap();
    let iso = dir.path().join("authored.iso");
    fs::write(&iso, [0; 2048]).unwrap();
    let bios = dir.path().join("stand-in.bin");
    fs::write(&bios, vec![0; top_core::CD_BIOS_LEN]).unwrap();
    let media = top_runtime::mdcd::MdCdMedia::import(
        &MdSettings::default(),
        &iso,
        &bios,
        &top_content::ImportOptions::new(),
        &top_content::StreamOptions::default(),
    )
    .unwrap();
    assert_eq!(media.manifest.lead_out, 151);
    assert!(
        media
            .manifest
            .provenance
            .source_status
            .contains("Streaming")
    );
    assert_eq!(media.manifest.tracks[0].index_one, 150);
    assert!(media.manifest.tracks[0].data);
}

#[test]
fn headless_prepared_set_swaps_and_restores_an_open_tray() {
    use top_host_api::MediaControl;
    let dir = tempfile::tempdir().unwrap();
    let mut bios = vec![0; top_core::CD_BIOS_LEN];
    bios[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    bios[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
    let firmware = dir.path().join("bios.bin");
    fs::write(&firmware, bios).unwrap();
    fs::write(dir.path().join("one.iso"), [0; 2048]).unwrap();
    fs::write(dir.path().join("two.iso"), [1; 2048]).unwrap();
    let playlist = dir.path().join("set.m3u");
    fs::write(&playlist, "one.iso\ntwo.iso\n").unwrap();
    let script = dir.path().join("swap.json");
    fs::write(
        &script,
        r#"{"commands":[
        {"op":"open_disc","disc":"set.m3u","bios":"bios.bin"},
        {"op":"play","fields":1},
        {"op":"tray","open":true},{"op":"insert","index":1},
        {"op":"save","path":"open.state"},
        {"op":"tray","open":false},{"op":"play","fields":1},
        {"op":"load","path":"open.state"},
        {"op":"tray","open":false},{"op":"play","fields":1},{"op":"quit"}
    ]}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_topemu"))
        .current_dir(dir.path())
        .env("TOP_DATA_DIR", dir.path())
        .args(["--headless", "--script"])
        .arg(script)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let transcript: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(transcript["frames"].as_array().unwrap().len(), 3);
    assert_eq!(transcript["window_attempts"], 0);
    let media = top_runtime::mdcd::NoDiscMedia::prepare(&MdSettings::default(), &firmware, false)
        .unwrap()
        .with_discs(
            &playlist,
            &top_content::ImportOptions::new(),
            &top_content::StreamOptions::default(),
        )
        .unwrap();
    let mut restored = media.session(None).unwrap();
    restored
        .load_slot(&fs::read(dir.path().join("open.state")).unwrap())
        .unwrap();
    assert_eq!(
        (
            restored.ejected(),
            restored.image_index(),
            restored.image_count()
        ),
        (true, 1, 2)
    );
}

#[test]
fn shared_desktop_and_headless_media_open_accepts_chd() {
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("authored.cue");
    fs::write(dir.path().join("authored.bin"), vec![0; 17 * 2352]).unwrap();
    fs::write(
        &cue,
        "FILE authored.bin BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let path = dir.path().join("authored.chd");
    let encoded = std::process::Command::new("chdman")
        .args(["createcd", "-i"])
        .arg(&cue)
        .arg("-o")
        .arg(&path)
        .args(["-c", "cdlz,cdzl,cdfl", "-np", "1"])
        .output();
    let encoded = match encoded {
        Ok(result) => result,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // libtest captures eprintln!; write stderr directly so the skip shows.
            let _ = std::io::Write::write_all(
                &mut std::io::stderr().lock(),
                b"SKIP shared_desktop_and_headless_media_open_accepts_chd: chdman not on PATH\n",
            );
            return;
        }
        Err(error) => panic!("chdman: {error}"),
    };
    assert!(
        encoded.status.success(),
        "{}",
        String::from_utf8_lossy(&encoded.stderr)
    );
    let bios = dir.path().join("stand-in.bin");
    fs::write(&bios, vec![0; top_core::CD_BIOS_LEN]).unwrap();
    let media = top_runtime::mdcd::MdCdMedia::import(
        &MdSettings::default(),
        &path,
        &bios,
        &top_content::ImportOptions::new(),
        &top_content::StreamOptions::default(),
    )
    .unwrap();
    assert_eq!(media.manifest.lead_out, 167);
    assert_eq!(media.manifest.tracks[0].index_one, 150);
    assert!(media.manifest.tracks[0].data);
    assert!(media.manifest.provenance.source_status.contains("hunk CRC"));
    let cue = top_content::stream_disc(
        &cue,
        &top_content::ImportOptions::new(),
        &top_content::StreamOptions::default(),
    )
    .unwrap();
    assert_eq!(media.manifest.tracks, cue.manifest().tracks);
}

// Wrap the already admitted CHD so this counts emulated sector delivery only.
struct TrackedDisc {
    media: CdToc,
    frames: std::sync::Mutex<Vec<u32>>,
}

impl top_core::FrameSource for TrackedDisc {
    fn identity(&self) -> [u8; 32] {
        self.media.identity()
    }

    fn media_digest(&self) -> [u8; 32] {
        self.media.media_digest()
    }

    fn read(&self, frame: u32, out: &mut top_core::Frame) -> Result<(), top_core::MediaFault> {
        self.media.read(frame, out)?;
        self.frames.lock().unwrap().push(frame);
        Ok(())
    }
}

fn play_bios_audio_chd(region: CdRegion, bios: CdBios, toc: &CdToc) {
    use top_host_api::{HostEvent, HostEventKind};
    use top_runtime::input::Button;

    let disc = std::sync::Arc::new(TrackedDisc {
        media: toc.clone(),
        frames: std::sync::Mutex::default(),
    });
    let mut settings = MdSettings::default();
    settings.set_cd_region(region);
    let mut session = settings
        .load_disc_set(
            bios,
            false,
            NonZeroU64::MIN,
            vec![toc.clone().with_frame_source(disc.clone()).unwrap()],
            Some(0),
        )
        .unwrap();

    // Hold each press for six fields and release before the next press.
    // The Europe and Japan panels start on Stop, two positions left of Play.
    let presses: &[(usize, Button)] = match region {
        CdRegion::Usa => &[(180, Button::Y), (245, Button::Y)],
        CdRegion::Europe | CdRegion::Japan => &[
            (
                180,
                if region == CdRegion::Japan {
                    Button::Start
                } else {
                    Button::Y
                },
            ),
            (235, Button::Right),
            (247, Button::Right),
            (259, Button::Y),
        ],
    };
    for index in 0..290 {
        if let Some(buttons) = presses.iter().find_map(|&(at, button)| {
            if index == at {
                Some(1 << button as u8)
            } else if index == at + 6 {
                Some(0)
            } else {
                None
            }
        }) {
            session
                .push_event(HostEvent {
                    at: Some(session.cut()),
                    kind: HostEventKind::Pad { port: 0, buttons },
                })
                .unwrap();
        }
        field(&mut session);
    }
    disc.frames.lock().unwrap().clear();

    let mut pcm = Vec::new();
    for _ in 0..24 {
        pcm.extend(field(&mut session).0);
    }
    // A speculative interval may refetch an already seen sector.
    let mut frames = std::mem::take(&mut *disc.frames.lock().unwrap());
    frames.sort_unstable();
    frames.dedup();
    let expected = if region == CdRegion::Europe { 36 } else { 30 };
    assert!(
        (expected - 1..=expected + 2).contains(&frames.len()),
        "{region:?}: expected sustained playback, read {} distinct sectors",
        frames.len(),
    );
    assert!(
        frames.windows(2).all(|pair| pair[1] == pair[0] + 1),
        "{region:?}: playback skipped a sector",
    );
    let digest = audio_digest(0, &pcm).unwrap();
    let silence = audio_digest(0, &vec![[0; 2]; pcm.len()]).unwrap();
    assert_ne!(digest, silence, "{region:?}: silent playback");
    assert!(
        pcm.iter().any(|pair| pair[0] != pair[1]),
        "{region:?}: missing the authored stereo signal",
    );
    eprintln!(
        "{region:?}: {} consecutive CD-DA sectors, audio digest {digest:016x}",
        frames.len(),
    );
}

fn local_asset(key: &str) -> Option<std::path::PathBuf> {
    std::env::var_os(key)
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_file())
}

/// Use `--release` for the cold boot and panel navigation in each region.
#[test]
fn bios_cd_player_streams_audio_chd() {
    let Some(chd) = local_asset("TOP_MCD_AUDIO_CHD") else {
        eprintln!("SKIP bios_cd_player_streams_audio_chd: supply TOP_MCD_AUDIO_CHD");
        return;
    };
    let bioses = [
        (
            CdRegion::Usa,
            "TOP_MCD_USA_BIOS",
            "f4f315adcef9b8feb0364c21ab7f0eaf5457f3ed",
        ),
        (
            CdRegion::Europe,
            "TOP_MCD_EUROPE_BIOS",
            "f891e0ea651e2232af0c5c4cb46a0cae2ee8f356",
        ),
        (
            CdRegion::Japan,
            "TOP_MCD_JAPAN_BIOS",
            "230ebfc49dc9e15422089474bcc9fa040f2c57eb",
        ),
    ]
    .into_iter()
    .filter_map(|(region, key, sha1)| {
        let path = local_asset(key)?;
        match top_content::firmware::cd_bios(&path, region) {
            Ok((bios, dump)) if dump.sha1 == sha1 => Some((region, bios)),
            _ => {
                eprintln!("SKIP {key}: pad timings require BIOS SHA-1 {sha1}");
                None
            }
        }
    })
    .collect::<Vec<_>>();
    if bioses.is_empty() {
        eprintln!("SKIP bios_cd_player_streams_audio_chd: supply a supported regional BIOS");
        return;
    }
    let (toc, _) = top_content::stream_disc(
        &chd,
        &top_content::ImportOptions::new(),
        &top_content::StreamOptions::default(),
    )
    .unwrap()
    .into_parts();
    assert!(toc.tracks().iter().all(|track| !track.data));
    for (region, bios) in bioses {
        play_bios_audio_chd(region, bios, &toc);
    }
}

/// Exercise the retail BIOS monitor-to-correction transition through the
/// same streamed CHD and session path used by the desktop.
#[test]
fn sonic_cd_usa_loads_past_the_boot_sector() {
    use top_host_api::{HostEvent, HostEventKind};
    use top_runtime::input::Button;

    let (Some(bios_path), Some(chd)) = (
        local_asset("TOP_MCD_USA_BIOS"),
        local_asset("TOP_MCD_SONIC_USA_CHD"),
    ) else {
        eprintln!("SKIP: supply TOP_MCD_USA_BIOS and TOP_MCD_SONIC_USA_CHD");
        return;
    };
    let (bios, dump) = top_content::firmware::cd_bios(&bios_path, CdRegion::Usa).unwrap();
    if dump.sha1 != "f4f315adcef9b8feb0364c21ab7f0eaf5457f3ed" {
        eprintln!("SKIP: this boot trace requires the USA Rev B BIOS");
        return;
    }
    let (toc, manifest) = top_content::stream_disc(
        &chd,
        &top_content::ImportOptions::new(),
        &top_content::StreamOptions::default(),
    )
    .unwrap()
    .into_parts();
    let expected = [
        0xbb, 0x5e, 0x82, 0x1d, 0xe3, 0x83, 0x52, 0x12, 0xe6, 0x2c, 0x8b, 0x55, 0xf2, 0x74, 0xa1,
        0x7b, 0x76, 0x8e, 0x83, 0x52, 0xa3, 0x6b, 0x08, 0x48, 0xbe, 0xf9, 0xdc, 0x7b, 0xdf, 0x63,
        0x03, 0xa3,
    ];
    if manifest.provenance.files.first().map(|file| file.sha256) != Some(expected) {
        eprintln!("SKIP: this boot trace requires the selected Sonic CD (USA) CHD");
        return;
    }
    let disc = std::sync::Arc::new(TrackedDisc {
        media: toc.clone(),
        frames: std::sync::Mutex::default(),
    });
    let mut settings = MdSettings::default();
    settings.set_cd_region(CdRegion::Usa);
    let mut session = settings
        .load_disc_set(
            bios,
            false,
            NonZeroU64::MIN,
            vec![toc.with_frame_source(disc.clone()).unwrap()],
            Some(0),
        )
        .unwrap();
    for index in 0..420 {
        if let Some(buttons) = match index {
            300 => Some(1 << Button::Start as u8),
            306 => Some(0),
            _ => None,
        } {
            session
                .push_event(HostEvent {
                    at: Some(session.cut()),
                    kind: HostEventKind::Pad { port: 0, buttons },
                })
                .unwrap();
        }
        field(&mut session);
        if disc.frames.lock().unwrap().iter().any(|&frame| frame > 160) {
            return;
        }
    }
    panic!("BIOS never advanced past its original 148–160 boot-sector retries");
}
