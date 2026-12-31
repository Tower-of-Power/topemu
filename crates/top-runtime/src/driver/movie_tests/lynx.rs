// SPDX-License-Identifier: MPL-2.0
//! Movies of the Atari Lynx (standalone and fused `ComLynx`) on the common
//! `TOPM` v2 container (ADR-0042 §2.12, §2.13).
//!
//! Note: the retired private `LynxMovie` stored post-rotation physical
//! contacts, so a replay could change rotation freely. `TOPM` v2 stores host
//! `HostEventKind::Pad` buttons mapped by the session's `presentation`
//! (`rotation` and `follow_flip`). Both are non-binding `FinalPresentation`
//! options, so a replay takes them from the manifest and leaves only the
//! picture flags (`ghosting`, `backlight`) to the player.

use std::num::NonZeroU64;

use sha2::{Digest as _, Sha256};
use top_core::{
    cartridge::lynx::{
        Bank, BankKind, Eeprom, EepromChip, EepromOrg, Geometry, ResolveOptions, Rotation, resolve,
    },
    lynx::{LynxConfig, LynxModel},
};
use top_session::{
    LynxInitialSaves, LynxLinkSeatBoot, LynxLinkSession, LynxPresentation, LynxSeat, LynxSession,
};

use super::*;
use crate::launch::lynx::{
    CARTRIDGE, LINK_ANCHOR, LynxMedia, MODEL, ReplayLaunchError, SEED, from_link_movie, from_movie,
};

/// Latches the latest non-zero `JOYSTICK` (`$FCB0`) byte into `$80` so both
/// dropped and reordered pad inputs persist in the final `state_hash` after
/// the buttons are released.
pub(super) const PAD_READER: &[u8] = &[
    0xad, 0xb0, 0xfc, // LDA JOYSTICK ($FCB0)
    0xf0, 0x02, // BEQ +2 (keep last non-zero)
    0x85, 0x80, // STA $80
    0x80, 0xf7, // BRA $0200
];

pub(super) fn bll(code: &[u8]) -> Vec<u8> {
    let len = u16::try_from(10 + code.len()).unwrap().to_be_bytes();
    let mut image = vec![0x80, 8, 2, 0, len[0], len[1], b'B', b'S', b'9', b'3'];
    image.extend_from_slice(code);
    image
}

pub(super) fn standalone(image: &[u8], config: LynxConfig) -> LynxSession {
    let cart = resolve(image, ResolveOptions::default()).unwrap();
    LynxSession::boot(
        &cart,
        config,
        None,
        LynxInitialSaves::default(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn lynx_pad(port: u32, buttons: u16) -> Command {
    Command::Input(HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    })
}

fn state(rig: &mut Rig<'_>) -> (Time, u64) {
    (
        rig.driver.session.cut(),
        rig.driver.session.state_hash().unwrap(),
    )
}

fn replay_standalone(
    movie: &BenchMovie,
    image: &[u8],
    presentation: Option<LynxPresentation>,
) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let session = from_movie(
        &movie,
        LynxMedia {
            cartridge: image,
            boot: None,
        },
        presentation,
    )
    .unwrap();
    let clock = VirtualClock::default();
    let mut player = rig(&clock, session, None);
    player.play(&movie).unwrap();
    (player.paused_by(), state(&mut player))
}

fn rewrite_with_order(movie: &BenchMovie, order: &[usize]) -> BenchMovie {
    let mut recorder =
        Recorder::new(movie.manifest.clone(), movie.start.clone(), ANCHOR_INTERVAL).unwrap();
    for turn in 0..movie.end {
        for &index in order {
            let record = &movie.log.records()[index];
            if let Record::Input { seat, event, .. } = record
                && record.turn() == turn
            {
                recorder.input(*seat, Time::lynx(0), event.clone());
            }
        }
        recorder.end_turn();
    }
    let last = movie.anchors.last().unwrap().seats.clone();
    recorder.finish(Some(last)).unwrap()
}

#[test]
fn lynx_power_on_movie_roundtrips_and_checks_mutants() {
    let image = bll(PAD_READER);
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, standalone(&image, LynxConfig::default()), None);
    recorder.record();
    recorder.run(2);
    // Two admissions at the same boundary: B (bit 0) overwrites A (bit 8).
    recorder.driver.command(lynx_pad(0, 1 << 8)).unwrap();
    recorder.driver.command(lynx_pad(0, 1)).unwrap();
    recorder.run(4);
    recorder.driver.command(lynx_pad(0, 0)).unwrap();
    recorder.run(4);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (10, 3));
    assert_eq!(movie.anchors.len(), 2);

    // Non-input presentation options do not affect replay.
    let presentation = LynxPresentation {
        ghosting: true,
        backlight: false,
        ..LynxPresentation::default()
    };
    assert_eq!(
        replay_standalone(&movie, &image, Some(presentation)),
        (REPRODUCED, end)
    );

    // A direct load has no stock boot ROM, so it is not a standard movie.
    let mut direct = rig(&clock, standalone(&image, LynxConfig::default()), None);
    let command = MovieCommand::Verify {
        movie: Box::new(movie.clone()),
    };
    assert_eq!(
        refusal(direct.movie(command)),
        MovieRefusal::Verify(crate::movie::VerifyRefusal::Altered)
    );

    // Baseline order reproduces; dropping or swapping the two turn-2 records diverges.
    assert_eq!(
        replay_standalone(&rewrite_with_order(&movie, &[0, 1, 2]), &image, None).0,
        REPRODUCED
    );
    for order in [&[0, 2][..], &[1, 0, 2][..]] {
        let (event, _) = replay_standalone(&rewrite_with_order(&movie, order), &image, None);
        assert!(
            matches!(
                &event,
                MovieEvent::Diverged(divergence) if divergence.at.turns == movie.end
            ),
            "order {order:?} returned {event:?}"
        );
    }
}

