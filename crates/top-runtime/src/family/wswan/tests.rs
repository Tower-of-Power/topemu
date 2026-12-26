// SPDX-License-Identifier: MPL-2.0
//! Power cycles with locally assembled cartridges and the real save writer.

use std::{fs, path::Path, time::Duration};

use top_host_api::clock::{ClockValue, HostInstant};

use super::*;
use crate::{
    family::{check_ports, check_saves},
    save_media::SaveMedia,
    tool::{Frame, cartridge, run_frame},
};

fn start(config: &Config, title: u8, save: u8, clock: bool, code: &[u8]) -> Start {
    let mut rom = vec![0; 0x1_0000];
    rom[..code.len()].copy_from_slice(code);
    rom[code.len()] = 0xf4;
    let footer = &mut rom[0xfff0..];
    footer[..5].copy_from_slice(&[0xea, 0, 0, 0, 0xf0]);
    footer[7] = title & 1;
    footer[8] = title;
    footer[11] = save;
    footer[12] = 4;
    footer[13] = u8::from(clock);
    Start::prepare(&StartRequest {
        config,
        key: "game",
        content: &cartridge(Family::Wswan, &rom),
        firmware: Path::new(""),
    })
    .unwrap()
}

fn open(start: &Start, dir: &Path) -> Console {
    start.boot(Some(dir.to_owned().into())).unwrap()
}

fn close(mut console: Console) {
    let mut worker = SaveMedia::take(&mut console).unwrap().unwrap();
    worker.commit(Duration::ZERO, &mut console).unwrap();
    worker.close(&mut console).unwrap();
}

fn write_word(port: u8) -> Vec<u8> {
    // EWEN followed by WRITE 1,1234h on the short command interface.
    [
        (2, 0x30),
        (3, 1),
        (4, 0x40),
        (0, 0x34),
        (1, 0x12),
        (2, 0x41),
        (4, 0x20),
    ]
    .into_iter()
    .flat_map(|(offset, value)| [0xb0, value, 0xe6, port + offset])
    .collect()
}

#[test]
fn wswan_footer_and_override_select_a_console_and_its_devices() {
    check_saves("wswan", SAVES).unwrap();
    let mut config = Config::default();
    let mono = start(&config, 0, 0, false, &[]);
    let color = start(&config, 1, 0, false, &[]);
    assert_eq!(mono.model, Model::Aswan);
    assert_eq!(color.model, Model::Sphinx);
    assert_eq!(
        mono.expected_saves().unwrap(),
        [("wswan-eeprom-swan.eep".into(), 128)]
    );
    let session = color.boot(None).unwrap().session;
    check_ports(PORTS, &session).unwrap();
    assert!(session.clock_reading().is_none());
    config.options.insert(MODEL_KEY.into(), "crystal".into());
    let crystal = start(&config, 0, 0, false, &[]);
    assert_eq!(crystal.model, Model::Sphinx2);
    config
        .game_options
        .entry("game".into())
        .or_default()
        .insert(MODEL_KEY.into(), "swan".into());
    assert_eq!(start(&config, 1, 0, false, &[]).model, Model::Aswan);
    assert!(
        WonderSwan
            .check_medium("cartridge", &Medium::Bytes(vec![0; 16].into()))
            .is_err()
    );
}

#[test]
fn wswan_vsync_measures_the_whole_frame_step() {
    let short = [0xb0, 0, 0xe6, 0x16];
    // The first scan ends after line 144. Subsequent scans include the
    // blanking interval. One-line fields alternately join in 80s and 79s.
    let regular = [145 * 1024, FIELD_TICKS];
    let joined = [80 * 1024, 79 * 1024];
    for (code, steps) in [(&[][..], regular), (&short[..], joined)] {
        let game = start(&Config::default(), 0, 0, false, code);
        let mut console = game.boot(None).unwrap();
        let nominal = console.fixed_vsync_field().unwrap();
        assert_eq!((nominal.ticks, nominal.tolerance), (162_816, 0));
        assert!(console.take_field_cadence().is_none());
        for ticks in steps {
            run_frame(console.core(), &Frame::default()).unwrap();
            let measured = console.take_field_cadence().unwrap();
            assert_eq!((measured.ticks, measured.aligned), (ticks, true));
            assert!(console.take_field_cadence().is_none());
        }
    }
}

