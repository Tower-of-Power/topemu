// SPDX-License-Identifier: MPL-2.0
//! The Supercharger console: a synthetic loader reading the comparator from a
//! recorded tape, and the real BIOS when the media is supplied.
extern crate std;
use alloc::{boxed::Box, vec, vec::Vec};

use super::tests::{file, play, positional};
use super::*;

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;
const NTSC: u64 = 161_079_525;

/// A loader that counts the edges of the comparator: it clears $80 (the last
/// level) and $81 (the edge count), then polls $1FF9 and counts each change.
const LOADER: &[u8] = &[
    0xa9, 0x00, // LDA #0
    0x85, 0x80, // STA $80
    0x85, 0x81, // STA $81
    0xad, 0xf9, 0xff, // loop: LDA $FFF9
    0x29, 0x01, // AND #1
    0xc5, 0x80, // CMP $80
    0xf0, 0xf7, // BEQ loop
    0x85, 0x80, // STA $80
    0xe6, 0x81, // INC $81
    0x4c, 0x06, 0xf8, // JMP loop
];

fn bios(tweak: u8) -> Box<[u8]> {
    let mut image = vec![0xea; 2048];
    image[..LOADER.len()].copy_from_slice(LOADER);
    image[0x700] = tweak;
    image[0x7fc..0x7fe].copy_from_slice(&0xf800_u16.to_le_bytes());
    image.into()
}

fn config() -> Config {
    Config {
        scheme: Scheme::Ar,
        ..Config::default()
    }
}

fn wav(rate: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + u32::try_from(data.len()).unwrap()).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&[1, 0, 1, 0]);
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&[1, 0, 8, 0]);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    out.extend_from_slice(data);
    out
}

/// A tape of 100 periods of a 1 kHz square wave sampled at 8 kHz: four high
/// samples then four low, the first sample high.
fn square(low: u8) -> TapeMedia {
    let mut data = Vec::new();
    for _ in 0..100 {
        data.extend([255; 4]);
        data.extend([low; 4]);
    }
    TapeMedia::Wav(wav(8_000, &data).into())
}

fn machine(media: &TapeMedia, tweak: u8) -> System<A2600> {
    System::a2600_power_on_supercharger(config(), media, bios(tweak), INSTANCE).unwrap()
}

fn playing(media: &TapeMedia) -> System<A2600> {
    let mut machine = machine(media, 0);
    machine
        .a2600_submit_input(Time::md(0), Input::Tape(TapeKey::Play))
        .unwrap();
    machine
}

#[test]
fn the_loader_sees_every_edge_of_a_playing_tape_and_none_of_a_stopped_one() {
    let media = square(0);
    let mut machine = playing(&media);
    // The tape lasts 0.1 s. It rises at sample 0 and changes level every four
    // samples, so the loader counts 200 edges.
    play(&mut machine, 12 * NTSC / 100);
    let edges = machine.a2600_peek(0x81);
    assert!((199..=201).contains(&edges), "{edges} edges");
    let status = machine.a2600_tape_status().unwrap();
    assert!(status.playing);
    assert_eq!(status.length, 800);
    assert_eq!(status.rate, 8_000);

    let mut idle = self::machine(&media, 0);
    play(&mut idle, 12 * NTSC / 100);
    assert_eq!(idle.a2600_peek(0x81), 0);
    assert!(!idle.a2600_tape_status().unwrap().playing);
}

#[test]
fn deck_keys_are_timestamped_and_refused_without_a_cassette_or_load() {
    let media = square(0);
    let mut machine = machine(&media, 0);
    assert_eq!(
        machine.a2600_submit_input(Time::md(0), Input::Tape(TapeKey::Cue(1))),
        Err(SubmitError::Invalid)
    );
    machine
        .a2600_submit_input(Time::md(0), Input::Tape(TapeKey::Cue(0)))
        .unwrap();
    machine
        .a2600_submit_input(Time::md(1_000_000), Input::Tape(TapeKey::Play))
        .unwrap();
    // The key takes effect at its own tick, not before.
    play(&mut machine, 999_999);
    assert!(!machine.a2600_tape_status().unwrap().playing);
    play(&mut machine, 1_000_001);
    assert!(machine.a2600_tape_status().unwrap().playing);
    assert_eq!(
        machine.a2600_submit_input(Time::md(0), Input::Tape(TapeKey::Stop)),
        Err(SubmitError::Past)
    );

    let mut cartridge = super::tests::boot(Config::default(), &super::tests::program(&[0x02]));
    assert_eq!(
        cartridge.a2600_submit_input(Time::md(0), Input::Tape(TapeKey::Play)),
        Err(SubmitError::Invalid)
    );
    assert!(cartridge.a2600_tape_status().is_none());
}

