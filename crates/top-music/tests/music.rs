// SPDX-License-Identifier: MPL-2.0
use sha2::{Digest, Sha256};
use top_music::{
    Effect, Id, Note, Row,
    compiler::{self, Error, Limit, Location, Options},
    driver::{
        Tick, Write,
        timing::{
            DAC_DATA, DAC_FM, DAC_PSG, DAC_RESELECT, DAC_SLOT, FIRST_SLOT, FM_DATA, MCLK_PER_T,
            PLAIN_FM, PLAIN_PSG, PLAIN_SLOT,
        },
    },
    format::{load_instrument, load_song, read_instrument, read_song, save_instrument, save_song},
};
use top_sound_rig::{MdWrite, Opn2Part, SoundRig};

const GROOVE: &str = include_str!("fixtures/groove.topsong");
const DAC: &str = include_str!("fixtures/dac.topsong");
const INSTRUMENT: &str = include_str!("fixtures/dac.topinst");

#[test]
fn round_trips_and_failed_save_preserves_previous_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.topsong");
    for authored in [GROOVE, DAC] {
        let song = read_song(authored).unwrap();
        save_song(&path, &song).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(song, load_song(&path).unwrap());
        save_song(&path, &song).unwrap();
        assert_eq!(bytes, std::fs::read(&path).unwrap());
        let mut invalid = song;
        invalid.subsongs[0].orders[0][0] = Id(255);
        assert!(save_song(&path, &invalid).is_err());
        assert_eq!(bytes, std::fs::read(&path).unwrap());
    }
    let path = dir.path().join("voice.topinst");
    let file = read_instrument(INSTRUMENT).unwrap();
    save_instrument(&path, &file).unwrap();
    assert_eq!(load_instrument(&path).unwrap(), file);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn replacing_a_song_preserves_permissions() {
    use std::{fs, os::unix::fs::PermissionsExt};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.topsong");
    let song = read_song(GROOVE).unwrap();
    save_song(&path, &song).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    save_song(&path, &song).unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
}

#[test]
fn malformed_inputs_are_rejected() {
    for (from, to) in [
        ("version = 1", "version = 99"),
        ("version = 1", "version = 1\nextra = true"),
        ("engine = 1", "engine = 2"),
        ("target = \"md\"", "target = \"sms\""),
        ("speed = 4", "speed = 0"),
        ("speed = 4", "speed = 4\nspeed = 4"),
        ("speed = 4", "speed = 4\nunknown = 3"),
        ("[ext.example]", "[extension.example]"),
        ("C-4 01 7F", "C-4  01 7F"),
        ("C-4 01 7F", "H-4 01 7F"),
        ("C-4 01 7F", "C-4 09 7F"),
        ("C-4 01 7F", "C-4 01 FF"),
        ("0900 1003", "0901 1003"),
        ("0900 1003", "0900 1003 11FF"),
        ("0900 1003", "0900 1003 ... ... ..."),
        ("algorithm = 7", "algorithm = 8"),
        ("algorithm = 7", "algorithm = 7\nunknown = 0"),
        ("loop_start = 1", "loop_start = 3"),
    ] {
        assert!(
            read_song(&GROOVE.replace(from, to)).is_err(),
            "{from} → {to}"
        );
    }
    for (from, to) in [
        ("codec = \"u8\"", "codec = \"s8\""),
        ("rate = 11250", "rate = 0"),
        ("end = 7", "end = 9"),
        ("=\"\nsha256", "\"\nsha256"),
        ("sha256 = \"", "sha256 = \"00"),
        ("root_note = 48", "root_note = 120"),
    ] {
        assert!(INSTRUMENT.contains(from), "{from}");
        assert!(
            read_instrument(&INSTRUMENT.replace(from, to)).is_err(),
            "{from} → {to}"
        );
    }
}

