// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{DriverRegistry, Layout};
use alloc::{collections::BTreeSet, vec::Vec};

static REGISTRY: DriverRegistry = DriverRegistry {
    games: &[],
    auxiliary: &[
        QSOUND,
        COH1000C,
        TS2.set,
        TS2U.set,
        TS2UA.set,
        TS2J.set,
        TS2JA.set,
        STARGLAD.set,
        STARGLADJ.set,
        GLPRACR.set,
        GLPRACRJ.set,
        SFEX.set,
        SFEXU.set,
        SFEXA.set,
        SFEXJ.set,
        SFEXP.set,
        SFEXPU1.set,
        SFEXPJ.set,
        SFEXPJ1.set,
    ],
};

fn resolve(game: &'static GameBoardSet) -> Layout {
    REGISTRY.resolve(&game.set).unwrap()
}

/// Places of the loads of one region as (offset, end), in order.
fn spans(layout: &Layout, region: RegionId) -> Vec<(usize, usize)> {
    let mut spans: Vec<_> = layout
        .loads()
        .iter()
        .map(|load| load.entry)
        .filter(|entry| entry.region == region)
        .map(|entry| (entry.offset, entry.offset + entry.length))
        .collect();
    spans.sort_unstable();
    spans
}

fn length(layout: &Layout, region: RegionId) -> usize {
    layout.recipe.regions[&region].length
}

#[test]
fn capcom_zn_boards_are_complete_without_gaps_or_overlaps() {
    for game in GAMES.iter().copied() {
        let name = game.set.set_name;
        let layout = resolve(game);
        assert_eq!(layout.recipe.regions.len(), 8, "{name}");
        let full = [
            RegionId::MainCpu,
            MOTHERBOARD_KEY,
            COUNTRY,
            DATA,
            GAME_KEY,
            crate::romset::cps2::DEVICE,
        ];
        for region in full {
            let mut end = 0;
            for (from, to) in spans(&layout, region) {
                assert_eq!(from, end, "{name} {region:?}");
                end = to;
            }
            assert_eq!(end, length(&layout, region), "{name} {region:?}");
        }
        // Every page of the board can show its data.
        let data = length(&layout, DATA);
        assert!(data > 4 * MIB && data <= 17 * 4 * MIB, "{name}");

        let sound = spans(&layout, RegionId::AudioCpu);
        let samples = spans(&layout, RegionId::Samples);
        if game.sound {
            assert_eq!(sound[0], (0, SOUND_PROGRAM), "{name}");
            assert!(sound.len() == 1 || sound[1] == (SOUND_PROGRAM, 2 * SOUND_PROGRAM));
            assert_eq!(samples, [(0, 4 * MIB)], "{name}");
        } else {
            assert!(sound.is_empty() && samples.is_empty(), "{name}");
        }
        // What no ROM covers reads high, also the empty sound sockets.
        for region in [DATA, RegionId::AudioCpu, RegionId::Samples] {
            assert_eq!(layout.recipe.regions[&region].erased, 0xff, "{name}");
        }
        for load in layout.loads() {
            let swapped = load.entry.region == RegionId::Samples;
            assert_eq!(load.entry.op == LoadOp::Word16Swap, swapped, "{name}");
        }
    }
}

#[test]
fn capcom_zn_clones_keep_the_board_of_their_parent() {
    for clone in GAMES.iter().copied() {
        let Some(parent) = clone.set.parent.or(clone.set.archive_parent) else {
            continue;
        };
        let parent = GAMES
            .iter()
            .copied()
            .find(|game| game.set.set_name == parent)
            .unwrap();
        let name = clone.set.set_name;
        assert_eq!(clone.motherboard, parent.motherboard, "{name}");
        assert_eq!(clone.panel, parent.panel, "{name}");
        assert_eq!(clone.sound, parent.sound, "{name}");

        let (new, old) = (resolve(clone), resolve(parent));
        assert_eq!(length(&new, DATA), length(&old, DATA), "{name}");
        let differs = |layout: &Layout, other: &Layout| -> BTreeSet<RegionId> {
            let known: Vec<_> = other.loads().iter().map(|load| load.signature).collect();
            layout
                .loads()
                .iter()
                .filter(|load| !known.contains(&load.signature))
                .map(|load| load.entry.region)
                .collect()
        };
        let expected = if clone.set.parent.is_some() {
            BTreeSet::from([COUNTRY])
        } else {
            BTreeSet::from([COUNTRY, DATA])
        };
        assert_eq!(differs(&new, &old), expected, "{name}");
    }
}

#[test]
fn capcom_zn_names_and_recipes_are_unique() {
    let mut names = BTreeSet::new();
    let mut titles = BTreeSet::new();
    let mut recipes = BTreeSet::new();
    for game in GAMES {
        assert!(names.insert(game.set.set_name), "{}", game.set.set_name);
        assert!(titles.insert(game.title), "{}", game.title);
    }
    for game in GAMES.iter().copied() {
        let hashes: BTreeSet<_> = resolve(game)
            .loads()
            .iter()
            .filter_map(|load| load.signature.map(|signature| signature.sha1))
            .collect();
        assert!(recipes.insert(hashes), "{}", game.set.set_name);
    }
    assert_eq!(names.len(), 17);
    // The security chip tells the games apart, and not their versions.
    let keys: BTreeSet<_> = GAMES
        .iter()
        .copied()
        .flat_map(|game| resolve(game).loads().to_vec())
        .filter(|load| load.entry.region == GAME_KEY)
        .map(|load| load.entry.name)
        .collect();
    assert_eq!(keys, BTreeSet::from(["cp02", "cp03", "cp04", "cp05"]));
}