#[test]
fn a_replay_presses_the_contacts_of_the_recorded_rotation_and_flip() {
    let mut code = Vec::new();
    store(&mut code, 0xfd92, 0x0b); // DISPCTL with FLIP
    code.extend_from_slice(PAD_READER);
    let image = bll(&code);
    let clock = VirtualClock::default();
    let mut ends = Vec::new();
    for (rotation, follow_flip) in [
        (Rotation::None, false),
        (Rotation::None, true),
        (Rotation::Cw90, false),
        (Rotation::Cw90, true),
    ] {
        let mut session = standalone(&image, LynxConfig::default());
        session.set_presentation(LynxPresentation {
            rotation,
            follow_flip,
            ..LynxPresentation::default()
        });
        let mut recorder = rig(&clock, session, None);
        recorder.record();
        recorder.run(2);
        recorder.driver.command(lynx_pad(0, 1 << 4)).unwrap();
        recorder.run(2);
        recorder.driver.command(lynx_pad(0, 0)).unwrap();
        recorder.run(2);
        let end = state(&mut recorder);
        let movie = recorder.stop();

        // The settings of the player can be other ones.
        let other = LynxPresentation {
            rotation: Rotation::Ccw90,
            follow_flip: !follow_flip,
            ghosting: true,
            backlight: false,
        };
        for presentation in [None, Some(other)] {
            assert_eq!(
                replay_standalone(&movie, &image, presentation),
                (REPRODUCED, end),
                "{rotation:?}, follow {follow_flip}, {presentation:?}"
            );
        }
        assert!(!ends.contains(&end), "{rotation:?}, follow {follow_flip}");
        ends.push(end);
    }
}

#[test]
fn lynx_movie_refuses_model_seed_and_cartridge_mismatches() {
    let image = bll(PAD_READER);
    let clock = VirtualClock::default();
    let mut recorder = rig(&clock, standalone(&image, LynxConfig::default()), None);
    recorder.record();
    recorder.run(2);
    let movie = recorder.stop();

    let mut other_cart = image.clone();
    other_cart[10] ^= 0xff;
    let wrong_model = LynxConfig {
        model: LynxModel::LynxI,
        ..LynxConfig::default()
    };
    let wrong_seed = LynxConfig {
        seed: LynxConfig::default().seed ^ 1,
        ..LynxConfig::default()
    };
    for (cart, config, expected) in [
        (
            other_cart.as_slice(),
            LynxConfig::default(),
            Mismatch::Medium(CARTRIDGE.into()),
        ),
        (image.as_slice(), wrong_model, Mismatch::Boot(MODEL.into())),
        (image.as_slice(), wrong_seed, Mismatch::Boot(SEED.into())),
    ] {
        let mut other = rig(&clock, standalone(cart, config), None);
        assert_eq!(
            refusal(other.play(&movie)),
            MovieRefusal::Mismatch(expected)
        );
    }
}

fn store(code: &mut Vec<u8>, address: u16, value: u8) {
    let [lo, hi] = address.to_le_bytes();
    code.extend_from_slice(&[0xa9, value, 0x8d, lo, hi]);
}

/// Synthetic `ComLynx` program: polls physical contact A (`$FCB0 & 1`, host
/// button `1 << 8`) and writes distinct EEPROM/NVRAM bytes only when pressed.
fn link_fixture() -> Vec<u8> {
    let mut code = Vec::new();
    for (reg, value) in [(0xfd00, 126), (0xfd01, 0x18), (0xfd08, 104), (0xfd09, 0x9f)] {
        store(&mut code, reg, value);
    }
    code.extend_from_slice(&[0xad, 0xb0, 0xfc, 0x29, 1, 0xf0, 0xf9]);
    store(&mut code, 0xfd22, 23);
    store(&mut code, 0xfcb3, 0x5a);
    store(&mut code, 0xfd8a, 0x10);
    for (command, len) in [(0b100_110000, 9), (0b1_0100_0000_1010_0101_0011_1100, 25)] {
        store(&mut code, 0xfd87, 3);
        store(&mut code, 0xfd87, 2);
        code.extend_from_slice(&[0xa2, 128, 0x9c, 0xb2, 0xfc, 0xca, 0xd0, 0xfa]);
        for bit in (0..len).rev() {
            store(
                &mut code,
                0xfd8b,
                if command & (1 << bit) != 0 { 0x10 } else { 0 },
            );
            code.extend_from_slice(&[0x9c, 0xb2, 0xfc].repeat(4));
        }
    }
    store(&mut code, 0xfd87, 3);
    store(&mut code, 0xfd87, 2);
    code.extend_from_slice(&[0x80, 0xfe]);
    bll(&code)
}