fn bytes(write: MdWrite) -> [u8; 2] {
    match write {
        MdWrite::Opn2Address { part, reg } => [if part == Opn2Part::A { 0 } else { 2 }, reg],
        MdWrite::Opn2Data { part, value } => [if part == Opn2Part::A { 1 } else { 3 }, value],
        MdWrite::PsgWrite { value } => [4, value],
        MdWrite::Pcm(_) | MdWrite::Pwm { .. } => panic!("unexpected expansion write"),
    }
}

fn check_projection(ticks: &[Tick], field: u64, log: &top_sound_rig::EventLog, dac: bool) {
    for (index, record) in ticks.iter().enumerate() {
        let start = field * index as u64;
        let mut packed = Vec::new();
        record.encode(&mut packed);
        let mut data = packed.into_iter();
        let count = u16::from_le_bytes([data.next().unwrap(), data.next().unwrap()]);
        let mut expected = Vec::new();
        if dac && index == 0 {
            expected.push((0, [0, 0x2a]));
        }
        let mut add = |t, port, value| expected.push((start + t * MCLK_PER_T * 3, [port, value]));
        for slot in 0..u64::from(count) {
            let time = FIRST_SLOT + slot * if dac { DAC_SLOT } else { PLAIN_SLOT };
            if dac {
                add(time + DAC_DATA, 1, data.next().unwrap());
            }
            match data.next().unwrap() {
                part @ (0 | 2) => {
                    let address = time + if dac { DAC_FM } else { PLAIN_FM };
                    add(address, part, data.next().unwrap());
                    add(address + FM_DATA, part + 1, data.next().unwrap());
                    if dac {
                        add(time + DAC_RESELECT, 0, 0x2a);
                    }
                }
                4 => add(
                    time + if dac { DAC_PSG } else { PLAIN_PSG },
                    4,
                    data.next().unwrap(),
                ),
                6 => (),
                tag => panic!("unexpected tag {tag}"),
            }
        }
        assert_eq!(data.next(), None);
        let actual: Vec<_> = log
            .window(start..start + field)
            .iter()
            .map(|event| (event.tick, bytes(event.write)))
            .collect();
        assert_eq!(actual, expected);
    }
}

#[test]
fn driver_records_event_hashes_and_rig_audio() {
    for (fixture, dac, hash, audio_hash) in [
        (
            GROOVE,
            false,
            "775e2d7c464dd009857d00373bcb6068ad6f0478056d461d2aa72135937ab0e7",
            "bb2cf2dca5c3ee9dc11fef6ac8bf4de321f0e83c8e6735fd3a7d8c18404804ab",
        ),
        (
            DAC,
            true,
            "d1ff50991f2eb93b86060c46a97e7443b5bd4890216018cf249c0e2875238176",
            "792b2cbdfbeb47409954948e10b0d7d72fd9d96c619783df506fffba9d86fcf3",
        ),
    ] {
        let song = read_song(fixture).unwrap();
        let compiled = compiler::compile(&song, 0, Options::default()).unwrap();
        assert_eq!(compiled.driver.uses_dac(), dac);
        assert_eq!(
            compiled.driver.loop_tick(),
            if dac { None } else { Some(8) }
        );
        if let Tick::Dac(slots) = &compiled.driver.ticks()[0] {
            assert!(slots.iter().any(|slot| slot.pcm < 128));
            assert!(slots.iter().any(|slot| slot.pcm > 128));
            for tick in &compiled.driver.ticks()[..6] {
                let Tick::Dac(slots) = tick else {
                    panic!("expected DAC slots");
                };
                assert!(slots.iter().all(|slot| !matches!(
                    slot.companion,
                    Write::Fm {
                        part: Opn2Part::A,
                        reg: 0x28,
                        value: 6
                    }
                )));
            }
            assert!(slots.iter().all(|slot| !matches!(
                slot.companion,
                Write::Fm {
                    part: Opn2Part::B,
                    reg: 0xb2,
                    ..
                }
            )));
        }
        let end = compiled.driver.end_time();
        check_projection(
            compiled.driver.ticks(),
            song.render_profile.field_mclk() * 3,
            &compiled.events,
            dac,
        );
        let mut events = Sha256::new();
        for event in compiled.events.window(0..end) {
            events.update(event.tick.to_le_bytes());
            events.update(event.seq.to_le_bytes());
            events.update(bytes(event.write));
        }
        let mut rig = SoundRig::new(
            &compiled.events,
            song.render_profile == top_music::RenderProfile::Pal,
        );
        let mut audio = Sha256::new();
        let mut moving = false;
        let mut previous = [0; 2];
        rig.render_until(end, |_, frame| {
            moving |= frame != previous;
            previous = frame;
            for sample in frame {
                audio.update(sample.to_le_bytes());
            }
        });
        assert!(moving);
        let actual = (
            format!("{:x}", events.finalize()),
            format!("{:x}", audio.finalize()),
        );
        println!(
            "dac={dac} {actual:?} loop={:?}",
            compiled.driver.loop_tick()
        );
        assert_eq!((actual.0.as_str(), actual.1.as_str()), (hash, audio_hash));
    }
}

