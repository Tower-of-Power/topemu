// SPDX-License-Identifier: MPL-2.0
//! Inventory checks use socket geometry and signatures only. Only the
//! independent diagnostic supplies bytes to the machine.

use super::*;
use crate::{
    GameDef, Layout, LoadOp, RegionId, RomFlags, ScreenOrientation, drivers::cps2::wiring,
    romset::cps2 as sets,
};
use alloc::collections::BTreeSet;
use top_arcade_cps2::{DEVICE_LEN, DEVICE_SHA1, Panel, Profile};

const MIB: usize = 1 << 20;

#[test]
fn cps2_registered_panels_refuse_the_media_of_another_set() {
    let regions = sets::diagnostic_regions(&REGISTRY).unwrap();
    let test = REGISTRY.game("cps2_test").unwrap();
    assert_eq!(wiring(test), Some((Profile::Synthetic, Panel::SixButton)));
    for (panel, names) in [
        (
            Panel::SixButton,
            &[
                "ssf2", "ssf2u", "ssf2t", "sfa", "sfa2", "sfa3", "vsav", "mvsc", "xmvsf", "msh",
                "dstlk",
            ][..],
        ),
        (Panel::ThreePlayer, &["avsp"]),
        (Panel::FourPlayer, &["ddtod", "ddsom"]),
        (Panel::TwoButton, &["19xx", "1944", "gigawing", "spf2t"]),
        (Panel::ThreeButton, &["progear", "ecofghtr"]),
        (Panel::OneButton, &["mpang", "mpangu"]),
        (Panel::OneButtonReversedLock, &["mmatrix", "mmatrixj"]),
        (Panel::OneButtonPaddle, &["pzloop2", "pzloop2j"]),
        (Panel::FourPlayerTwoButton, &["batcir"]),
        (Panel::SoloTwoButton, &["jyangoku"]),
        (Panel::SoloThreeButton, &["choko"]),
        (Panel::FourButtonHarness, &["cybots"]),
        (Panel::FourSwitch, &["qndream"]),
        (Panel::SixButtonTicket, &["sfa3b", "sfa3h"]),
    ] {
        for &name in names {
            let game = REGISTRY.game(name).unwrap();
            assert_eq!(game.driver.board_id, BoardId::Cps2);
            assert!(game.driver.dips.is_empty() && game.driver.nvram.len() == 1);
            assert_eq!(wiring(game), Some((Profile::Protected, panel)), "{name}");
            let orientation = if name == "19xx" {
                ScreenOrientation::Rot270
            } else {
                ScreenOrientation::Rot0
            };
            assert_eq!(game.driver.screen.orientation, orientation);
            assert!(matches!(
                Arcade::from_game(game, &regions, &[], None, NonZeroU64::MIN),
                Err(StateError::Identity)
            ));
            let mixed = GameDef {
                set: game.set,
                ..crate::drivers::cps2::GAME
            };
            assert_eq!(wiring(&mixed), None);
        }
    }
}

/// The region whose configuration a set carries. Revision `rN` of a region
/// shares the one of the region, and so do the sets listed here. Any other
/// set has its own.
fn key_of(set: &str) -> &str {
    const SHARED: &[(&str, &[&str])] = &[
        ("armwaru", &["armwaru1"]),
        ("csclub", &["csclub1"]),
        ("csclubj", &["csclubjy"]),
        ("ecofghtru", &["ecofghtru1"]),
        ("hsf2j", &["hsf2j1", "hsf2j2"]),
        ("mpang", &["mpanga", "mpangj", "mpangu"]),
        ("mshvsfa", &["mshvsfa1"]),
        ("mshvsfb", &["mshvsfb1"]),
        ("mshvsfj", &["mshvsfj1", "mshvsfj2"]),
        ("mshvsfu", &["mshvsfu1"]),
        ("pzloop2", &["pzloop2j", "pzloop2jr1"]),
        ("ringdesth", &["ringdestb"]),
        ("sfa3u", &["sfa3us"]),
        ("ssf2u", &["ssf2us2"]),
        ("vampj", &["vampja"]),
        ("vhuntj", &["vhuntjr1s"]),
        ("xmcotaj", &["xmcotaj1", "xmcotaj2", "xmcotaj3", "xmcotajr"]),
    ];
    if let Some((region, _)) = SHARED.iter().find(|(_, sets)| sets.contains(&set)) {
        return region;
    }
    let revision = set.trim_end_matches(|c: char| c.is_ascii_digit());
    match revision.strip_suffix('r') {
        Some(region) if revision != set => region,
        _ => set,
    }
}

