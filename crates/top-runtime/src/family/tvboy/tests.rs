// SPDX-License-Identifier: MPL-2.0
use std::{fs, path::Path};

use top_content::{
    FamilyChoice, MediumScheme,
    facts::{Confidence, Table},
    identify_family,
};
use top_host_api::{ResetKind, StateContext, StateSource};

use super::*;
use crate::{
    MonotonicClock,
    config::Config,
    content_key,
    family::{check_ports, starting},
    start::Content,
    tool,
};

fn program() -> Vec<u8> {
    let mut bytes = vec![0; 4096];
    // Enable P15/P16 and hold them high. Leave the VDG in text mode.
    bytes[..8].copy_from_slice(&[0x86, 0x60, 0x97, 2, 0x97, 0, 0x20, 0xfe]);
    bytes[4094] = 0xf0;
    bytes
}

fn request<'a>(content: &'a Content, config: &'a Config, firmware: &'a Path) -> StartRequest<'a> {
    StartRequest {
        config,
        key: "test",
        content,
        firmware,
    }
}

fn choose(path: &Path) -> Config {
    let mut config = Config::default();
    config
        .bios
        .insert(IMAGE.slot.key().into(), path.to_str().unwrap().into());
    config.options.insert(MCU_KEY.into(), "u4".into());
    config
}

#[test]
fn tvboy_scan_yields_to_marks_and_renaming_keeps_raw_identity() {
    let bytes = program();
    let identify = |name| {
        identify_family(Some(Path::new(name)), &bytes, 4096, None)
            .unwrap()
            .resolve(FamilyChoice::Auto)
    };
    assert_eq!(identify("test.ctvboy").unwrap().family, Family::Tvboy);
    assert!(identify("test.bin").is_err());
    let profile = tool::family("tvboy").unwrap();
    let title = tool::cartridge(profile, &bytes);
    assert_eq!(title.id.profile.key(), "gakken.tvboy");
    let [id] = &title.id.media[..] else {
        panic!("one cartridge");
    };
    assert_eq!(id.role, "cartridge");
    assert_eq!(id.size, 4096);
    assert_eq!(id.scheme, MediumScheme::Sha256);
    assert_eq!(content_key::image(&bytes), content_key::hex("", &id.digest));
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("old.ctvboy");
    let new = dir.path().join("new.bin");
    fs::write(&old, bytes).unwrap();
    fs::rename(old, &new).unwrap();
    assert_eq!(
        title.id,
        tool::cartridge(profile, &fs::read(new).unwrap()).id
    );
    let mut other = vec![0; 4096];
    other[..4].copy_from_slice(b"NES\x1a");
    let found = identify_family(Some(Path::new("x.ctvboy")), &other, 4096, None)
        .unwrap()
        .resolve(FamilyChoice::Auto)
        .unwrap();
    assert_eq!(found.family, Family::Nes);
    assert!(found.conflicting_hints);
}

#[test]
fn tvboy_refuses_wrong_media_and_an_unresolved_processor_before_firmware() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    let family = Family::Tvboy;
    let refused = |content: &Content, config: &Config| {
        starting(family)
            .unwrap()
            .prepare(&request(content, config, dir.path()))
            .err()
            .unwrap()
    };
    let title = tool::cartridge(family, &program());
    assert!(matches!(refused(&title, &config), StartError::Content(_)));
    config.options.insert(MCU_KEY.into(), "6803".into());
    assert!(matches!(refused(&title, &config), StartError::Content(_)));
    config.options.insert(MCU_KEY.into(), "v0p".into());
    for len in [0, 1, 4095, 4097, 32768] {
        let wrong = tool::cartridge(family, &vec![0; len]);
        assert!(matches!(refused(&wrong, &config), StartError::Content(_)));
    }
    let mut wrong = title.clone();
    wrong.id.media[0].digest[0] ^= 1;
    assert!(matches!(refused(&wrong, &config), StartError::Content(_)));
    wrong.id.media[0].role = "bios".into();
    assert!(matches!(
        refused(&wrong, &config),
        StartError::NoSlot { .. }
    ));
    wrong.media.clear();
    wrong.id.media.clear();
    assert!(matches!(refused(&wrong, &config), StartError::Content(_)));
    wrong = title.clone();
    wrong.media.extend(title.media.clone());
    wrong.id.media.extend(title.id.media.clone());
    assert!(matches!(refused(&wrong, &config), StartError::Content(_)));
    let other = tool::cartridge(Family::Odyssey2, &program());
    assert!(matches!(refused(&other, &config), StartError::Content(_)));
}

