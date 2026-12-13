// SPDX-License-Identifier: MPL-2.0
//! Cold-started cartridge and firmware stand-ins, generated entirely from source.
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

struct Discard;
struct StereoProbe(bool);
impl top_host_api::AudioSink for StereoProbe {
    fn push(&mut self, pcm: top_host_api::PcmBatch<'_>) {
        // The fixture drives both channels with a larger right pulse width.
        self.0 |= pcm
            .frames
            .iter()
            .any(|&[left, right]| 0 < left && left < right);
    }
}
impl top_host_api::EffectSink for Discard {
    fn stage(&mut self, _: top_host_api::Effect) {}
}

#[path = "support/s32x.rs"]
mod fixture;
use fixture::{cartridge, firmware, install};

fn script(dir: &Path, commands: &[Value]) -> Value {
    fs::write(
        dir.join("script.json"),
        json!({"config":"config.toml","commands":commands}).to_string(),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_topemu"))
        .args(["--headless", "--script"])
        .arg(dir.join("script.json"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn rgb(path: &Path) -> (usize, usize, Vec<u8>) {
    let source = std::io::BufReader::new(fs::File::open(path).unwrap());
    let mut reader = png::Decoder::new(source).read_info().unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut bytes).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgb);
    (info.width as usize, info.height as usize, bytes)
}

#[test]
fn headless_views_replay_one_field() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    install(dir);
    let mut commands = vec![
        json!({"op":"open","rom":"fixture.md","adapter":{"m68k":"m","master":"master","slave":"slave","sram":"cart.srm"}}),
        json!({"op":"play","fields":2}),
        json!({"op":"save","path":"slot.topstate"}),
    ];
    for key in [
        "composite",
        "md",
        "32x",
        "side_by_side",
        "side_by_side_composite",
    ] {
        commands.extend([
            json!({"op":"load","path":"slot.topstate"}),
            json!({"op":"video_view","view":key}),
            json!({"op":"play","fields":1}),
            json!({"op":"capture","path":format!("{key}.png")}),
            json!({"op":"screenshot","path":format!("{key}.ppm")}),
        ]);
    }
    commands.push(json!({"op":"quit"}));
    let out = script(dir, &commands);
    assert_eq!(&fs::read(dir.join("cart.srm")).unwrap()[..2], &[0xca, 0xfe]);
    let frames = out["frames"].as_array().unwrap();
    assert!(frames[2]["vid2"].is_string() && frames[2]["aud1"].is_string());
    assert!(frames[2..].iter().all(|f| f == &frames[2]));
    let composite = rgb(&dir.join("composite.png"));
    assert_eq!((composite.0, composite.1), (320, 224));
    for name in ["md", "32x", "side_by_side", "side_by_side_composite"] {
        assert_eq!(rgb(&dir.join(format!("{name}.png"))), composite);
    }
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/32x");
    let views = [
        "composite",
        "md",
        "32x",
        "side_by_side",
        "side_by_side_composite",
    ];
    // `TOP_UI_DUMP=<dir>` keeps each view's screenshot, for a person to
    // look at before it replaces a golden.
    if let Some(dump) = std::env::var_os("TOP_UI_DUMP") {
        for key in views {
            let name = format!("{key}.ppm");
            fs::copy(
                dir.join(&name),
                Path::new(&dump).join(format!("32x-{name}")),
            )
            .unwrap();
        }
    }
    for key in views {
        let (width, height, rgb) = rgb(&goldens.join(format!("{key}.png")));
        let mut ppm = format!("P6\n{width} {height}\n255\n").into_bytes();
        ppm.extend(rgb);
        let actual = fs::read(dir.join(format!("{key}.ppm"))).unwrap();
        assert_eq!(
            Sha256::digest(actual),
            Sha256::digest(ppm),
            "{key} UI golden"
        );
    }
}

#[test]
fn rejects_missing_wrong_slot_and_unidentified_bios() {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path());
    let paths = ["m", "master", "slave"].map(|slot| Some(dir.path().join(slot)));
    for index in 0..3 {
        let mut missing = paths.clone();
        missing[index] = None;
        let err = top_runtime::firmware::mars_bios(&missing).err().unwrap();
        assert!(err.to_string().contains("Settings"));
        let mut wrong = paths.clone();
        wrong[index] = paths[(index + 1) % 3].clone();
        assert!(top_runtime::firmware::mars_bios(&wrong).is_err());
    }
    fs::write(dir.path().join("master"), [0xa5; 2048]).unwrap();
    assert!(
        top_runtime::firmware::mars_bios(&paths)
            .err()
            .unwrap()
            .to_string()
            .contains("SHA-1")
    );
}