#[test]
fn cps2_every_revision_resolves_to_a_whole_board() {
    let mut names = BTreeSet::new();
    let mut count = 0;
    for game in REGISTRY.games {
        let name = game.set.set_name;
        assert!(names.insert(name), "{name} is declared twice");
        if game.driver.board_id != BoardId::Cps2 || name == "cps2_test" {
            continue;
        }
        count += 1;
        let (profile, _) = wiring(game).unwrap();
        let rotated = ["19xx", "dimaho", "gmahou"]
            .iter()
            .any(|family| name.starts_with(family));
        let orientation = if rotated {
            ScreenOrientation::Rot270
        } else {
            ScreenOrientation::Rot0
        };
        assert_eq!(game.driver.screen.orientation, orientation, "{name}");

        let layout = REGISTRY.resolve(game.set).unwrap();
        let sockets = |id| layout.loads().iter().filter(move |l| l.entry.region == id);
        let mut programs = sockets(RegionId::MainCpu)
            .map(|l| {
                assert_eq!(l.entry.op, LoadOp::Word16Swap, "{name}");
                (l.entry.offset, l.signature.unwrap().length)
            })
            .collect::<Vec<_>>();
        programs.sort_unstable();
        assert!((1..=8).contains(&programs.len()), "{name}");
        for (i, &socket) in programs.iter().enumerate() {
            assert_eq!(socket, (i * 0x8_0000, 0x8_0000), "{name}");
        }

        let keys = sockets(RegionId::Key).collect::<Vec<_>>();
        assert_eq!(keys.len(), 1, "{name}");
        assert_eq!(keys[0].signature.unwrap().length, 20, "{name}");
        let key = if profile == Profile::Phoenix {
            "phoenix"
        } else {
            key_of(name)
        };
        assert_eq!(keys[0].entry.name.strip_suffix(".key"), Some(key), "{name}");
        assert_eq!(sockets(sets::DEVICE).count(), 1, "{name}");
        let mut sound = sockets(RegionId::AudioCpu)
            .map(|l| (l.entry.offset, l.signature.unwrap().length))
            .collect::<Vec<_>>();
        sound.sort_unstable();
        assert!(
            [&[(0, 0x2_0000)][..], &[(0, 0x2_0000), (0x2_8000, 0x2_0000)]].contains(&&sound[..]),
            "{name}"
        );

        // Every sample byte comes from one chip. A graphics bank has all
        // of its lanes or none, and two chips never share a lane.
        let length = |id| {
            let mut regions = layout.sets.iter().rev().flat_map(|s| s.regions);
            regions.find(|r| r.id == id).unwrap().length
        };
        let samples: usize = sockets(RegionId::Samples)
            .map(|l| l.signature.unwrap().length)
            .sum();
        assert_eq!(samples, length(RegionId::Samples), "{name}");
        let mut lanes = vec![0_u8; length(RegionId::Graphics) / 0x8_0000];
        for load in sockets(RegionId::Graphics) {
            let LoadOp::Group { width, .. } = load.entry.op else {
                assert_eq!(load.entry.op, LoadOp::Fill(0), "{name}");
                continue;
            };
            let lane = load.entry.offset % 8;
            let mask = ((1_u8 << width) - 1) << lane;
            let first = load.entry.offset / 0x8_0000;
            let span = load.signature.unwrap().length * 8 / usize::from(width) / 0x8_0000;
            for bank in &mut lanes[first..first + span] {
                assert_eq!(*bank & mask, 0, "{name}");
                *bank |= mask;
            }
        }
        assert!(lanes.iter().all(|&l| l == 0 || l == 0xff), "{name}");
    }
    assert_eq!(count, crate::drivers::cps2::GAMES.len());
}