#[test]
fn tvboy_mask_faults_distinguish_missing_length_hash_and_oversize() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private-path.bin");
    let title = tool::cartridge(Family::Tvboy, &program());
    let config = choose(&path);
    let start = request(&title, &config, dir.path());
    let fault = || {
        let error = RUNTIME.prepare(&start).err().unwrap();
        assert!(!error.to_string().contains("private-path"));
        let StartError::Firmware(error) = error else {
            panic!("expected firmware fault");
        };
        assert_eq!(error.family, Family::Tvboy);
        error.fault
    };
    assert_eq!(fault(), FirmwareFault::Missing(vec![IMAGE]));
    for len in [0, MASK_LEN - 1, MASK_LEN, MASK_LEN + 1, 4096] {
        let bytes = vec![0xa5; len];
        fs::write(&path, &bytes).unwrap();
        assert_eq!(
            fault(),
            FirmwareFault::Wrong {
                image: IMAGE,
                found: len as u64,
                sha1: format!("{:x}", Sha1::digest(&bytes)),
            }
        );
    }
    fs::write(&path, [0; 4097]).unwrap();
    assert!(matches!(fault(), FirmwareFault::Unusable { .. }));
}

#[test]
fn tvboy_explicit_selection_overrides_and_then_restores_user_evidence() {
    let program = program();
    let hash = Sha1::digest(&program);
    let text = format!(
        r#"version = 1
[[tvboy]]
hash = "{hash:x}"
source = "Synthetic board"
confidence = "single-source"
facts = {{ mcu = "v0p" }}
"#
    );
    let facts = Catalogue {
        user: Table::load(text.as_bytes()).unwrap(),
        ..Catalogue::default()
    };
    let hash = hash.into();
    let manual = processor(Some("u4"), &hash, &facts).unwrap();
    assert_eq!(manual.part, Variant::Mc6801U4);
    assert_eq!(manual.origin, None);
    let auto = processor(Some("auto"), &hash, &facts).unwrap();
    assert_eq!(auto.part, Variant::Hd6801V0P);
    assert!(matches!(auto.origin, Some(Origin::User { .. })));
    assert_eq!(auto, processor(None, &hash, &facts).unwrap());
    assert!(processor(None, &hash, &Catalogue::default()).is_err());
    let dir = tempfile::tempdir().unwrap();
    let title = tool::cartridge(Family::Tvboy, &program);
    let config = Config::default();
    let start = request(&title, &config, dir.path());
    assert!(matches!(
        prepare_with_catalogue(&start, &facts),
        Err(StartError::Firmware(FirmwareError {
            fault: FirmwareFault::Missing(_),
            ..
        }))
    ));
}

#[derive(Default)]
struct File(Vec<u8>);

impl top_host_api::StateSink for File {
    fn write(&mut self, data: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(data);
        Ok(())
    }
}

#[test]
fn tvboy_shared_launch_keeps_evidence_out_of_state_and_honours_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let reviewed = root.join("reviewed.toml");
    let user = root.join("player.toml");
    let mask = root.join("character-generator.bin");
    let raw = [0x53; MASK_LEN];
    fs::write(&mask, raw).unwrap();
    let fixture = Image {
        sha1: Box::leak(format!("{:x}", Sha1::digest(raw)).into_boxed_str()),
        ..IMAGE
    };
    let program = program();
    let title = tool::cartridge(Family::Tvboy, &program);
    let mut config = choose(&mask);
    config.options.clear();
    config.reviewed_content_facts = Some(reviewed.clone());
    config.user_content_facts = Some(user.clone());
    let config: Config = toml::from_str(&toml::to_string(&config).unwrap()).unwrap();
    let launch = |config| prepare(&request(&title, config, root), None, fixture).unwrap();
    let tool_start = || tool::prepare_with_config(Family::Tvboy, &program, root, &config, "test");
    assert!(matches!(tool_start(), Err(StartError::Content(_))));
    let row = |part: &str| {
        format!(
            r#"version = 1
[[tvboy]]
hash = "{:x}"
source = "Synthetic board"
confidence = "single-source"
facts = {{ mcu = "{part}" }}
"#,
            Sha1::digest(&program)
        )
    };
    fs::write(&reviewed, row("u4")).unwrap();
    assert!(matches!(tool_start(), Err(StartError::Firmware(_))));
    let original = launch(&config);
    assert_eq!(original.cartridge.variant(), Variant::Mc6801U4);
    assert_eq!(
        original.facts().hardware,
        [(
            MCU_KEY,
            HardwareSource::Reviewed {
                source: "Synthetic board".into(),
                confidence: Confidence::SingleSource,
            }
        )]
    );
    fs::write(&user, row("v0p")).unwrap();
    let overridden = launch(&config);
    assert_eq!(overridden.cartridge.variant(), Variant::Hd6801V0P);
    assert!(matches!(
        overridden.facts().hardware.as_slice(),
        [(MCU_KEY, HardwareSource::User { .. })]
    ));
    let mut explicit = config.clone();
    explicit.options.insert(MCU_KEY.into(), "u4".into());
    let chosen = launch(&explicit);
    assert_eq!(
        chosen.facts().hardware,
        [(MCU_KEY, HardwareSource::Explicit)]
    );
    let mut file = File::default();
    original
        .session()
        .unwrap()
        .save_state(StateContext::File, &mut file)
        .unwrap();
    chosen
        .session()
        .unwrap()
        .load_state(StateContext::File, StateSource::Bytes(&file.0))
        .unwrap();
    fs::write(&user, row("unknown")).unwrap();
    let error = tool_start().err().unwrap();
    assert!(!error.to_string().contains("player.toml"));
    assert!(matches!(error, StartError::Content(_)));
    fs::remove_file(user).unwrap();
    assert_eq!(launch(&config).facts(), original.facts());
    let restored = overridden.boot().unwrap();
    assert_eq!(
        restored.system().machine().board().mcu().variant(),
        Variant::Hd6801V0P
    );
}