#[test]
fn strict_session_reports_the_boot_hypothesis_at_its_bus_effect() {
    use top_host_api::{
        CoreSession, Diagnostic, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut,
    };
    let mut cart = cartridge();
    // MOVE.B $A15101,D0 reads REN as the first instruction after reset.
    cart[0x200..0x206].copy_from_slice(&[0x10, 0x39, 0, 0xa1, 0x51, 1]);
    let mut settings = top_session::MdSettings::default();
    settings.select("md_strict_video", "on").unwrap();
    let mut session = settings
        .load_s32x(
            &cart,
            top_session::Format::Raw,
            Box::default(),
            firmware(),
            std::num::NonZeroU64::MIN,
            None,
        )
        .unwrap();
    let ctl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    let mut audio = StereoProbe(false);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut Discard,
    };
    let RunOutcome::Stopped(reason) = session.run_frame(ctl, &mut out) else {
        panic!("expected REN stop");
    };
    let required = top_core::VideoHacks::STRICT.with(top_core::HackId::X32ResetEnable, true);
    assert_eq!(
        reason.device_errors[0].diagnostics,
        [Diagnostic::Value(u64::from(required.bits()))]
    );
}

#[test]
fn cartridge_session_preserves_sram_and_rewinds() {
    use top_host_api::{
        CoreSession, ExecutionPhase, FrameOutputs, RunControl, RunOutcome, VideoOut,
    };
    use top_session::{Format, MdSettings, WriteAck};
    for pal in [false, true] {
        let mut settings = MdSettings::default();
        settings
            .select("md_region", if pal { "pal" } else { "ntsc" })
            .unwrap();
        let initial = vec![0x5a; 0x3000];
        let mut s = settings
            .load_s32x(
                &cartridge(),
                Format::Raw,
                Box::default(),
                firmware(),
                std::num::NonZeroU64::MIN,
                Some(&initial),
            )
            .unwrap();
        assert_eq!(s.persisted_save(), initial);
        assert_eq!(
            s.av_info().fps.denominator.get(),
            3420 * if pal { 313 } else { 262 }
        );
        assert!(s.configure_rewind(16 * 1024 * 1024, 10));
        let ctl = RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        let run = |s: &mut top_session::NativeSession<top_session::S32x>| {
            let mut stereo = StereoProbe(false);
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut stereo,
                effects: &mut Discard,
            };
            assert_eq!(s.run_frame(ctl, &mut out), RunOutcome::FrameDone);
            stereo.0
        };
        s.sample_pad(0, 1).unwrap();
        assert!(
            run(&mut s),
            "expected both PWM channels in the first field (PAL: {pal})"
        );
        assert!(
            s.pad_buttons(top_core::PortId::One)
                .is_some_and(|buttons| buttons != 0)
        );
        let frame = s.picture().unwrap();
        assert_eq!(
            frame.field.unwrap().standard,
            if pal {
                top_host_api::VideoStandard::Pal
            } else {
                top_host_api::VideoStandard::Ntsc
            }
        );
        assert_eq!(frame.height, u32::from(s.active_video_lines()));
        let write = s.save_write().unwrap().clone();
        assert_eq!(&write.pages()[0].bytes[..2], &[0xca, 0xfe]);
        s.acknowledge_save(write.id(), WriteAck::Complete);
        let native = s.native_composite().unwrap().pixels.to_vec();
        let _ = s.capture_rewind().unwrap();
        assert!(s.rewind_storage().1 <= s.positional_len() + 320 * 240 * 3 + 1024);
        let first = s.state_hash().unwrap();
        assert!(run(&mut s), "expected PWM stereo in the second field");
        let second = s.state_hash().unwrap();
        s.rewind(1).unwrap();
        assert_eq!(s.state_hash().unwrap(), first);
        assert_eq!(s.native_composite().unwrap().pixels, native);
        assert!(run(&mut s), "expected PWM stereo after rewind");
        assert_eq!(s.state_hash().unwrap(), second);
        s.reset(top_host_api::ResetKind::Soft).unwrap();
        run(&mut s);
        assert_eq!(&s.persisted_save()[..2], &[0xca, 0xfe]);
    }
}