#[test]
fn precise_budget_and_resource_errors() {
    let mut song = read_song(GROOVE).unwrap();
    let error = compiler::compile(&song, 0, Options { host_reserve: 491 }).unwrap_err();
    assert!(matches!(
        error,
        Error::Budget {
            at: Location {
                subsong: 0,
                order: 0,
                row: 0,
                tick: 0
            },
            limit: Limit::PlainSlots,
            required: 2..,
            available: 1
        }
    ));
    let error =
        compiler::compile(&read_song(DAC).unwrap(), 0, Options { host_reserve: 210 }).unwrap_err();
    assert!(matches!(
        error,
        Error::Budget {
            limit: Limit::DacCompanions,
            available: 0,
            ..
        }
    ));
    let psg = Row {
        note: Note::Pitch(60),
        instrument: Some(Id(2)),
        volume: None,
        effects: vec![None],
    };
    song.subsongs[0].patterns[8].insert(Id(0), vec![psg.clone()]);
    song.subsongs[0].patterns[9].get_mut(&Id(0)).unwrap()[0] = Row {
        effects: vec![Some(Effect {
            command: 0x20,
            value: 0x31,
        })],
        ..psg
    };
    assert!(matches!(
        compiler::compile(&song, 0, Options::default()),
        Err(Error::Voice {
            at: Location {
                subsong: 0,
                order: 0,
                row: 0,
                tick: 0
            },
            channel: 8,
            ..
        })
    ));
}

#[test]
fn empty_tick_and_stop_encode_differently() {
    let mut bytes = Vec::new();
    Tick::Plain(Vec::new()).encode(&mut bytes);
    bytes.extend(top_music::driver::STOP);
    assert_eq!(bytes, [1, 0, 6, 0, 0]);
}

#[test]
fn break_selects_the_requested_row_and_combines_with_jump() {
    let mut song = read_song(GROOVE).unwrap();
    let sub = &mut song.subsongs[0];
    sub.orders.truncate(1);
    sub.orders.push(vec![Id(0); top_music::CHANNELS]);
    sub.orders.push(vec![Id(0); top_music::CHANNELS]);
    sub.patterns[1].insert(Id(1), vec![Row::default()]);
    sub.orders[2][1] = Id(1);
    sub.patterns[1].get_mut(&Id(0)).unwrap()[0].effects = vec![
        Some(Effect {
            command: 0xB,
            value: 2,
        }),
        Some(Effect {
            command: 0xD,
            value: 3,
        }),
    ];
    let compiled = compiler::compile(&song, 0, Options::default()).unwrap();
    assert_eq!(compiled.driver.ticks().len(), 5);
    assert_eq!(compiled.driver.loop_tick(), None);

    let sub = &mut song.subsongs[0];
    sub.patterns[1].get_mut(&Id(0)).unwrap()[0].effects[1] = Some(Effect {
        command: 0xD,
        value: 4,
    });
    assert!(matches!(
        compiler::compile(&song, 0, Options::default()),
        Err(Error::Break {
            order: 2,
            row: 4,
            ..
        })
    ));
}