#[test]
fn splits_and_restores_agree_with_a_straight_run() {
    let media = square(0);
    let until = 8_000_000;
    let mut straight = playing(&media);
    play(&mut straight, until);
    let expected = positional(&straight);
    assert_ne!(straight.a2600_peek(0x81), 0);
    for edge in [2 * CPU_TICKS, 3_652_001, 4_000_000] {
        let mut split = playing(&media);
        play(&mut split, edge);
        let mut slot = split.slot();
        split.save(&mut slot).unwrap();
        let saved = file(&split);
        play(&mut split, until);
        assert_eq!(positional(&split), expected, "split at {edge}");
        split.load(&mut slot).unwrap();
        play(&mut split, until);
        assert_eq!(positional(&split), expected, "restored at {edge}");
        let mut from_file = machine(&media, 0);
        from_file
            .a2600_load_file(&saved, &mut from_file.a2600_file_tools().unwrap())
            .unwrap();
        play(&mut from_file, until);
        assert_eq!(positional(&from_file), expected, "File at {edge}");
    }
}

#[test]
fn the_cassette_and_the_bios_are_part_of_the_state_identity() {
    let media = square(0);
    let mut source = playing(&media);
    play(&mut source, 1_000_000);
    let saved = file(&source);
    for (case, mut other) in [
        ("another tape", machine(&square(1), 0)),
        ("another BIOS", machine(&media, 1)),
    ] {
        assert!(
            other
                .a2600_load_file(&saved, &mut other.a2600_file_tools().unwrap())
                .is_err(),
            "{case}"
        );
    }
    // A cartridge of the same size is not this machine either.
    let mut cartridge = super::tests::boot(Config::default(), &super::tests::program(&[0x02]));
    assert!(
        cartridge
            .a2600_load_file(&saved, &mut cartridge.a2600_file_tools().unwrap())
            .is_err()
    );
}

#[test]
fn only_a_supercharger_configuration_takes_a_cassette() {
    let media = square(0);
    assert!(matches!(
        System::<A2600>::a2600_power_on_supercharger(Config::default(), &media, bios(0), INSTANCE),
        Err(PowerOnError::Mapper(MapperError::InvalidImage { .. }))
    ));
    assert!(matches!(
        System::<A2600>::a2600_power_on(config(), vec![0; 8448].into(), INSTANCE),
        Err(PowerOnError::Mapper(MapperError::MissingFirmware(
            Scheme::Ar
        )))
    ));
    assert!(matches!(
        System::<A2600>::a2600_power_on_supercharger(
            config(),
            &TapeMedia::A26(vec![0; 100].into()),
            bios(0),
            INSTANCE
        ),
        Err(PowerOnError::Tape(TapeError::Length(100)))
    ));
}

/// The real BIOS decodes a cassette: after the first load, the guest unmaps
/// the BIOS. A multi-load image then advances to its second load when the
/// guest asks for it.
#[test]
#[ignore = "requires the SHA-1 verified NTSC BIOS in TOP_A2600_SUPERCHARGER_BIOS and a Supercharger image in TOP_A2600_AR_ROM"]
fn the_real_bios_loads_a_cassette() {
    use sha1::{Digest, Sha1};
    let (Some(bios), Some(image)) = (
        std::env::var_os("TOP_A2600_SUPERCHARGER_BIOS"),
        std::env::var_os("TOP_A2600_AR_ROM"),
    ) else {
        return;
    };
    let bios = std::fs::read(bios).expect("read the BIOS");
    assert_eq!(
        alloc::format!("{:x}", Sha1::digest(&bios)),
        "cd9d030a59f5bdcc88f1f80a6cc9fc2cd932f7db"
    );
    let image = std::fs::read(image).expect("read the Supercharger image");
    let media = TapeMedia::A26(image.into());
    let mut machine =
        System::<A2600>::a2600_power_on_supercharger(config(), &media, bios.into(), INSTANCE)
            .unwrap();
    let loads = machine.a2600_tape_status().unwrap().loads;
    let tps = config().ticks_per_second();
    let mut at = 0;
    machine
        .a2600_submit_input(Time::md(at), Input::Tape(TapeKey::Play))
        .unwrap();
    for load in 0..loads {
        // The BIOS lets go of the upper window when the load starts the game.
        let limit = at + 120 * tps;
        let mut unmapped = false;
        while at < limit && !unmapped {
            at += tps / 10;
            play(&mut machine, at);
            let [_, upper, ..] = machine.a2600_cartridge().banks();
            unmapped = !matches!(upper.map(|window| window.bank), Some(cart::Bank::Rom(_)));
        }
        assert!(unmapped, "load {load} did not start within the tape");
        if load + 1 == loads {
            break;
        }
        // Wait for the guest to ask for the next load, then offer it.
        let mut last_cues = machine.a2600_tape_status().unwrap().cues;
        let mut asked = false;
        while at < limit + 120 * tps && !asked {
            at += tps / 10;
            play(&mut machine, at);
            let status = machine.a2600_tape_status().unwrap();
            asked = status.cues != last_cues;
            last_cues = status.cues;
        }
        assert!(asked, "the guest never asked for load {}", load + 1);
        let key = TapeKey::Cue(u8::try_from(load + 1).unwrap());
        machine
            .a2600_submit_input(Time::md(at), Input::Tape(key))
            .unwrap();
        machine
            .a2600_submit_input(Time::md(at), Input::Tape(TapeKey::Play))
            .unwrap();
    }
    assert_eq!(machine.a2600_tape_status().unwrap().selected, loads - 1);
}
