// SPDX-License-Identifier: MPL-2.0
//! Movies of a 32X cartridge, replayed on the console that the manifest
//! describes (ADR-0042 §2.13).
use top_core::cartridge::Format;
use top_session::{MD_REGION_KEY, MdSettings, X32_FAST_CARTRIDGE_ROM_KEY};

use super::*;
use crate::{
    launch::x32::{X32Media, X32Session, from_movie},
    tests::mars,
};

/// Turns the adapter on, then folds pad 1 into work RAM and into a word that
/// the 68000 shares with the SH-2s.
fn cartridge() -> Vec<u8> {
    mars::cartridge_with_writer(&[
        0x33fc, 0x0003, 0x00a1, 0x5100, // move.w #3,$a15100
        0x13fc, 0x0040, 0x00a1, 0x0009, // move.b #$40,$a10009
        0x13fc, 0x0040, 0x00a1, 0x0003, // move.b #$40,$a10003
        0x1039, 0x00a1, 0x0003, // move.b $a10003,d0
        0xe399, // rol.l #1,d1
        0xd200, // add.b d0,d1
        0x23c1, 0x00ff, 0x8000, // move.l d1,$ff8000
        0x33c1, 0x00a1, 0x5120, // move.w d1,$a15120
        0x60e8, // bra.s to the read
    ])
}

fn settings(options: &[(&str, &str)]) -> MdSettings {
    let mut settings = MdSettings::default();
    settings.add_s32x_hacks();
    for (key, value) in options {
        settings.select(key, value).unwrap();
    }
    settings
}

fn console<const PEER: bool>(options: &[(&str, &str)]) -> X32Session<PEER> {
    settings(options)
        .load_s32x_profile::<PEER>(
            &cartridge(),
            Format::Auto,
            Box::default(),
            mars::firmware(),
            NonZeroU64::MIN,
            None,
        )
        .unwrap()
}

fn hash(rig: &mut Rig<'_>) -> u64 {
    rig.driver.session.state_hash().unwrap()
}

/// Four fields. The pad is held in the middle ones, or not at all.
fn play(rig: &mut Rig<'_>, held: bool) -> u64 {
    rig.run(1);
    rig.pad(if held { &[Button::Up] } else { &[] });
    rig.run(2);
    rig.pad(&[]);
    rig.run(1);
    hash(rig)
}

/// A user whose own console is none of the recorded ones.
fn replay(movie: &BenchMovie) -> (MovieEvent, u64) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let (cartridge, firmware) = (cartridge(), mars::firmware());
    let media = X32Media {
        cartridge: &cartridge,
        tmss: &[],
        firmware: &firmware,
    };
    let user = settings(&[(MD_REGION_KEY, "japan")]);
    let clock = VirtualClock::default();
    let mut player = rig(&clock, from_movie(&movie, media, &user).unwrap(), None);
    player.play(&movie).unwrap();
    let event = player.paused_by();
    let hash = hash(&mut player);
    (event, hash)
}

#[test]
fn recordings_from_power_on_and_from_a_state_replay_on_the_console_of_the_manifest() {
    let cases: [(&[(&str, &str)], bool); 2] = [
        (&[(MD_REGION_KEY, "usa")], false),
        (
            &[
                (MD_REGION_KEY, "europe"),
                (X32_FAST_CARTRIDGE_ROM_KEY, "on"),
            ],
            true,
        ),
    ];
    for (options, here) in cases {
        let clock = VirtualClock::default();
        let start = || {
            let mut rig = rig(&clock, console::<true>(options), None);
            if here {
                rig.run(1);
                rig.pad(&[Button::Left]);
                rig.run(1);
            }
            rig
        };
        let mut recorder = start();
        if here {
            let system = "test".into();
            let command = MovieCommand::RecordFromHere { system };
            recorder.movie(command).unwrap();
        } else {
            recorder.record();
        }
        let end = play(&mut recorder, true);
        let movie = recorder.stop();
        assert_eq!(matches!(movie.start, MovieStart::Cut(_)), here);
        assert_ne!(play(&mut start(), false), end, "the pad reaches the state");
        assert_eq!(replay(&movie), (REPRODUCED, end));
    }
}

#[test]
fn a_dropped_record_diverges_and_another_console_is_refused() {
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, console::<true>(&[]), None);
    recorder.record();
    play(&mut recorder, true);
    let movie = recorder.stop();

    let mut empty =
        Recorder::new(movie.manifest.clone(), movie.start.clone(), ANCHOR_INTERVAL).unwrap();
    empty.anchor(movie.anchors[0].seats.clone(), None).unwrap();
    for _ in 0..movie.end {
        empty.end_turn();
    }
    let last = movie.anchors.last().unwrap().seats.clone();
    let empty = empty.finish(Some(last)).unwrap();
    assert!(matches!(replay(&empty).0, MovieEvent::Diverged(_)));

    let other = console::<true>(&[(X32_FAST_CARTRIDGE_ROM_KEY, "on")]);
    let mut wrong = rig(&clock, other, None);
    assert_eq!(
        refusal(wrong.play(&movie)),
        MovieRefusal::Mismatch(Mismatch::Entry(X32_FAST_CARTRIDGE_ROM_KEY.into()))
    );

    // The Fast board is for local play only.
    let mut fast = rig(&clock, console::<false>(&[]), None);
    let system = "test".into();
    let record = MovieCommand::RecordFromPowerOn { system };
    assert_eq!(refusal(fast.movie(record)), MovieRefusal::CannotRecord);
    assert_eq!(refusal(fast.play(&movie)), MovieRefusal::CannotRecord);
}
