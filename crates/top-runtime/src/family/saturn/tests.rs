// SPDX-License-Identifier: MPL-2.0
//! File and driver tests using an authored SH-2 program and a supplied clock.

use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use top_host_api::{
    ResetKind,
    clock::{ClockNotice, ClockValue, HostInstant},
};

use super::*;
use crate::{Command, Event, MonotonicClock, Runtime, atomic_replace};

const NOW: u64 = 946_684_800;
const ORIGINAL: Battery = Battery {
    clock_set: true,
    clock: [0x20, 0x00, 0x61, 0x01, 0, 0, 0],
    memory: [1, 2, 3, 4],
};
const OTHER: Battery = Battery {
    memory: [7, 6, 5, 4],
    ..ORIGINAL
};
const DATE: [u8; 7] = [0x20, 0x01, 0x11, 0x01, 0x12, 0, 0];
const RAM: &str = "saturn-backup-jp.sav";
const RTC: &str = "saturn-backup-jp.rtc";

fn host(utc: u64) -> ClockChoice {
    ClockChoice::Host(HostInstant {
        utc,
        offset_seconds: 0,
    })
}

/// Set the first backup byte and load the seven date registers. SETTIME
/// finishes while the processor sleeps. Nothing requires a disc.
fn program() -> Vec<u8> {
    let mut image = vec![0; 512 * 1024];
    image[..4].copy_from_slice(&0x400_u32.to_be_bytes());
    image[4..8].copy_from_slice(&0x0600_2000_u32.to_be_bytes());
    let mut code = vec![0xD11F, 0xD220, 0xD320, 0xE05A, 0x2300];
    for byte in DATE {
        code.extend([0xE000 | u16::from(byte), 0x2100, 0x7102]);
    }
    code.extend([0xE016, 0x2200, 0x001B, 0xAFFD, 0x0009]);
    for (bytes, word) in image[0x400..0x480].chunks_exact_mut(2).zip(code) {
        bytes.copy_from_slice(&word.to_be_bytes());
    }
    let addresses = [0x2010_0001_u32, 0x2010_001F, 0x2018_0001];
    for (bytes, address) in image[0x480..].chunks_exact_mut(4).zip(addresses) {
        bytes.copy_from_slice(&address.to_be_bytes());
    }
    image
}

fn start(dir: &Path, choice: ClockChoice) -> Console {
    Console::start(
        Profile { area: Area::Japan },
        &program(),
        choice,
        Some(dir.to_owned().into()),
        None,
    )
    .unwrap()
}

fn seed(dir: &Path, battery: Battery) {
    fs::write(dir.join(RAM), vec![0x42; BACKUP_RAM_BYTES as usize]).unwrap();
    fs::write(dir.join(RTC), encode((battery, NOW))).unwrap();
}

fn commit(mut console: Console) {
    let mut media = console.take_save_store().unwrap().start().unwrap();
    media.commit(Duration::ZERO, &mut console).unwrap();
    media.close(&mut console).unwrap();
}

fn foreign(battery: Battery) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    seed(dir.path(), battery);
    start(dir.path(), host(NOW)).save_user("").unwrap()
}

#[test]
fn saturn_region_files_share_one_console_role_and_catch_up_once_at_start() {
    crate::family::check_saves("saturn", SAVES).unwrap();
    assert_eq!(BACKUP.role(SAVES), CLOCKS[0].role);
    let mut paths = BTreeSet::new();
    for area in [
        Area::Japan,
        Area::AsiaNtsc,
        Area::NorthAmerica,
        Area::CentralSouthAmericaNtsc,
        Area::Korea,
        Area::AsiaPal,
        Area::EuropePal,
        Area::CentralSouthAmericaPal,
    ] {
        let files = names(area).unwrap();
        assert!(paths.insert(files.memory.unwrap()));
        assert!(paths.insert(files.clock.unwrap()));
    }
    assert_eq!(
        names(Model::Victor.profile().area).unwrap(),
        names(Area::Japan).unwrap()
    );
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    seed(dir, ORIGINAL);
    let mut console = start(dir, host(NOW + 37));
    assert_eq!(console.clock_readings()[0].origin.unwrap().away, Some(37));
    let expected = CivilTime::new(NOW + 37);
    assert_eq!(
        console.clock_readings()[0].value,
        ClockValue::Date(expected)
    );
    console.core().reset(ResetKind::PowerOn).unwrap();
    assert_eq!(
        console.clock_readings()[0].value,
        ClockValue::Date(expected)
    );
    assert_eq!(console.session.battery().memory, ORIGINAL.memory);
    assert!(console.session.saves().offer(BACKUP).is_none());
    commit(console);
    let bytes = fs::read(dir.join(RTC)).unwrap();
    assert_eq!(decode(&bytes).unwrap().1, Some(NOW + 37));
    let later = start(dir, host(NOW + 42));
    assert_eq!(later.session.battery().clock[6], 0x42);
    assert_eq!(later.origin.away, Some(5));
}