#[test]
fn tvboy_runtime_boot_routes_the_verified_mask_and_restarts_both_boards() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("character-generator.bin");
    let title = tool::cartridge(Family::Tvboy, &program());
    let mut config = choose(&path);
    let mut raw = [0; MASK_LEN];
    raw[224] = 0x80; // Upper left dot of glyph zero.
    fs::write(&path, raw).unwrap();
    let digest = format!("{:x}", Sha1::digest(raw));
    let fixture = Image {
        sha1: Box::leak(digest.into_boxed_str()),
        ..IMAGE
    };
    assert!(RUNTIME.saves().is_empty());
    assert_eq!(RUNTIME.options().len(), 1);
    let mut first = File::default();
    for (name, part) in [("u4", Variant::Mc6801U4), ("v0p", Variant::Hd6801V0P)] {
        config
            .game_options
            .entry("test".into())
            .or_default()
            .insert(MCU_KEY.into(), name.into());
        let start = request(&title, &config, dir.path());
        assert!(RUNTIME.prepare(&start).is_err());
        let ready = prepare(&start, None, fixture).unwrap();
        assert_eq!(ready.facts().firmware, [(fixture, Some(path.clone()))]);
        assert!(ready.expected_saves().unwrap().is_empty());
        let mut session = ready.session().unwrap();
        check_ports(PORTS, session.ports()).unwrap();
        assert_eq!(
            session.info().content_types,
            [Family::Tvboy.claims().extensions[0], "bin", "rom"]
        );
        assert_eq!(session.options().value(MCU_KEY), Some(name));
        assert!(session.caps().probe);
        let probe = session.probe().unwrap();
        let view = probe.tvboy_ext().unwrap().tvboy_view();
        assert_eq!(view.cpu.part, probe.cpus()[0].name);
        assert_eq!(view.timer.u4.is_some(), name == "u4");
        assert_eq!(view.at.edge, 0);
        let frame = tool::run_frame(session.as_mut(), &tool::Frame::default()).unwrap();
        assert_eq!((frame.width, frame.height), (372, 243));
        assert!(frame.visible && frame.peak > 0);
        if name == "u4" {
            session.save_state(StateContext::File, &mut first).unwrap();
        } else {
            assert_eq!(
                session.load_state(StateContext::File, StateSource::Bytes(&first.0)),
                Err(StateError::Incompatible)
            );
        }
        session.reset(ResetKind::PowerOn).unwrap();
        assert_eq!(tool::run_frame(session.as_mut(), &frame).unwrap(), frame);
        let mut direct = ready.boot().unwrap();
        assert_eq!(direct.system().machine().board().mcu().variant(), part);
        assert!(direct.rewind_session().is_some());
        assert_eq!(direct.port_one_device(), Some(STICK_ID));
        assert_eq!(direct.port_two_device(), None);
        assert_eq!(direct.ticks_per_second().get(), 26_460_000_000);
        tool::run_frame(&mut direct, &frame).unwrap();
        let image = direct.restored_picture().unwrap();
        let offset = (28 * 372 + 60) * 4;
        let dot = &image.pixels[offset..offset + 4];
        assert_eq!(dot, &0x20_ed46_u32.to_ne_bytes());
        assert!(direct.frame_digests().is_some());
        let (runtime, _frames) = ready
            .spawn(
                Box::new(MonotonicClock::default()),
                None,
                RuntimeOptions::default(),
            )
            .unwrap();
        runtime.shutdown().unwrap();
    }
}
