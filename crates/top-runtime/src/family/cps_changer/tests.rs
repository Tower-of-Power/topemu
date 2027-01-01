// SPDX-License-Identifier: MPL-2.0
//! Synthetic game units exercise the production region and session paths.
//! The real catalogue is immutable. Only the test registries know these hashes.
use super::{
    Arc, Config, CoreSession, DevicePath, FamilyStart, GameDef, LoadedRegions, NonZeroU64, PORTS,
    Path, PortSet, REGISTRY, RUNTIME, Start, StartRequest, arcade,
};
use crate::{family, tests::Scratch, tool};
use std::fs;
use top_content::Family;
use top_core::arcade::{
    DriverRegistry, LoadOp, REGISTRY as CABINETS, RegionId, RomEntry, RomFlags, RomSetDef,
    Signature,
};
use top_host_api::{DeviceInput, ExecutionReport, HostEvent, HostEventKind, OptionSet};

fn fixture(root: &Path, game: &'static GameDef, key: &str) -> LoadedRegions {
    let path = root.join(game.set.set_name);
    fs::create_dir(&path).unwrap();
    // Independent idle loops at the reset vectors.
    let mut program = vec![0; 0x104];
    program[..8].copy_from_slice(&[0, 255, 255, 252, 0, 0, 1, 0]);
    program[256..].copy_from_slice(&[0x60, 0xfe, 0x4e, 0x71]);
    let socket = |name: &'static str, region, bytes: &[u8]| {
        fs::write(path.join(name), bytes).unwrap();
        let sig = Signature::of(bytes);
        RomEntry {
            name,
            region,
            op: LoadOp::Raw,
            offset: 0,
            length: sig.length,
            crc32: sig.crc32,
            sha1: sig.sha1,
            flags: RomFlags::NONE,
        }
    };
    let entries = Box::leak(Box::new([
        socket("main", RegionId::MainCpu, &program),
        socket("sound", RegionId::AudioCpu, &[0x18, 0xfe]),
    ]));
    let set = Box::leak(Box::new(RomSetDef {
        entries,
        ..*game.set
    }));
    let registry = Box::leak(Box::new(DriverRegistry {
        games: Box::leak(Box::new([GameDef {
            title: game.title,
            driver: game.driver,
            set,
        }])),
        auxiliary: &[],
    }));
    let resolved = arcade::resolve(registry, &path, root, None).unwrap();
    let content = super::super::arcade::set_content(key, resolved);
    assert_eq!(content.id.profile.key(), key);
    super::super::arcade::regions(registry, &registry.games[0], &content).unwrap()
}

fn press(path: DevicePath, actions: u32) -> HostEvent {
    HostEvent {
        at: None,
        kind: HostEventKind::Device {
            path,
            input: DeviceInput {
                actions,
                ..DeviceInput::default()
            },
        },
    }
}

