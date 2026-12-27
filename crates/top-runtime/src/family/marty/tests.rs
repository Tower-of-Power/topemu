// SPDX-License-Identifier: MPL-2.0
use std::{fs, path::Path, time::Duration};

use top_content::Family;
use top_core::marty::{FloppyImage, Part, blank_serial_rom};
use top_host_api::clock::HostInstant;

use super::*;
use crate::family::{check_ports, check_saves, of};

const NOW: u64 = 946_684_800;

fn host(utc: u64) -> ClockChoice {
    ClockChoice::Host(HostInstant {
        utc,
        offset_seconds: 0,
    })
}

fn open(folder: SaveFolder, clock: ClockChoice, title: u8) -> io::Result<Console> {
    let roms = firmware(title, &[0xfa, 0xf4]);
    Console::open(roms, blank_serial_rom(), None, clock, Some(folder))
}

fn firmware(title: u8, program: &[u8]) -> Roms {
    model_roms(Model::Console, title, program)
}

fn model_roms(board: Model, title: u8, program: &[u8]) -> Roms {
    let empty = vec![0; Part::Os.size()];
    let mut system = vec![title; Part::System.size()];
    system[0x3_fff0..][..5].copy_from_slice(&[0xea, 0, 0, 0, 0xf8]);
    system[0x3_8000..][..program.len()].copy_from_slice(program);
    Roms::for_model(board, |part| match part {
        Part::System => Some(&system[..]),
        part => Some(&empty[..part.size()]),
    })
    .unwrap()
}

fn start(dir: &Path, choice: ClockChoice, title: u8) -> Console {
    open(dir.to_owned().into(), choice, title).unwrap()
}

fn commit(mut console: Console) {
    let mut media = console.take_save_store().unwrap().start().unwrap();
    media.commit(Duration::ZERO, &mut console).unwrap();
    media.close(&mut console).unwrap();
}

#[test]
fn marty_ram_launch_uses_title_then_console_then_standard() {
    let dir = tempfile::tempdir().unwrap();
    let profile = top_content::Profile::from_key("fujitsu.marty").unwrap();
    let content = crate::start::Content::new(profile, []);
    let mut config = Config::default();
    let boot = |config: &Config| {
        Console::open_with_options(
            &StartRequest {
                config,
                key: "title",
                content: &content,
                firmware: dir.path(),
            },
            firmware(0, &[0xfa, 0xf4]),
            blank_serial_rom(),
            None,
            host(NOW),
            None,
        )
        .unwrap()
    };
    let rows = option_schema();
    assert_eq!(rows.len(), 5);
    let row = &rows[0];
    assert_eq!(row.key, RAM_KEY);
    assert_eq!(row.default, "2mib");
    assert!(row.takes_effect_on_load && row.allowed_in_integrity_mode());
    assert_eq!(row.values.len(), 2);
    assert!(of(Family::Marty).unwrap().options().is_empty());
    let check = |mut console: Console, key: &str, bytes| {
        let options = console.core().options();
        assert_eq!(options.schema(), rows);
        assert_eq!(options.value(RAM_KEY), Some(key));
        assert_eq!(options.value(MODEL_KEY), Some("console"));
        assert_eq!(options.value("other"), None);
        let machine = console.session.system().machine();
        assert_eq!(machine.main_ram().len(), bytes);
        assert_eq!(machine.vram().len(), 0x8_0000);
    };
    check(start(dir.path(), host(NOW), 0), "2mib", 0x20_0000);
    check(boot(&config), "2mib", 0x20_0000);
    for (value, bytes) in row.values.iter().zip([0x20_0000, 0x40_0000]) {
        config.options.insert(row.key.clone(), value.key.clone());
        check(boot(&config), &value.key, bytes);
    }
    config
        .game_options
        .entry("title".into())
        .or_default()
        .insert(RAM_KEY.into(), "2mib".into());
    check(boot(&config), "2mib", 0x20_0000);
}