#[test]
fn saturn_foreign_settings_leave_both_files_alone_until_driver_keep_save() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    seed(dir, ORIGINAL);
    let before = fs::read(dir.join(RTC)).unwrap();
    let folder = dir.to_owned();
    let (runtime, _frames) = Runtime::spawn(MonotonicClock::default(), None, move |_| {
        Ok(start(&folder, host(NOW)))
    })
    .unwrap();
    let command = |command| {
        runtime.send(1, command).unwrap();
        loop {
            if let Event::Command { tag, result } = runtime.events().recv().unwrap() {
                assert_eq!(tag, 1);
                result.unwrap();
                break;
            }
        }
    };
    command(Command::Load(foreign(OTHER)));
    runtime.commit_save().unwrap().recv().unwrap().unwrap();
    assert_eq!(fs::read(dir.join(RTC)).unwrap(), before);
    command(Command::KeepSave(BACKUP));
    runtime.shutdown().unwrap();
    assert_eq!(fs::read(dir.join(RAM)).unwrap(), vec![0x42; 32 * 1024]);
    assert_eq!(decode(&fs::read(dir.join(RTC)).unwrap()).unwrap().0, OTHER);
    assert!(
        fs::read_dir(dir.join("backups"))
            .unwrap()
            .any(|entry| { fs::read(entry.unwrap().path()).unwrap() == before })
    );
}

#[test]
fn saturn_failed_sidecar_retries_its_exact_clock_before_flushing_the_newer_cut() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    seed(dir, ORIGINAL);
    let mut console = start(dir, host(NOW));
    console.session.load_file(&foreign(OTHER)).unwrap();
    console.session.follow_clock(NOW);
    assert!(console.session.keep_backup());

    let attempts = Arc::new(Mutex::new(Vec::new()));
    let writes = Arc::clone(&attempts);
    let mut media = console
        .take_save_store()
        .unwrap()
        .start_with(Box::new(move |path, bytes| {
            if path.ends_with(RTC) {
                let mut writes = writes.lock().unwrap();
                writes.push(bytes.to_vec());
                if writes.len() == 1 {
                    return Err(io::Error::other("transient clock failure"));
                }
            }
            atomic_replace(path, bytes)
        }))
        .unwrap();
    assert!(media.commit(Duration::ZERO, &mut console).is_err());
    let old = console.session.saves().pending_revision(BACKUP).unwrap();
    console.session.run_field(0).unwrap();
    console.session.follow_clock(NOW + 12);
    assert!(console.session.saves().revision(BACKUP).unwrap() > old);
    assert_eq!(console.session.battery().clock, DATE);
    // Both the pending and queued writes must survive a later foreign load.
    console.load_user(&foreign(ORIGINAL)).unwrap();
    assert_eq!(
        console.session.saves().detached(BACKUP),
        Some(DetachReason::Loaded)
    );
    media.commit(Duration::ZERO, &mut console).unwrap();
    media.close(&mut console).unwrap();

    let latest = Battery {
        clock: DATE,
        ..OTHER
    };
    let expected = encode((latest, NOW + 12));
    let first = encode((OTHER, NOW));
    assert_eq!(
        *attempts.lock().unwrap(),
        [first.clone(), first, expected.clone()]
    );
    assert_eq!(fs::read(dir.join(RTC)).unwrap(), expected);
    let mut ram = vec![0x42; 32 * 1024];
    ram[0] = 0x5A;
    assert_eq!(fs::read(dir.join(RAM)).unwrap(), ram);
    let mut restarted = start(dir, host(NOW + 12));
    assert_eq!(restarted.session.battery(), latest);
    assert_eq!(restarted.session.saves().image(BACKUP).unwrap(), ram);
}