#[test]
fn cps1_mixed_collection_boots_only_with_its_own_controls() {
    let root = Scratch::new();
    let game = REGISTRY.game("sfzch").unwrap();
    let cabinet = CABINETS.game("ffight").unwrap();
    let home = Start {
        game,
        regions: Arc::new(fixture(&root.0, game, "cps_changer")),
    };
    let regions = fixture(&root.0, cabinet, "arcade");
    for (name, owner, other) in [
        ("ffight", Family::Arcade, Family::CpsChanger),
        ("sfzch", Family::CpsChanger, Family::Arcade),
    ] {
        let path = root.0.join(name);
        let (family, info) = family::scan_set(&path).unwrap();
        assert_eq!(family, owner);
        assert!(family::starting(other).unwrap().scan_set(&path).is_none());
        assert_eq!(info.descriptor, name.as_bytes());
        // Production must reject the fabricated sockets, even with a valid name.
        assert!(
            family::starting(owner)
                .unwrap()
                .whole_set(&path, &root.0, &Config::default(), false, None)
                .unwrap()
                .is_err()
        );
    }
    assert!(RUNTIME.saves().is_empty());
    assert!(home.expected_save().unwrap().is_none());
    for _ in 0..2 {
        let mut session = home.boot().unwrap();
        assert_eq!(session.execution(), Some(ExecutionReport::EXACT));
        family::check_ports(PORTS, &session).unwrap();
        assert!(session.schema().is_empty());
        assert!(session.controls(DevicePath::CONSOLE).is_none());
        assert!(session.push_event(press(DevicePath::CONSOLE, 1)).is_err());
        for port in 0..2 {
            let path = DevicePath::port(port);
            assert_eq!(session.device_state(path).unwrap().actions, 0);
            for bit in 0..12 {
                session.push_event(press(path, 1 << bit)).unwrap();
                assert_eq!(session.device_state(path).unwrap().actions, 1 << bit);
            }
        }
        let frame = tool::run_frame(&mut session, &tool::Frame::default()).unwrap();
        assert_eq!((frame.width, frame.height), (384, 224));
        assert_eq!(session.cut().edge, top_core::cps_changer::FRAME_TICKS);
    }
    let mut session = top_session::ArcadeSession::boot(
        cabinet,
        &regions,
        &[255, 254, 127],
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(session.execution(), Some(ExecutionReport::EXACT));
    assert_eq!(session.value("arcade_dip_a_sw1"), Some("off"));
    assert_eq!(session.value("arcade_dip_b_sw1"), Some("on"));
    assert_eq!(session.value("arcade_dip_c_sw8"), Some("on"));
    assert!(session.saves().image(top_session::arcade::NVRAM).is_none());
    session.push_event(press(DevicePath::CONSOLE, 1)).unwrap();
    let frame = tool::run_frame(&mut session, &tool::Frame::default()).unwrap();
    assert_eq!((frame.width, frame.height), (384, 224));
    assert_eq!(session.cut().edge, top_core::cps_changer::FRAME_TICKS);
    assert_eq!(session.ticks_per_second().get(), 16_000_000);
}

#[test]
fn cps1_optional_owner_media_checkpoints() {
    let root = std::env::var_os("TOP_CPS1_SETS").map(std::path::PathBuf::from);
    for name in ["ffight", "sf2", "sf2ee", "sf2ue", "sf2ce", "sfzch"] {
        let Some(path) = root.as_ref().and_then(|root| {
            [".zip", ".7z", ""]
                .map(|ext| root.join(format!("{name}{ext}")))
                .into_iter()
                .find(|p| p.exists())
        }) else {
            eprintln!("skipped: {name} absent from TOP_CPS1_SETS");
            continue;
        };
        let firmware = path.parent().unwrap();
        let config = Config::default();
        let home = name == "sfzch";
        let owner = if home {
            Family::CpsChanger
        } else {
            Family::Arcade
        };
        let runtime = family::starting(owner).unwrap();
        let content = runtime
            .whole_set(&path, firmware, &config, false, None)
            .unwrap()
            .unwrap();
        let start = runtime
            .prepare(&StartRequest {
                content: &content,
                config: &config,
                firmware,
                key: name,
            })
            .unwrap();
        let mut session = start.session().unwrap();
        let mut frame = tool::Frame::default();
        let mut visible = false;
        for n in 0..900 {
            let path = if home {
                DevicePath::port(0)
            } else {
                DevicePath::CONSOLE
            };
            let action = match n {
                600 if !home => Some(1),
                605 | 665 => Some(0),
                660 => Some(if home { 1 << 10 } else { 1 << 8 }),
                _ => None,
            };
            if let Some(bits) = action {
                session.push_event(press(path, bits)).unwrap();
            }
            frame = tool::run_frame(session.as_mut(), &frame).unwrap();
            visible |= frame.visible;
            if matches!(n, 59 | 599 | 660 | 899) {
                eprintln!("{name} frame {n}, input {action:?}, {frame:?}");
            }
        }
        assert!(visible, "{name} never displayed a nonuniform image");
    }
}