#[test]
fn marty_car_model_selects_separate_console_files_and_no_floppy_unit() {
    let dir = tempfile::tempdir().unwrap();
    let profile = top_content::Profile::from_key("fujitsu.marty").unwrap();
    let content = crate::start::Content::new(profile, []);
    let mut config = Config::default();
    let rows = option_schema();
    let row = rows.iter().find(|row| row.key == MODEL_KEY).unwrap();
    assert_eq!(row.default, "console");
    assert!(row.takes_effect_on_load && row.allowed_in_integrity_mode());
    assert_eq!(row.values[1].key, "car");
    config.options.insert(MODEL_KEY.into(), "car".into());
    config
        .game_options
        .entry("home".into())
        .or_default()
        .insert(MODEL_KEY.into(), "console".into());
    let open = |key: &str, board| {
        assert_eq!(RUNTIME.console(&config, key), Model::id(board));
        Console::open_with_options(
            &StartRequest {
                config: &config,
                key,
                content: &content,
                firmware: dir.path(),
            },
            model_roms(board, 0, &[0xfa, 0xf4]),
            blank_serial_rom(),
            None,
            host(NOW),
            Some(dir.path().to_owned().into()),
        )
        .unwrap()
    };
    let mut car = open("title", Model::Car);
    assert_eq!(car.core().options().value(MODEL_KEY), Some("car"));
    assert!(car.saves().unwrap().image(FLOPPY).is_none());
    let settings = vec![0x42; SETTINGS_RAM_SIZE as usize];
    let backup = vec![0x35; BACKUP_RAM_SIZE as usize];
    car.session.saves().confirm(SETTINGS, &settings);
    car.session.saves().confirm(BACKUP, &backup);
    commit(car);
    let clock = names(Model::Car, SETTINGS).unwrap().clock.unwrap();
    assert!(dir.path().join(clock).is_file());
    let home = open("home", Model::Console);
    let [a, b] = home.session.system().machine().memory().battery_backed();
    assert_eq!((a.bytes()[0], b.bytes()[0]), (0, 0));
    commit(home);
    let again = open("second-title", Model::Car);
    let [a, b] = again.session.system().machine().memory().battery_backed();
    assert_eq!(a.bytes(), settings);
    assert_eq!(b.bytes(), backup);
}

#[test]
fn marty_car_rejects_foreign_sets_drives_and_ram_before_opening_saves() {
    let dir = tempfile::tempdir().unwrap();
    let saves = dir.path().join("saves");
    let profile = top_content::Profile::from_key("fujitsu.marty").unwrap();
    let content = crate::start::Content::new(profile, []);
    let mut config = Config::default();
    config.options.insert(MODEL_KEY.into(), "car".into());
    let open = |config: &Config, board, disk| {
        Console::open_with_options(
            &StartRequest {
                config,
                key: "title",
                content: &content,
                firmware: dir.path(),
            },
            model_roms(board, 0, &[0xfa, 0xf4]),
            blank_serial_rom(),
            disk,
            host(NOW),
            Some(saves.clone().into()),
        )
        .err()
        .unwrap()
    };
    let wrong = open(&config, Model::Console, None);
    assert_eq!(wrong.kind(), io::ErrorKind::InvalidInput);
    let drive = open(&config, Model::Car, Some(Disk::from(image(3))));
    assert_eq!(drive.kind(), io::ErrorKind::InvalidInput);
    assert!(drive.to_string().contains("floppy"));
    let request = StartRequest {
        config: &config,
        key: "title",
        content: &content,
        firmware: dir.path(),
    };
    let invalid = vec![0; Part::System.size()];
    for parts in [vec![], vec![invalid.as_slice()]] {
        let error =
            Console::open_firmware(&request, parts, None, host(NOW), Some(saves.clone().into()))
                .err()
                .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
    config.options.insert(RAM_KEY.into(), "4mib".into());
    assert!(open(&config, Model::Car, None).to_string().contains("RAM"));
    config.options.insert(MODEL_KEY.into(), "other".into());
    assert!(
        open(&config, Model::Console, None)
            .to_string()
            .contains("model")
    );
    assert!(!saves.exists());
}

#[test]
fn marty_invalid_ram_stops_before_touching_saves() {
    let dir = tempfile::tempdir().unwrap();
    let saves = dir.path().join("saves");
    let profile = top_content::Profile::from_key("fujitsu.marty").unwrap();
    let mut config = Config::default();
    config.options.insert(RAM_KEY.into(), "4mib".into());
    config
        .game_options
        .entry("title".into())
        .or_default()
        .insert(RAM_KEY.into(), "8mib".into());
    let error = Console::open_with_options(
        &StartRequest {
            config: &config,
            key: "title",
            content: &crate::start::Content::new(profile, []),
            firmware: dir.path(),
        },
        firmware(0, &[0xfa, 0xf4]),
        blank_serial_rom(),
        None,
        host(NOW),
        Some(saves.clone().into()),
    )
    .err()
    .unwrap();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("RAM"));
    assert!(!saves.exists());
}