#[test]
fn saturn_entered_date_writes_the_first_pair_and_resumes_from_its_stamp() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut console = start(dir, ClockChoice::Entered(CivilTime::Y2000));
    let first = console.session.saves().image(BACKUP).unwrap().to_vec();
    assert_eq!(first.len(), 32 * 1024);
    assert_eq!(console.session.saves().waiting().count(), 1);
    commit(console);
    assert_eq!(fs::read(dir.join(RAM)).unwrap(), first);
    let bytes = fs::read(dir.join(RTC)).unwrap();
    let (battery, stamp) = decode(&bytes).unwrap();
    assert_eq!(battery.clock, ORIGINAL.clock);
    assert_eq!(battery.memory, [0; 4]);
    let later = start(dir, host(stamp.unwrap() + 8));
    assert_eq!(later.origin.away, Some(8));
    assert_eq!(later.session.battery().clock[6], 8);
}

#[test]
fn saturn_restoring_a_retained_cut_changes_the_reading_before_the_save() {
    let temp = tempfile::tempdir().unwrap();
    let mut console = start(temp.path(), host(NOW));
    let before = console.save_user("").unwrap();
    console.session.run_field(0).unwrap();
    console
        .core()
        .load_state(StateContext::SameInstance, StateSource::Bytes(&before))
        .unwrap();
    assert_eq!(
        console.clock_readings()[0].value,
        ClockValue::Date(Some(CivilTime::Y2000))
    );
    assert_eq!(console.session.battery().clock, DATE);
    assert_eq!(console.session.saves().detached(BACKUP), None);
}

#[test]
fn saturn_fixed_clock_preserves_the_sidecar_while_guest_ram_persists() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    seed(dir, ORIGINAL);
    let before = fs::read(dir.join(RTC)).unwrap();
    let mut console = start(dir, ClockChoice::Fixed(CivilTime::Y2000));
    console.session.run_field(0).unwrap();
    assert_eq!(console.session.battery().clock, DATE);
    commit(console);
    assert_eq!(fs::read(dir.join(RAM)).unwrap()[0], 0x5A);
    assert_eq!(fs::read(dir.join(RTC)).unwrap(), before);
}

#[test]
fn saturn_clock_codec_checks_dates_flags_lengths_and_optional_stamp() {
    let mut bytes = encode((ORIGINAL, NOW));
    assert_eq!(bytes.len(), 24);
    assert_eq!(decode(&bytes), Some((ORIGINAL, Some(NOW))));
    for size in 0..bytes.len() {
        assert_eq!(decode(&bytes[..size]).is_some(), size == 16);
    }
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join(RTC), &bytes[..16]).unwrap();
    let console = start(dir, host(NOW + 300));
    assert_eq!(console.origin.notice, Some(ClockNotice::NoStamp));
    assert_eq!(console.session.battery(), ORIGINAL);
    drop(console);
    bytes[4] = 2;
    assert!(decode(&bytes).is_none());
    bytes[4] = 0;
    assert!(!decode(&bytes).unwrap().0.clock_set);
    bytes[11] = 0x60;
    assert!(decode(&bytes).is_none());
    fs::write(dir.join(RTC), &bytes).unwrap();
    let open = |leave_unfit| {
        Console::start(
            Profile { area: Area::Japan },
            &program(),
            host(NOW),
            Some(SaveFolder {
                path: dir.to_owned(),
                leave_unfit,
            }),
            None,
        )
    };
    let Err(error) = open(false) else {
        panic!("invalid SMPC date accepted")
    };
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        crate::save_error_path(&error),
        Some(dir.join(RTC).as_path())
    );
    let mut detached = open(true).unwrap();
    assert_eq!(
        detached.session.saves().detached(BACKUP),
        Some(DetachReason::Unfit)
    );
    commit(detached);
    assert_eq!(fs::read(dir.join(RTC)).unwrap(), bytes);
    fs::write(dir.join(RAM), [1]).unwrap();
    assert!(matches!(open(false), Err(e) if e.kind() == io::ErrorKind::InvalidData));
    commit(open(true).unwrap());
    assert_eq!(fs::read(dir.join(RAM)).unwrap(), [1]);
}