pub(super) fn launch_link(image: &[u8], count: usize, anchor: LynxSeat) -> LynxLinkSession {
    let mut geometry = Geometry::EMPTY;
    geometry.banks[2] = Bank {
        kind: BankKind::PersistentRam,
        blocks: 256,
        page_size: 32,
    };
    let cart = resolve(
        image,
        ResolveOptions {
            geometry: Some(geometry),
            eeprom: Some(Eeprom::Microwire(EepromChip::C46, EepromOrg::X16)),
            ..ResolveOptions::default()
        },
    )
    .unwrap();
    let sha256 = Sha256::digest(image).into();
    let boots = (0..count).map(|_| LynxLinkSeatBoot {
        cart: &cart,
        image_sha256: sha256,
        config: LynxConfig::default(),
        boot: None,
        initial: LynxInitialSaves::default(),
    });
    LynxLinkSession::boot(boots, anchor, None, NonZeroU64::MIN).unwrap()
}

fn replay_link(movie: &BenchMovie, image: &[u8], count: usize) -> (MovieEvent, (Time, u64)) {
    let movie = BenchMovie::decode(&movie.encode().unwrap()).unwrap();
    let media: Vec<_> = (0..count)
        .map(|_| LynxMedia {
            cartridge: image,
            boot: None,
        })
        .collect();
    let link = from_link_movie(&movie, &media).unwrap();
    let clock = VirtualClock::default();
    let mut player = rig(&clock, crate::session::linked_lynx(link), None);
    player.play(&movie).unwrap();
    (player.paused_by(), state(&mut player))
}

#[test]
fn lynx_link_eight_seat_movie_replays_checks_mutants_and_refuses_mismatch() {
    let image = link_fixture();
    let clock = VirtualClock::default();
    let mut recorder = rig(
        &clock,
        crate::session::linked_lynx(launch_link(&image, 8, LynxSeat::F)),
        None,
    );
    recorder.record();
    // Press A then immediately release on Seat A (port 0) so order matters,
    // and press A on Seat H (port 7) on the next turn.
    recorder.driver.command(lynx_pad(0, 1 << 8)).unwrap();
    recorder.driver.command(lynx_pad(0, 0)).unwrap();
    recorder.run(1);
    recorder.driver.command(lynx_pad(7, 1 << 8)).unwrap();
    recorder.run(1);
    let end = state(&mut recorder);
    let movie = recorder.stop();
    assert_eq!((movie.end, movie.log.records().len()), (2, 3));

    let Manifest::Bound { seats, .. } = &movie.manifest else {
        panic!("expected bound manifest");
    };
    assert_eq!(seats[0].consoles.len(), 8);
    for (index, console) in seats[0].consoles.iter().enumerate() {
        assert_eq!(console.name, "lynx");
        assert_eq!(console.ports, [u32::try_from(index).unwrap()]);
    }
    assert!(
        seats[0].consoles[0]
            .boot
            .iter()
            .any(|(key, value)| key == LINK_ANCHOR && value == &[LynxSeat::F as u8])
    );

    assert_eq!(replay_link(&movie, &image, 8), (REPRODUCED, end));

    // Dropped seat-H record and swapped press/release on seat A both diverge.
    for order in [&[0, 1][..], &[1, 0, 2][..]] {
        let (event, _) = replay_link(&rewrite_with_order(&movie, order), &image, 8);
        assert!(
            matches!(
                &event,
                MovieEvent::Diverged(divergence) if divergence.at.turns == movie.end
            ),
            "order {order:?} returned {event:?}"
        );
    }

    // Wrong seat count (different linked state schema), wrong anchor, and wrong cartridge are refused.
    for (count, anchor, cart, expected) in [
        (7, LynxSeat::F, image.as_slice(), Mismatch::Schema),
        (
            8,
            LynxSeat::A,
            image.as_slice(),
            Mismatch::Boot(LINK_ANCHOR.into()),
        ),
    ] {
        let mut other = rig(
            &clock,
            crate::session::linked_lynx(launch_link(cart, count, anchor)),
            None,
        );
        assert_eq!(
            refusal(other.play(&movie)),
            MovieRefusal::Mismatch(expected)
        );
    }

    let mut wrong_image = image.clone();
    let last = wrong_image.len() - 1;
    wrong_image[last] ^= 0xff;
    let media: Vec<_> = (0..8)
        .map(|_| LynxMedia {
            cartridge: &wrong_image,
            boot: None,
        })
        .collect();
    assert!(matches!(
        from_link_movie(&movie, &media),
        Err(ReplayLaunchError::Mismatch(Mismatch::Medium(role))) if role == CARTRIDGE
    ));
}