#[test]
fn cps2_phoenix_requires_distinct_programs_device_and_cabinet_identity() {
    let diagnostic = sets::diagnostic_regions(&REGISTRY).unwrap();
    for (name, parent, panel, programs, z80) in [
        ("ssf2ud", "ssf2", Panel::SixButton, 5, "ssf.01"),
        ("progearud", "progear", Panel::ThreeButton, 2, "pga.01"),
    ] {
        let game = REGISTRY.game(name).unwrap();
        assert_eq!(wiring(game), Some((Profile::Phoenix, panel)));
        assert_eq!(game.driver.nvram.len(), 1);
        assert_eq!(game.driver.nvram[0].length, 128);
        assert_eq!(game.driver.screen.orientation, ScreenOrientation::Rot0);
        assert!(crate::drivers::cps2::requires_program_match(game));
        let mixed = GameDef {
            set: REGISTRY.game(parent).unwrap().set,
            ..*game
        };
        assert_eq!(wiring(&mixed), None);
        assert!(matches!(
            Arcade::from_game(game, &diagnostic, &[], None, NonZeroU64::MIN),
            Err(StateError::Identity)
        ));
        let layout = REGISTRY.resolve(game.set).unwrap();
        assert_eq!(
            layout.sets.iter().map(|s| s.set_name).collect::<Vec<_>>(),
            ["qsound", parent, name]
        );
        let sockets = |id| layout.loads().iter().filter(move |l| l.entry.region == id);
        assert_eq!(sockets(RegionId::MainCpu).count(), programs);
        for (i, load) in sockets(RegionId::MainCpu).enumerate() {
            assert_eq!(load.entry.offset, i * 0x8_0000);
            assert_eq!(load.entry.op, LoadOp::Word16Swap);
            assert_eq!(load.signature.unwrap().length, 0x8_0000);
            let owners = REGISTRY
                .by_signature(load.signature.unwrap())
                .map(|g| g.set.set_name)
                .collect::<Vec<_>>();
            assert_eq!(owners, [name]);
        }
        let audio = sockets(RegionId::AudioCpu).next().unwrap();
        assert_eq!(audio.entry.name, z80);
        assert_eq!(audio.signature.unwrap().length, 0x2_0000);
        assert_eq!(sockets(RegionId::Key).count(), 1);
        let key = sockets(RegionId::Key).next().unwrap();
        assert_eq!(key.entry.name, "phoenix.key");
        assert_eq!(key.signature.unwrap().length, 20);
        assert_eq!(sockets(sets::DEVICE).count(), 1);
        let dsp = sockets(sets::DEVICE).next().unwrap().signature.unwrap();
        assert_eq!((dsp.length, dsp.sha1), (DEVICE_LEN, DEVICE_SHA1));
    }
}

// Each tuple gives the graphics bank base and its aggregate capacity in MiB.
// Compare complete lanes, so a dropped, overlapping or short chip fails too.
fn graphics(layout: &Layout, name: &str, banks: &[(usize, usize)]) {
    let mut chips = layout
        .loads()
        .iter()
        .filter(|l| l.entry.region == RegionId::Graphics);
    if matches!(name, "sfa" | "spf2t") {
        let fill = chips.next().unwrap();
        assert_eq!(fill.entry.op, LoadOp::Fill(0));
        assert_eq!((fill.entry.offset, fill.entry.length), (0, 8 * MIB));
        assert_eq!(fill.signature, None);
    }
    let width = if name == "progear" { 1_u8 } else { 2 };
    let lanes = 8 / usize::from(width);
    for &(base, span) in banks {
        for lane in 0..lanes {
            let chip = chips.next().unwrap().entry;
            assert_eq!(
                chip.op,
                LoadOp::Group {
                    width,
                    skip: 8 - width
                }
            );
            assert_eq!(chip.offset, base * MIB + lane * usize::from(width));
            assert_eq!(chip.length, span * MIB / lanes);
        }
    }
    assert!(chips.next().is_none());
}