#[test]
fn saturn_runtime_console_exposes_passive_probe_and_saturn_extension() {
    let temp = tempfile::tempdir().unwrap();
    let mut console = start(temp.path(), host(NOW));
    let core = console.core();
    assert!(core.caps().probe);
    let probe = core.probe().expect("Saturn runtime console exposes probe");
    let ext = probe.saturn_ext().expect("SaturnProbeExt implemented");
    let view = ext.saturn_view();
    assert_eq!(view.at, Time::saturn(0));
    assert!(!view.master.reset_held);
    assert!(view.slave.reset_held);
    assert!(view.sound_cpu.reset_held);
    assert_eq!(ext.saturn_memory_regions().len(), 12);
}

#[test]
fn declared_controls_match_the_two_pads_and_reset_switch() {
    use top_host_api::{DeviceInput, HostEvent, HostEventKind};

    let dir = tempfile::tempdir().unwrap();
    let mut console = start(dir.path(), host(NOW));
    let session = console.core();
    crate::family::check_ports(RUNTIME.ports(), session.ports()).unwrap();
    for (path, actions) in [(DevicePath::port(0), 1 << 7), (DevicePath::port(1), 1 << 3)] {
        let input = DeviceInput {
            actions,
            ..DeviceInput::default()
        };
        session
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Device { path, input },
            })
            .unwrap();
        assert_eq!(session.ports().device_state(path), Some(input));
    }
}

fn prepare(config: &Config, firmware: &Path) -> Result<Box<dyn FamilyStart>, StartError> {
    let family = Family::Saturn;
    crate::family::starting(family)
        .unwrap()
        .prepare(&StartRequest {
            config,
            key: &crate::content_key::empty_console(family),
            firmware,
            content: &crate::tool::empty_console(family),
        })
}

#[test]
fn a_region_selects_both_firmware_and_console_memory() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    let key = crate::content_key::empty_console(Family::Saturn);
    assert_eq!(key, "saturn-empty");
    assert_eq!(RUNTIME.console(&config, &key), "us");
    assert_eq!(RUNTIME.clocks(), CLOCKS);
    assert_eq!(RUNTIME.saves(), SAVES);
    let path = dir.path().join("private-name");
    fs::write(&path, program()).unwrap();
    for (region, slot, console) in [
        ("usa", Slot::SaturnOverseas, "us"),
        ("europe", Slot::SaturnOverseas, "eu-pal"),
        ("japan", Slot::SaturnJapan, "jp"),
    ] {
        config.options.insert(REGION.into(), region.into());
        assert_eq!(RUNTIME.console(&config, &key), console);
        let err = prepare(&config, dir.path()).err().unwrap();
        let StartError::Firmware(FirmwareError {
            fault: FirmwareFault::Missing(missing),
            ..
        }) = err
        else {
            panic!("{err}")
        };
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].slot, slot);
        assert_eq!(missing[0].sha1, images(slot).next().unwrap().sha1);
        config
            .bios
            .insert(slot.key().into(), path.to_str().unwrap().into());
        let err = prepare(&config, dir.path()).err().unwrap();
        assert!(!err.to_string().contains("private-name"));
        assert!(matches!(
            err,
            StartError::Firmware(FirmwareError {
                fault: FirmwareFault::Unusable { .. },
                ..
            })
        ));
        config.bios.clear();
    }
    config
        .game_options
        .entry(key.clone())
        .or_default()
        .insert(REGION.into(), "europe".into());
    assert_eq!(RUNTIME.console(&config, &key), "eu-pal");
    assert_eq!(RUNTIME.console(&config, "other"), "jp");
}