#[test]
fn cartridge_releases_both_sh2s_into_the_supplied_firmware() {
    use top_core::{Board, MdOptions, Play, S32x, System, Time, cartridge::Image};
    let mut machine = System::<S32x>::load_cartridge(
        Board::EARLY_NTSC,
        Image::from_raw(cartridge().into_boxed_slice()),
        Box::default(),
        MdOptions::default(),
        firmware(),
        std::num::NonZeroU64::MIN,
    )
    .unwrap();
    assert!(!machine.inspect_32x().adapter.released);
    let mut slot = machine.slot();
    let end = Time::md(machine.field_end().unwrap());
    let result = machine.run_serial_with_sinks(&mut Play, end, &mut slot, &mut (), &mut ());
    assert!(matches!(result, top_core::RunOutcome::Reached(time) if time == end));
    let view = machine.inspect_32x();
    assert!(view.adapter.aden && view.adapter.released);
    assert!(
        view.sh
            .iter()
            .all(|sh| sh.retired > 0 && sh.regs.r[15] == 0x0603_f000)
    );
}

fn run_debug_frame(s: &mut top_session::NativeSession<top_core::S32x>) -> top_host_api::RunOutcome {
    use top_host_api::{CoreSession, ExecutionPhase, FrameOutputs, RunControl, VideoOut};
    let mut audio = StereoProbe(false);
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut Discard,
    };
    s.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    )
}

fn debug_stop(s: &mut top_session::NativeSession<top_core::S32x>) -> top_host_api::StopReason {
    let top_host_api::RunOutcome::Stopped(reason) = run_debug_frame(s) else {
        panic!("expected SH debugger stop")
    };
    reason
}

#[test]
fn sh_panels_break_and_step_each_cpu() {
    use top_host_api::{CoreSession, Rule, RuleSelector, RunOutcome, StepUnit};
    for (master, warm) in [
        (top_session::SH_MASTER, false),
        (top_session::SH_SLAVE, false),
        (top_session::SH_MASTER, true),
        (top_session::SH_SLAVE, true),
    ] {
        let mut bios = firmware();
        // MOV #5,R0; ADD #1,R0; BRA back to ADD; NOP in the delay slot.
        for bytes in [&mut bios.master[..], &mut bios.slave[..]] {
            bytes[8..16].copy_from_slice(&[0xe0, 5, 0x70, 1, 0xaf, 0xfd, 0, 9]);
        }
        let load = |bios| {
            top_session::MdSettings::default()
                .load_s32x(
                    &cartridge(),
                    top_session::Format::Raw,
                    Box::default(),
                    bios,
                    std::num::NonZeroU64::MIN,
                    None,
                )
                .unwrap()
        };
        let mut twin_bios = firmware();
        twin_bios.master.copy_from_slice(bios.master.as_slice());
        twin_bios.slave.copy_from_slice(bios.slave.as_slice());
        let mut twin = load(twin_bios);
        let mut s = load(bios);
        let view = top_host_api::S32xView::SideBySideComposite;
        twin.set_video_view(view);
        s.set_video_view(view);
        if warm {
            assert_eq!(run_debug_frame(&mut twin), RunOutcome::FrameDone);
            assert_eq!(run_debug_frame(&mut s), RunOutcome::FrameDone);
        }
        let probe = s.probe().unwrap();
        assert_eq!(probe.cpus().len(), 2);
        let rows = probe.listing(master, 8, 4).unwrap();
        assert_eq!(
            rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
            ["mov #5,r0", "add #1,r0", "bra 0x0000000a", "nop"]
        );
        let rule = probe
            .set_rule(Rule {
                source: master,
                selector: RuleSelector::Instruction { pc: 10 },
            })
            .unwrap();
        let hit = debug_stop(&mut s);
        assert!(
            hit.stops
                .iter()
                .any(|h| h.source == master && h.rule_id == rule)
        );
        let probe = s.probe().unwrap();
        let regs = probe.registers(master).unwrap();
        let before = regs[0].value;
        if !warm {
            assert_eq!(before, 5, "{hit:?}");
        }
        assert_eq!(regs.iter().find(|r| r.name == "PC").unwrap().value, 10);
        assert_eq!(probe.location(master).unwrap().pc, 10);
        probe.clear_rule(rule).unwrap();
        let step = probe.step(StepUnit::Instruction { master }).unwrap();
        let after = debug_stop(&mut s);
        assert!(after.cut.edge > hit.cut.edge);
        assert!(
            after
                .stops
                .iter()
                .any(|h| h.source == master && h.rule_id == step)
        );
        let probe = s.probe().unwrap();
        assert_eq!(probe.registers(master).unwrap()[0].value, before + 1);
        assert_eq!(probe.location(master).unwrap().pc, 12);
        assert!(!probe.armed());
        assert_eq!(run_debug_frame(&mut twin), RunOutcome::FrameDone);
        assert_eq!(run_debug_frame(&mut s), RunOutcome::FrameDone);
        assert_eq!(s.state_hash().unwrap(), twin.state_hash().unwrap());
        assert_eq!(s.digests(), twin.digests());
        assert_eq!(s.picture().unwrap().pixels, twin.picture().unwrap().pixels);
    }
}
