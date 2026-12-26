// SPDX-License-Identifier: MPL-2.0
use std::{fs, path::Path, time::Duration};

use top_content::Family;
use top_core::marty::{Part, blank_serial_rom};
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
    let empty = vec![0; Part::Os.size()];
    let mut system = vec![title; Part::System.size()];
    system[0x3_fff0..][..2].copy_from_slice(&[0xfa, 0xf4]);
    let roms = Roms::new(|part| match part {
        Part::System => Some(&system[..]),
        part => Some(&empty[..part.size()]),
    })
    .unwrap();
    Console::open(roms, blank_serial_rom(), None, clock, Some(folder))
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
    let rtc = dir.join(names(SETTINGS).unwrap().clock.unwrap());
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
    let rtc = dir.join(names(SETTINGS).unwrap().clock.unwrap());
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
    let rtc = dir.join(names(SETTINGS).unwrap().clock.unwrap());
    let backup = dir.join(names(BACKUP).unwrap().memory.unwrap());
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