#[test]
fn wswan_two_games_share_one_owner_but_other_models_and_saves_are_separate() {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    let mut config = Config::default();
    let mut code = write_word(0xba);
    code.extend(write_word(0xc4));
    let game = start(&config, 1, 0x10, false, &code);
    let mut first = open(&game, dir);
    run_frame(first.core(), &Frame::default()).unwrap();
    close(first);
    let other = start(&config, 3, 0x10, false, &[]);
    let second = open(&other, dir);
    assert_eq!(&second.session.console_eeprom()[2..4], &[0x34, 0x12]);
    assert_eq!(second.session.console_eeprom()[0x78], 3);
    assert_eq!(&second.session.cartridge_save()[2..4], &[0, 0]);
    close(second);
    // Both color models have 2 KiB. They must still use different files.
    config.options.insert(MODEL_KEY.into(), "crystal".into());
    let crystal = start(&config, 1, 0x10, false, &code);
    let again = open(&crystal, dir);
    assert_eq!(&again.session.console_eeprom()[2..4], &[0, 0]);
    assert_eq!(&again.session.cartridge_save()[2..4], &[0x34, 0x12]);
    close(again);
    assert!(dir.join("wswan-eeprom-color.eep").is_file());
    assert!(dir.join("wswan-eeprom-crystal.eep").is_file());
}

#[test]
fn wswan_sram_survives_close_and_a_bad_size_is_not_overwritten() {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    let code = [0xb8, 0, 0x10, 0x8e, 0xd8, 0xc6, 6, 3, 0, 0x5a];
    let game = start(&Config::default(), 0, 2, false, &code);
    let mut first = open(&game, dir);
    run_frame(first.core(), &Frame::default()).unwrap();
    close(first);
    assert!(!dir.join("wswan-eeprom-swan.eep").exists());
    let second = open(&game, dir);
    assert_eq!(second.session.cartridge_save()[3], 0x5a);
    close(second);
    let names = game.expected_saves().unwrap();
    let (name, length) = &names[1];
    assert_eq!(*length, 32768);
    let path = dir.join(name);
    fs::write(&path, [1, 2, 3]).unwrap();
    let error = game.boot(Some(dir.to_owned().into())).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(fs::read(path).unwrap(), [1, 2, 3]);
}

#[test]
fn wswan_clock_only_board_writes_no_sram_and_fixed_time_leaves_the_clock_alone() {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path();
    let mut game = start(&Config::default(), 0, 0, true, &[]);
    let at = |utc| {
        ClockChoice::Host(HostInstant {
            utc,
            offset_seconds: 0,
        })
    };
    let now = CivilTime::Y2000.seconds() + 500;
    game.set_clock(at(now));
    let mut first = open(&game, dir);
    run_frame(first.core(), &Frame::default()).unwrap();
    close(first);
    let files = game.media().unwrap().pop().unwrap().1;
    assert!(files.memory.is_none());
    let path = dir.join(files.clock.unwrap());
    let kept = fs::read(&path).unwrap();
    game.set_clock(FIXED);
    let fixed = open(&game, dir);
    assert_eq!(
        fixed.clock_readings()[0].value,
        ClockValue::Date(Some(CivilTime::Y2000))
    );
    close(fixed);
    assert_eq!(fs::read(&path).unwrap(), kept);
    game.set_clock(at(now + 600));
    let resumed = open(&game, dir);
    assert_eq!(
        resumed.clock_readings()[0].value,
        ClockValue::Date(CivilTime::new(now + 600))
    );
    close(resumed);
}