#[test]
fn cps2_socket_populations_and_banks_match_each_revision() {
    // Program sockets, graphics aperture, populated banks, Z80 sockets, PCM MiB.
    for (name, main, gfx, banks, audio, pcm) in [
        ("ssf2", 5, 12, &[(0, 8), (8, 4)][..], 1, 4),
        ("ssf2u", 5, 12, &[(0, 8), (8, 4)], 1, 4),
        ("ssf2t", 7, 16, &[(0, 8), (8, 4), (12, 4)], 2, 4),
        ("sfa", 4, 16, &[(8, 8)], 2, 4),
        ("sfa2", 6, 20, &[(0, 16), (16, 4)], 2, 4),
        ("sfa3", 8, 32, &[(0, 16), (16, 16)], 2, 8),
        ("vsav", 8, 32, &[(0, 16), (16, 16)], 2, 8),
        ("mvsc", 8, 32, &[(0, 16), (16, 16)], 2, 8),
        ("xmvsf", 7, 32, &[(0, 16), (16, 16)], 2, 4),
        ("msh", 8, 32, &[(0, 16), (16, 16)], 2, 4),
        ("dstlk", 8, 20, &[(0, 16), (16, 4)], 2, 4),
        ("avsp", 4, 16, &[(0, 8), (8, 4)], 1, 4),
        ("ddsom", 8, 24, &[(0, 16), (16, 8)], 2, 4),
        ("ddtod", 5, 12, &[(0, 8), (8, 4)], 1, 4),
        ("progear", 2, 16, &[(0, 16)], 1, 8),
        ("19xx", 5, 16, &[(0, 2), (8, 8)], 1, 4),
        ("1944", 3, 20, &[(0, 16), (16, 4)], 1, 8),
        ("gigawing", 3, 16, &[(0, 16)], 1, 8),
        ("spf2t", 2, 12, &[(8, 4)], 2, 4),
    ] {
        let set = REGISTRY.set(name).unwrap();
        let layout = REGISTRY.resolve(set).unwrap();
        let region = |id| {
            layout
                .sets
                .iter()
                .flat_map(|s| s.regions)
                .find(|r| r.id == id)
                .unwrap()
                .length
        };
        assert_eq!(region(RegionId::MainCpu), 4 * MIB);
        assert_eq!(region(RegionId::Graphics), gfx * MIB);
        assert_eq!(region(RegionId::AudioCpu), 0x5_0000);
        assert_eq!(region(RegionId::Samples), pcm * MIB);
        assert_eq!(region(RegionId::Key), 0x20);
        assert_eq!(region(sets::DEVICE), DEVICE_LEN);
        graphics(&layout, name, banks);
        for load in layout.loads() {
            assert_eq!(load.entry.flags, RomFlags::NONE);
            if let Some(sig) = load.signature {
                assert_ne!(sig.crc32, 0);
                assert_ne!(sig.sha1, [0; 20]);
            } else {
                assert_eq!(load.entry.op, LoadOp::Fill(0));
            }
        }
        let sockets = |id| layout.loads().iter().filter(move |l| l.entry.region == id);
        let programs = sockets(RegionId::MainCpu);
        assert_eq!(programs.clone().count(), main);
        for (i, load) in programs.enumerate() {
            assert_eq!(load.entry.offset, i * 0x8_0000);
            assert_eq!(load.signature.unwrap().length, 0x8_0000);
            assert_eq!(load.entry.op, LoadOp::Word16Swap);
        }
        let sound = sockets(RegionId::AudioCpu);
        assert_eq!(sound.clone().count(), audio);
        for (i, load) in sound.enumerate() {
            assert_eq!(load.entry.offset, i * 0x2_8000);
            assert_eq!(load.signature.unwrap().length, 0x2_0000);
            assert_eq!(load.entry.op, LoadOp::Raw);
        }
        let (count, op) = match name {
            "ssf2" | "ssf2u" => (8, LoadOp::Raw),
            "progear" => (4, LoadOp::Word16Swap),
            _ => (2, LoadOp::Word16Swap),
        };
        let samples = sockets(RegionId::Samples);
        assert_eq!(samples.clone().count(), count);
        for (i, load) in samples.enumerate() {
            let length = pcm * MIB / count;
            assert_eq!(load.entry.offset, i * length);
            assert_eq!(load.entry.op, op);
            assert_eq!(load.signature.unwrap().length, length);
        }
        let mut security = sockets(RegionId::Key);
        let key = security.next().unwrap();
        assert_eq!(key.entry.name.strip_suffix(".key"), Some(name));
        assert_eq!(key.signature.unwrap().length, 20);
        assert!(security.next().is_none());
        let mut device = sockets(sets::DEVICE);
        let dsp = device.next().unwrap().signature.unwrap();
        assert_eq!((dsp.length, dsp.sha1), (DEVICE_LEN, DEVICE_SHA1));
        assert!(device.next().is_none());
    }
}

#[test]
fn cps2_split_clone_replaces_program_sound_and_security_but_shares_art_and_dsp() {
    let parent = REGISTRY.resolve(&sets::SSF2).unwrap();
    let child = REGISTRY.resolve(&sets::SSF2U).unwrap();
    assert_eq!(
        child.sets.iter().map(|s| s.set_name).collect::<Vec<_>>(),
        ["qsound", "ssf2", "ssf2u"]
    );
    for (layout, program, z80) in [
        (&parent, 0xaf65_4792, "ssf-01a"),
        (&child, 0x72f2_9c33, "ssf.01"),
    ] {
        let first = |id| {
            layout
                .loads()
                .iter()
                .find(|l| l.entry.region == id)
                .unwrap()
        };
        let sig = first(RegionId::MainCpu).signature.unwrap();
        assert_eq!(sig.crc32, program);
        assert_eq!(first(RegionId::AudioCpu).entry.name, z80);
        let names = |sig| {
            REGISTRY
                .by_signature(sig)
                .map(|g| g.set.set_name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(sig), [layout.sets.last().unwrap().set_name]);
        let shared = names(first(RegionId::Graphics).signature.unwrap());
        assert!(shared.contains(&"ssf2") && shared.contains(&"ssf2u"));
    }
}
