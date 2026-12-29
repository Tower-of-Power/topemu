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

/// Page 1 of RAM bank 2: the map byte is (page 1 << 2) | bank 2. The code
/// runs at $F100, outside $F000-F0FF: every fetch from that page is a read in
/// $1000-10FF and would replace the held byte.
const MAP: u8 = 0x06;
/// Mode 2 with the BIOS powered off.
const CONTROL: u8 = 0x09;
const BIOS_SHA1: &str = "cd9d030a59f5bdcc88f1f80a6cc9fc2cd932f7db";

/// The real BIOS, from `TOP_A2600_SUPERCHARGER_BIOS`, after its digest check.
fn real_bios() -> Option<Box<[u8]>> {
    use sha1::{Digest, Sha1};
    let bios =
        std::fs::read(std::env::var_os("TOP_A2600_SUPERCHARGER_BIOS")?).expect("read the BIOS");
    assert_eq!(alloc::format!("{:x}", Sha1::digest(&bios)), BIOS_SHA1);
    Some(bios.into())
}

/// Run `machine` in tenth-of-a-second steps until the guest has taken the
/// BIOS out of the upper window, or `limit` ticks. Returns the tick reached.
fn run_until_bios_unmapped(machine: &mut System<A2600>, mut at: u64, limit: u64) -> Option<u64> {
    let step = config().ticks_per_second() / 10;
    while at < limit {
        at = (at + step).min(limit);
        play(machine, at);
        let [_, upper, ..] = machine.a2600_cartridge().banks();
        if !matches!(upper.map(|window| window.bank), Some(cart::Bank::Rom(_))) {
            return Some(at);
        }
    }
    None
}

/// The real BIOS decodes the first load of a cassette and the guest starts:
/// the BIOS leaves the upper window within the first load's stretch of tape.
/// Later loads wait for the game to ask for them, which needs a player, so
/// the multi-load handoff has its own synthetic test.
#[test]
#[ignore = "requires the SHA-1 verified NTSC BIOS in TOP_A2600_SUPERCHARGER_BIOS and a Supercharger image in TOP_A2600_AR_ROM"]
fn the_real_bios_boots_the_first_load_of_a_cassette() {
    let (Some(bios), Some(image)) = (real_bios(), std::env::var_os("TOP_A2600_AR_ROM")) else {
        return;
    };
    let image = std::fs::read(image).expect("read the Supercharger image");
    let media = TapeMedia::A26(image.into());
    let mut machine =
        System::<A2600>::a2600_power_on_supercharger(config(), &media, bios, INSTANCE).unwrap();
    let tape = machine.a2600_cartridge().tape().unwrap();
    // The first load ends where the second begins, or with the tape.
    let first_end = tape.loads().get(1).map_or(tape.len(), |load| load.start);
    let tps = config().ticks_per_second();
    let limit = u64::try_from(u128::from(first_end) * u128::from(tps) / u128::from(tape.rate()))
        .unwrap()
        + 2 * tps;
    machine
        .a2600_submit_input(Time::md(0), Input::Tape(TapeKey::Play))
        .unwrap();
    let started = run_until_bios_unmapped(&mut machine, 0, limit);
    assert!(started.is_some(), "the first load did not start its game");
}

/// Issue #4941: a stopped deck leaves the real BIOS at its wait for a signal,
/// however long it runs, and Play alone lets the same console load and start.
#[test]
#[ignore = "requires the SHA-1 verified NTSC BIOS in TOP_A2600_SUPERCHARGER_BIOS"]
fn the_real_bios_waits_for_play_and_then_loads() {
    let Some(bios) = real_bios() else {
        return;
    };
    let image = super::cart::tape::test_program(
        0,
        0xf100,
        CONTROL,
        MAP,
        &[
            0xa9, 0xa5, // LDA #$A5
            0x85, 0x81, // STA $81
            0x4c, 0x04, 0xf1, // JMP $F104
        ],
    );
    let media = TapeMedia::A26(image.into());
    let mut machine =
        System::<A2600>::a2600_power_on_supercharger(config(), &media, bios, INSTANCE).unwrap();
    let tps = config().ticks_per_second();
    let idle = 20 * tps;
    assert_eq!(run_until_bios_unmapped(&mut machine, 0, idle), None);
    machine
        .a2600_submit_input(Time::md(idle), Input::Tape(TapeKey::Play))
        .unwrap();
    let started = run_until_bios_unmapped(&mut machine, idle, idle + 8 * tps);
    assert!(started.is_some(), "the load did not start");
    assert_eq!(machine.a2600_peek(0x81), 0xa5);
}