#[test]
fn marty_runtime_declarations_match_every_unit_and_both_console_memories() {
    let dir = tempfile::tempdir().unwrap();
    let mut console = start(dir.path(), host(NOW), 0);
    let row = of(Family::Marty).unwrap();
    check_saves("marty", row.saves()).unwrap();
    assert_eq!(row.clocks()[0].role, SETTINGS.role(row.saves()));
    for port in row.ports() {
        for device in port.devices {
            console
                .core()
                .ports()
                .set_device(port.path.port, device.id)
                .unwrap();
            check_ports(row.ports(), console.core().ports()).unwrap();
        }
    }
}

#[test]
fn marty_files_share_ram_between_launches_and_advance_a_kept_clock_once() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut console = start(dir, host(NOW), 1);
    let settings = vec![0x51; SETTINGS_RAM_SIZE as usize];
    let backup = vec![0xb2; BACKUP_RAM_SIZE as usize];
    let saves = console.saves().unwrap();
    saves.confirm(SETTINGS, &settings);
    saves.confirm(BACKUP, &backup);
    commit(console);
    let rtc = dir.join(names(Model::Console, SETTINGS).unwrap().clock.unwrap());
    let bytes = fs::read(&rtc).unwrap();
    assert_eq!(KeptClock::decode(&bytes).unwrap().stamp, NOW);
    let later = start(dir, host(NOW + 37), 2);
    let [a, b] = later.session.system().machine().memory().battery_backed();
    assert_eq!(a.bytes(), settings);
    assert_eq!(b.bytes(), backup);
    assert_eq!(later.clock_readings()[0].origin.unwrap().away, Some(37));
    assert_eq!(later.session.system().machine().clock().time().second, 37);
    drop(later);
    let fixed = start(dir, ClockChoice::Fixed(CivilTime::Y2000), 3);
    assert_eq!(fixed.session.system().machine().clock().time().second, 0);
    commit(fixed);
    assert_eq!(fs::read(rtc).unwrap(), bytes);
}

#[test]
fn marty_a_foreign_clock_detaches_only_writable_settings_and_preserves_the_file() {
    use top_host_api::StateContext;

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let state = start(dir, host(NOW + 37), 1)
        .session
        .save_bytes(StateContext::File)
        .unwrap();
    commit(start(dir, host(NOW), 1));
    let rtc = dir.join(names(Model::Console, SETTINGS).unwrap().clock.unwrap());
    let saved = fs::read(&rtc).unwrap();
    for (choice, detached) in [
        (host(NOW), Some(DetachReason::Loaded)),
        (ClockChoice::Fixed(CivilTime::Y2000), None),
    ] {
        let mut console = start(dir, choice, 1);
        console
            .session
            .load_bytes(StateContext::File, &state)
            .unwrap();
        assert_eq!(console.session.system().machine().clock().time().second, 37);
        assert_eq!(console.session.saves().detached(SETTINGS), detached);
        assert_eq!(console.session.saves().detached(BACKUP), None);
        commit(console);
        assert_eq!(fs::read(&rtc).unwrap(), saved);
    }
}

