// SPDX-License-Identifier: MPL-2.0
use std::path::Path;

use top_content::{FamilyChoice, FamilyError, Foreign, Profile, identify_family};
use top_core::pyuta::{FIRMWARE_LEN, FIRMWARE_SHA1};

use super::*;
use crate::{
    MonotonicClock,
    config::Config,
    family::{check_ports, starting},
};

fn content(sizes: &[usize]) -> Content {
    let profile = Profile::from_key("tomy.pyuta_jr").unwrap();
    Content::new(
        profile,
        sizes.iter().map(|&len| {
            let bytes = vec![0x31; len];
            (image_medium(CARTRIDGE, &bytes), Medium::Bytes(bytes.into()))
        }),
    )
}

fn refusal(content: &Content, config: &Config, dir: &Path) -> StartError {
    let request = StartRequest {
        config,
        key: "test",
        content,
        firmware: dir,
    };
    starting(Family::Pyuta)
        .unwrap()
        .prepare(&request)
        .err()
        .unwrap()
}

#[test]
fn pyuta_registration_resolves_only_the_dedicated_extension_or_a_selection() {
    // A dedicated extension must still yield to the shared text filter.
    let text = vec![b'1'; 8192];
    let named = Some(Path::new("test.pyuta"));
    assert_eq!(
        identify_family(named, &text, text.len() as u64, None)
            .and_then(|hints| hints.resolve(FamilyChoice::Auto)),
        Err(FamilyError::Foreign(Foreign::NotCartridge))
    );
    // Same binary pattern as the family detection snapshot.
    let mut bytes = vec![0; 8192];
    bytes[0] = 0x55;
    let candidates = |name: &str| {
        identify_family(Some(Path::new(name)), &bytes, bytes.len() as u64, None).unwrap()
    };
    let found = candidates("test.pyuta")
        .resolve(FamilyChoice::Auto)
        .unwrap();
    assert_eq!(found.family, Family::Pyuta);
    let generic = candidates("test.bin");
    assert!(generic.resolve(FamilyChoice::Auto).is_err());
    let selected = generic
        .resolve(FamilyChoice::Explicit(Family::Pyuta))
        .unwrap();
    assert_eq!(selected.family, Family::Pyuta);
    assert_eq!(Family::from_key("pyuta"), Some(Family::Pyuta));
    assert!(starting(found.family).is_some());
    let family = crate::tool::family("pyuta").unwrap();
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        crate::tool::prepare(family, &bytes, dir.path()),
        Err(StartError::Firmware(FirmwareError {
            family: Family::Pyuta,
            fault: FirmwareFault::Missing(_),
        }))
    ));
}

#[test]
fn pyuta_launch_requires_the_same_firmware_with_every_slot_population() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config::default();
    for sizes in [&[][..], &[8192], &[16384], &[32768]] {
        let title = content(sizes);
        let StartError::Firmware(error) = refusal(&title, &config, dir.path()) else {
            panic!("expected a firmware request");
        };
        assert_eq!(error.family, Family::Pyuta);
        assert_eq!(error.fault, FirmwareFault::Missing(vec![IMAGE]));

        // Supply synthetic metadata only beyond the resolved socket boundary.
        // No alternate digest is accepted by the file loader.
        let mut bytes = vec![0; FIRMWARE_LEN];
        bytes[..6].copy_from_slice(&[0xf0, 0, 0, 4, 3, 0x40]); // reset, IDLE
        let start = Start(PyutaBoot {
            firmware: Firmware::resolve(Some((bytes.into(), FIRMWARE_SHA1))).unwrap(),
            cartridge: slot(&title).unwrap(),
        });
        let mut session = start.session().unwrap();
        check_ports(RUNTIME.ports(), session.ports()).unwrap();
        assert_eq!(session.info().systems, ["Pyūta Jr."]);
        assert_eq!(start.facts().firmware, [(IMAGE, None)]);
        let mut direct = start.boot().unwrap();
        assert!(direct.rewind_session().is_some());
        assert_eq!(direct.port_one_device(), Some(DISC_ID));
        assert_eq!(direct.port_two_device(), Some(DISC_ID));
        assert_eq!(direct.ticks_per_second().get(), 161_079_525);
        let (runtime, _frames) = start
            .spawn(
                Box::new(MonotonicClock::default()),
                None,
                RuntimeOptions::default(),
            )
            .unwrap();
        runtime.shutdown().unwrap();
    }
}

#[test]
fn pyuta_refuses_missing_short_computer_and_unlisted_firmware_without_a_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private-name.bin");
    let mut config = Config::default();
    config
        .bios
        .insert(IMAGE.slot.key().into(), path.to_str().unwrap().into());
    let title = content(&[]);
    let error = refusal(&title, &config, dir.path());
    assert!(matches!(
        error,
        StartError::Firmware(FirmwareError {
            fault: FirmwareFault::Missing(_),
            ..
        })
    ));
    for len in [0, FIRMWARE_LEN - 1, FIRMWARE_LEN, 32768, 49152] {
        let bytes = vec![0x6a; len];
        std::fs::write(&path, &bytes).unwrap();
        let StartError::Firmware(error) = refusal(&title, &config, dir.path()) else {
            panic!("non-firmware error");
        };
        assert!(!error.to_string().contains("private-name"));
        assert_eq!(
            error.fault,
            FirmwareFault::Wrong {
                image: IMAGE,
                found: len as u64,
                sha1: format!("{:x}", Sha1::digest(&bytes)),
            }
        );
    }
}

#[test]
fn pyuta_rejects_bad_roles_boards_profiles_and_stale_identities_before_firmware() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config::default();
    for sizes in [&[0][..], &[8191], &[24576], &[32769], &[8192, 8192]] {
        assert!(matches!(
            refusal(&content(sizes), &config, dir.path()),
            StartError::Content(_)
        ));
    }
    let mut title = content(&[8192]);
    title.id.media[0].role = "cartridge.2".into();
    assert!(matches!(
        refusal(&title, &config, dir.path()),
        StartError::NoSlot { .. }
    ));
    title.id.media[0].role = CARTRIDGE.into();
    title.id.media[0].digest[0] ^= 1;
    assert!(matches!(
        refusal(&title, &config, dir.path()),
        StartError::Content(_)
    ));
    let mut wrong = content(&[]);
    wrong.id.profile = Profile::from_key("magnavox.odyssey2").unwrap();
    assert!(matches!(
        refusal(&wrong, &config, dir.path()),
        StartError::Content(_)
    ));
}