#[test]
fn the_console_refuses_cartridges_and_inconsistent_media_lists() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config::default();
    let bad = |content| {
        let result = RUNTIME.prepare(&StartRequest {
            config: &config,
            key: "",
            firmware: dir.path(),
            content: &content,
        });
        assert!(matches!(result, Err(StartError::Content(_))));
    };
    bad(crate::tool::empty_console(Family::Dc));
    let mut supplied = crate::tool::cartridge(Family::Saturn, &[0; 8]);
    assert!(matches!(
        RUNTIME.check_medium("cartridge", &supplied.media[0]),
        Err(StartError::NoSlot { .. })
    ));
    bad(supplied.clone());
    let mut missing = supplied.clone();
    missing.media.clear();
    bad(missing);
    supplied.id.media.clear();
    bad(supplied);
}

#[test]
fn a_streamed_disc_uses_its_own_region_and_the_shared_console_saves() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("game.iso");
    let mut bytes = vec![0; 32 * 2048];
    bytes[..16].copy_from_slice(b"SEGA SEGASATURN ");
    fs::write(&image, bytes).unwrap();
    let disc = top_content::stream_disc(
        &image,
        &top_content::ImportOptions::new(),
        &top_content::StreamOptions::default(),
    )
    .unwrap();
    assert!(disc.toc().sectors().is_empty());
    let key = crate::content_key::saturn_disc(disc.fingerprint());
    assert!(crate::content_key::is_saturn_disc(&key));
    let mut config = Config::default();
    config
        .game_options
        .entry(key.clone())
        .or_default()
        .insert(REGION.into(), "japan".into());
    let error = RUNTIME
        .prepare_disc(&config, dir.path(), &disc)
        .err()
        .unwrap();
    let StartError::Firmware(FirmwareError {
        fault: FirmwareFault::Missing(images),
        ..
    }) = error
    else {
        panic!("{error}");
    };
    assert_eq!(images[0].slot, Slot::SaturnJapan);
    assert_eq!(RUNTIME.console(&config, &key), "jp");
    assert_eq!(RUNTIME.console(&config, "saturn-empty"), "us");
    let Some(bios) = std::env::var_os("TOP_SATURN_JP_101") else {
        return;
    };
    config.bios.insert(
        Slot::SaturnJapan.key().into(),
        bios.to_str().unwrap().into(),
    );
    let prepared = RUNTIME.prepare_disc(&config, dir.path(), &disc).unwrap();
    let medium = prepared.id.disc(0).unwrap();
    assert_eq!(medium.digest, disc.fingerprint());
    assert_eq!(medium.scheme, top_content::MediumScheme::Fingerprint);
    assert_eq!(medium.size, 182 * 2448);
    assert_eq!(
        prepared.start.expected_saves().unwrap(),
        [(RAM.into(), 32768)]
    );
    prepared.start.session().unwrap();
}

/// Opt in with a folder containing a verified boot ROM of each stock group.
/// Run with --release. No image, capture or save file is written.
#[test]
fn saturn_retail_boot_with_no_disc_produces_a_picture_and_sound() {
    let Some(dir) = std::env::var_os("TOP_SATURN_BIOS_DIR") else {
        return;
    };
    for (region, slot, stem) in [
        ("usa", Slot::SaturnOverseas, "us"),
        ("japan", Slot::SaturnJapan, "jp"),
    ] {
        let mut config = Config::default();
        config.options.insert(REGION.into(), region.into());
        let mut start = prepare(&config, Path::new(&dir)).unwrap();
        assert_eq!(start.facts().firmware[0].0.slot, slot);
        assert_eq!(
            start.expected_saves().unwrap(),
            [(format!("saturn-backup-{stem}.sav"), 32768)]
        );
        start.set_clock(ClockChoice::Fixed(CivilTime::Y2000));
        let mut session = start.session().unwrap();
        let mut frame = crate::tool::Frame::default();
        let mut peak = 0;
        for _ in 0..920 {
            frame = crate::tool::run_frame(session.as_mut(), &frame).unwrap();
            peak = peak.max(frame.peak);
        }
        assert!(frame.visible, "{region}");
        assert!(peak > 0, "{region}");
    }
}