#[test]
fn marty_invalid_clock_and_short_backup_are_left_untouched() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let rtc = dir.join(names(Model::Console, SETTINGS).unwrap().clock.unwrap());
    let backup = dir.join(names(Model::Console, BACKUP).unwrap().memory.unwrap());
    fs::write(&rtc, [0; KeptClock::SIZE]).unwrap();
    assert!(
        matches!(open(dir.to_owned().into(), host(NOW), 0), Err(e) if e.kind() == io::ErrorKind::InvalidData)
    );
    fs::write(&backup, [0x33]).unwrap();
    let mut console = open(
        SaveFolder {
            path: dir.to_owned(),
            leave_unfit: true,
        },
        host(NOW),
        0,
    )
    .unwrap();
    for id in [SETTINGS, BACKUP] {
        assert_eq!(
            console.saves().unwrap().detached(id),
            Some(DetachReason::Unfit)
        );
    }
    commit(console);
    assert_eq!(fs::read(rtc).unwrap(), [0; KeptClock::SIZE]);
    assert_eq!(fs::read(backup).unwrap(), [0x33]);
}

fn mount(folder: SaveFolder, disk: Disk) -> io::Result<Console> {
    Console::open(
        firmware(2, &[0xfa, 0xf4]),
        blank_serial_rom(),
        Some(disk),
        ClockChoice::Fixed(CivilTime::Y2000),
        Some(folder),
    )
}

fn image(fill: u8) -> FloppyImage {
    FloppyImage::open(&vec![fill; 1_261_568]).unwrap().remove(0)
}

fn overlay_path(dir: &Path, image: &FloppyImage) -> std::path::PathBuf {
    let base = image_medium(floppy::ROLE, image.bytes());
    let name = floppy_files(base.digest).unwrap().memory.unwrap();
    let digest = crate::attachment::digest_text(&base);
    assert_eq!(name, format!("marty-floppy-{digest}.topw"));
    dir.join(name)
}

// Write a sector through DMA channel zero. Halt between fields while the
// drive spins up. The reset stub enters at F800:0000 with zero-filled RAM.
fn sector_writer() -> Roms {
    fn out(code: &mut Vec<u8>, port: u16, value: u8) {
        let [lo, hi] = port.to_le_bytes();
        code.extend([0xba, lo, hi, 0xb0, value, 0xee]);
    }

    let mut code = vec![
        0xfa, 0x31, 0xc0, 0x8e, 0xd0, 0xbc, 0, 0x70, 0x8e, 0xd8, // SS:SP, DS
        0xc7, 0x06, 0x2c, 1, 0, 8, 0xc7, 0x06, 0x2e, 1, 0, 0xf8, // vector 4B
        0xc7, 0x06, 0, 0x10, 0xef, 0xbe, // first word at 1000h
    ];
    for (port, vector, cascade, mask) in [(0, 0x40, 0x80, 0x7f), (0x10, 0x48, 7, 0xf7)] {
        out(&mut code, port, 0x11);
        for value in [vector, cascade, 1, mask] {
            out(&mut code, port + 2, value);
        }
    }
    out(&mut code, 0x20c, 1);
    out(&mut code, 0x208, 0x12);
    // STI, HLT, CLI, IN AL, DX, TEST AL, 2, JZ back to STI.
    code.extend([0xfb, 0xf4, 0xfa, 0xec, 0xa8, 2, 0x74, 0xf8]);
    for (port, value) in [
        (0x204, 1),
        (0xa0, 2),
        (0xa1, 0),
        (0xaa, 0x48),
        (0xa2, 0xff),
        (0xa3, 3),
        (0xa4, 0),
        (0xa5, 0x10),
        (0xa6, 0),
        (0xa7, 0),
        (0xaf, 0x0e),
        (0x200, 0xa0),
    ] {
        out(&mut code, port, value);
    }
    code.extend([0xfa, 0xf4]);
    code.resize(0x800, 0);
    code.extend([0x50, 0x52]); // save AX and DX, clear the field interrupt
    out(&mut code, 0x5ca, 0);
    out(&mut code, 0x10, 0x20);
    out(&mut code, 0, 0x20);
    code.extend([0x5a, 0x58, 0xcf]);
    firmware(1, &code)
}