/// A two-load image of our own whose first load asks the BIOS for the second
/// and jumps to the loader entry at once. Load 0 runs in RAM bank 2 at $F100
/// and switches to mode 0 (BIOS up, same lower window) with the usual latch
/// and $1FF8 read, with ID 1 left in RIOT RAM $FA. Load 1 marks $81.
#[test]
#[ignore = "requires the SHA-1 verified NTSC BIOS in TOP_A2600_SUPERCHARGER_BIOS"]
fn the_real_bios_advances_to_a_second_load() {
    let Some(bios) = real_bios() else {
        return;
    };
    let first = super::cart::tape::test_program(
        0,
        0xf100,
        CONTROL,
        MAP,
        &[
            0xa9, 0x00, // LDA #0
            0x85, 0x81, // STA $81: clear the mark load 1 sets
            0xa9, 0x01, // LDA #1
            0x85, 0xfa, // STA $FA: the load the guest wants
            0xa9, 0x00, // LDA #0
            0x85, 0x80, // STA $80: no delay
            0xad, 0x00, 0xf0, // LDA $F000: latch $00, mode 0 with the BIOS on
            0xad, 0xf8, 0xff, // LDA $FFF8: commit the held byte
            0x4c, 0x00, 0xf8, // JMP $F800: the loader entry
        ],
    );
    let second = super::cart::tape::test_program(
        1,
        0xf100,
        CONTROL,
        MAP,
        &[
            0xa9, 0xa5, // LDA #$A5
            0x85, 0x81, // STA $81
            0x4c, 0x04, 0xf1, // JMP $F104
        ],
    );
    let image: Vec<u8> = first.into_iter().chain(second).collect();
    let media = TapeMedia::A26(image.into());
    let mut machine =
        System::<A2600>::a2600_power_on_supercharger(config(), &media, bios, INSTANCE).unwrap();
    let tps = config().ticks_per_second();
    machine
        .a2600_submit_input(Time::md(0), Input::Tape(TapeKey::Play))
        .unwrap();
    // The first second of the tape is silence, so no load has arrived at 0.2 s.
    // Whatever the BIOS counted by then is its own entry at power-on.
    let mut at = tps / 5;
    play(&mut machine, at);
    let before = machine.a2600_tape_status().unwrap().cues;
    // Load 0 runs its program, which hands back to the loader and asks for 1.
    let mut asked = false;
    while at < 12 * tps && !asked {
        at += tps / 10;
        play(&mut machine, at);
        asked = machine.a2600_tape_status().unwrap().cues != before;
    }
    assert!(asked, "the guest never asked for load 1");
    assert_eq!(machine.a2600_tape_status().unwrap().requested_id, 1);
    // Offer the second load: cue to it (which stops the deck) and play.
    for key in [TapeKey::Cue(1), TapeKey::Play] {
        machine
            .a2600_submit_input(Time::md(at), Input::Tape(key))
            .unwrap();
    }
    let limit = at + 8 * tps;
    while at < limit && machine.a2600_peek(0x81) != 0xa5 {
        at += tps / 10;
        play(&mut machine, at);
    }
    assert_eq!(machine.a2600_peek(0x81), 0xa5, "load 1 did not run");
    assert_eq!(machine.a2600_tape_status().unwrap().selected, 1);
}