#[test]
fn marty_guest_dma_write_reopens_under_another_title_without_base_bytes() {
    use crate::tool;

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    // A recognizable run in sector two must stay out of the writes file.
    let mut dump = vec![0x37; 1_261_568];
    dump[1024..2048].fill(0x69);
    let original = FloppyImage::open(&dump).unwrap().remove(0);
    let save_file = overlay_path(dir, &original);
    let mut console = Console::open(
        sector_writer(),
        blank_serial_rom(),
        Some(Disk::from(original.clone())),
        ClockChoice::Fixed(CivilTime::Y2000),
        Some(dir.to_owned().into()),
    )
    .unwrap();
    let mut frame = tool::Frame::default();
    for _ in 0..60 {
        frame = tool::run_frame(console.core(), &frame).unwrap();
    }
    let disk = console.session.system().machine().disk().unwrap();
    let writes = disk.writes().unwrap();
    assert!(writes.windows(4).any(|w| w == [0xef, 0xbe, 0, 0]));
    assert!(writes.windows(32).any(|w| w == [0x69; 32]));
    assert_eq!(disk.image(), Some(&original));
    let patch = disk.overlay();
    assert_eq!(
        console.session.saves().image(FLOPPY),
        Some(patch.as_slice())
    );
    commit(console);

    let bytes = fs::read(&save_file).unwrap();
    assert!(bytes.starts_with(b"TOPW\0\x01"));
    assert!(!bytes.windows(32).any(|w| w == [0x69; 32]));
    let mut next = mount(dir.to_owned().into(), Disk::from(original.clone())).unwrap();
    let disk = next.session.system().machine().disk().unwrap();
    assert_eq!(disk.writes(), Some(writes));
    assert_eq!(disk.image(), Some(&original));
    assert_eq!(next.session.saves().offer(FLOPPY), None);
    commit(next);
    assert_eq!(fs::read(save_file).unwrap(), bytes);
}

#[test]
fn marty_floppy_switch_persists_without_writes_and_allows_explicit_unlock() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let original = image(3);
    let path = overlay_path(dir, &original);
    let start = |disk| mount(dir.to_owned().into(), disk).unwrap();
    commit(start(Disk::from(original.clone())));
    assert!(!path.exists());
    for protected in [true, false] {
        commit(start(Disk::new(original.clone(), protected)));
        let console = start(Disk::from(original.clone()));
        let machine = console.session.system().machine();
        assert_eq!(
            machine.peek_io().floppy.unwrap().drive().protected,
            protected
        );
        assert_eq!(machine.disk().unwrap().writes(), None);
        commit(console);
    }
    let other = image(4);
    commit(start(Disk::from(other.clone())));
    assert!(!overlay_path(dir, &other).exists());
}

#[test]
fn marty_d88_protection_and_save_names_belong_to_individual_disks() {
    use top_host_api::{ResetKind, StateContext};

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    // Two unformatted D88 disks and some container padding.
    let mut disk = vec![0; 688];
    disk[0x1b] = 0x20;
    disk[0x1c..0x20].copy_from_slice(&688_u32.to_le_bytes());
    let mut container = disk.clone();
    disk[0x1a] = 0x10;
    container.extend_from_slice(&disk);
    container.extend([0xe5; 32]);
    let mut images = floppy::read_floppies(&container, false).unwrap();
    let protected = images.pop().unwrap().image;
    assert_eq!(protected.bytes(), disk);
    let other = images.pop().unwrap().image;
    commit(mount(dir.to_owned().into(), Disk::new(other.clone(), true)).unwrap());
    let mut console = mount(dir.to_owned().into(), Disk::from(protected.clone())).unwrap();
    let state = console.session.save_bytes(StateContext::File).unwrap();
    console
        .session
        .load_bytes(StateContext::File, &state)
        .unwrap();
    console.session.reset(ResetKind::PowerOn).unwrap();
    let machine = console.session.system().machine();
    assert!(machine.peek_io().floppy.unwrap().drive().protected);
    assert!(!machine.disk().unwrap().protected());
    assert_eq!(console.session.saves().image(FLOPPY), Some(&[0, 1][..]));
    commit(console);
    assert!(overlay_path(dir, &other).exists());
    assert!(!overlay_path(dir, &protected).exists());
}

fn with_writes(base: &FloppyImage, value: u8) -> Disk {
    let mut disk = Disk::from(base.clone());
    let mut patch = vec![0, 1, 0, 0, 3, 0x68, 1];
    patch.resize(7 + 10_416 + 1_302, 0);
    patch[7] = value;
    disk.load_overlay(&patch).unwrap();
    disk
}

#[test]
fn marty_preloaded_floppy_writes_survive_and_conflicting_writes_are_refused() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let base = image(7);
    let save_file = overlay_path(dir, &base);
    let mount_patch = |value| mount(dir.to_owned().into(), with_writes(&base, value));
    commit(mount_patch(1).unwrap());
    let before = fs::read(&save_file).unwrap();
    let mut same = mount_patch(1).unwrap();
    assert!(same.session.saves().waiting().next().is_none());
    commit(same);
    assert!(matches!(mount_patch(2), Err(e) if e.kind() == io::ErrorKind::InvalidInput));
    assert_eq!(fs::read(save_file).unwrap(), before);
}

#[test]
fn marty_rejects_foreign_torn_and_invalid_tracks_or_leaves_them_detached() {
    use sha2::{Digest as _, Sha256};

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let original = image(5);
    let path = overlay_path(dir, &original);
    commit(mount(dir.to_owned().into(), Disk::new(original.clone(), true)).unwrap());
    let valid = fs::read(&path).unwrap();
    let mut invalid = valid.clone();
    let end = invalid.len() - 32;
    invalid[end - 1] = 9; // unknown track version, correct envelope checksum
    let checksum = Sha256::digest(&invalid[..end]);
    invalid[end..].copy_from_slice(&checksum);
    let mut torn = valid.clone();
    torn.pop();
    for (base, bytes) in [
        (original.clone(), invalid),
        (original, torn),
        (image(6), valid),
    ] {
        let path = overlay_path(dir, &base);
        fs::write(&path, &bytes).unwrap();
        let start = |leave_unfit, disk| {
            mount(
                SaveFolder {
                    path: dir.to_owned(),
                    leave_unfit,
                },
                disk,
            )
        };
        for preloaded in [false, true] {
            let supplied = || {
                if preloaded {
                    with_writes(&base, 3)
                } else {
                    Disk::from(base.clone())
                }
            };
            assert!(matches!(
                start(false, supplied()),
                Err(e) if e.kind() == io::ErrorKind::InvalidData
            ));
            let disk = supplied();
            let expected = disk.overlay();
            let mut console = start(true, disk).unwrap();
            let saves = console.session.saves();
            assert_eq!(saves.detached(FLOPPY), Some(DetachReason::Unfit));
            assert_eq!(saves.image(FLOPPY), Some(expected.as_slice()));
            assert_eq!(saves.detached(SETTINGS), None);
            commit(console);
        }
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}

fn open_with_config(dir: &Path, config: &Config) -> io::Result<Console> {
    let profile = top_content::Profile::from_key("fujitsu.marty").unwrap();
    let content = crate::start::Content::new(profile, []);
    Console::open_with_options(
        &StartRequest {
            config,
            key: "title",
            content: &content,
            firmware: dir,
        },
        firmware(0, &[0xfa, 0xf4]),
        blank_serial_rom(),
        None,
        host(NOW),
        None,
    )
}

#[test]
fn marty_enhancement_options_parse_override_and_reject_invalid_values() {
    use top_host_api::EnhancementClass;

    let dir = tempfile::tempdir().unwrap();
    let rows = option_schema();
    for (key, default) in [
        (SPRITE_LIMIT_OFF_KEY, "off"),
        (CD_SPEED_KEY, "1x"),
        (CPU_CLOCK_KEY, "1x"),
    ] {
        let row = rows.iter().find(|row| row.key == key).unwrap();
        assert_eq!(row.default, default);
        assert!(row.takes_effect_on_load);
        assert!(!row.allowed_in_integrity_mode());
        assert_eq!(row.enhancement, Some(EnhancementClass::MachineAltering));
    }

    let stock = open_with_config(dir.path(), &Config::default()).unwrap();
    assert_eq!(
        stock.session.system().machine().enhancements(),
        Enhancements::STOCK
    );

    let mut config = Config::default();
    config
        .options
        .insert(SPRITE_LIMIT_OFF_KEY.into(), "on".into());
    config.options.insert(CD_SPEED_KEY.into(), "4x".into());
    config.options.insert(CPU_CLOCK_KEY.into(), "3/2".into());
    config
        .game_options
        .entry("title".into())
        .or_default()
        .insert(CPU_CLOCK_KEY.into(), "2x".into());
    let enhanced = open_with_config(dir.path(), &config).unwrap();
    assert_eq!(
        enhanced.session.system().machine().enhancements(),
        Enhancements {
            sprite_limit_off: true,
            cd_speed: CdSpeed::X4,
            cpu_clock: CpuClock::X2,
        }
    );

    for (key, bad_value) in [
        (SPRITE_LIMIT_OFF_KEY, "maybe"),
        (CD_SPEED_KEY, "16x"),
        (CPU_CLOCK_KEY, "11/10"),
    ] {
        let mut bad = Config::default();
        bad.options.insert(key.into(), bad_value.into());
        assert!(matches!(
            open_with_config(dir.path(), &bad),
            Err(error) if error.kind() == io::ErrorKind::InvalidInput
        ));
    }
}

#[test]
fn marty_runtime_session_gates_integrity_claims_on_enhancements() {
    use top_host_api::{EnhancementClass, refused_class};
    use top_session::execution::{ClaimRefusal, admit_claim};

    let dir = tempfile::tempdir().unwrap();
    let mut stock = open_with_config(dir.path(), &Config::default()).unwrap();
    let inspected = crate::session::Inspected::of(&mut stock, &[]);
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert_eq!(refused_class(claim, &inspected.entries), None);
        assert_eq!(
            admit_claim(inspected.execution.as_ref(), claim, &inspected.entries),
            Ok(())
        );
    }
    assert!(stock.set_integrity_mode(true).is_ok());
    assert_eq!(stock.debugger_status(), (true, false));
    assert!(stock.set_integrity_mode(false).is_ok());

    let mut stock_verify = open_with_config(dir.path(), &Config::default()).unwrap();
    let hold = stock_verify.verify_gate().unwrap().enter_verify().unwrap();
    assert!(stock_verify.verify_gate().unwrap().holds_verify());
    stock_verify.verify_gate().unwrap().leave_verify(hold);

    let mut config = Config::default();
    config.options.insert(CD_SPEED_KEY.into(), "4x".into());
    let mut enhanced = open_with_config(dir.path(), &config).unwrap();
    let inspected = crate::session::Inspected::of(&mut enhanced, &[]);
    for claim in [
        IntegrityClaim::Hardcore,
        IntegrityClaim::Ranked,
        IntegrityClaim::Verify,
    ] {
        assert_eq!(
            refused_class(claim, &inspected.entries),
            Some(EnhancementClass::MachineAltering)
        );
        assert_eq!(
            admit_claim(inspected.execution.as_ref(), claim, &inspected.entries),
            Err(ClaimRefusal::Settings)
        );
    }
    assert!(matches!(
        enhanced.set_integrity_mode(true),
        Err(DebugError::IntegrityOption(_))
    ));
    assert!(matches!(
        enhanced.verify_gate().unwrap().enter_verify(),
        Err(DebugError::IntegrityOption(_))
    ));
}
