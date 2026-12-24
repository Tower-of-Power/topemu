// SPDX-License-Identifier: MPL-2.0

extern crate alloc;

use alloc::vec::Vec;

use top_odyssey::{card::Card, profile::BoardRun, timing::VerticalLock};

use super::*;

fn stock() -> Config {
    Config {
        links: Card::Card1.links(),
        ..Config::default()
    }
}

/// A machine that has evaluated three lines, and a cut inside the third.
fn running() -> (Machine, Time) {
    let mut machine = Machine::new(stock()).unwrap();
    for _ in 0..3 {
        machine.step_line();
    }
    let next = machine.board.beam.line_start;
    (machine, Time::md(next - 100))
}

#[test]
fn every_instance_is_registered_in_path_order() {
    struct Witness(Vec<([u8; 4], [u8; 4])>);

    impl Visitor for Witness {
        fn instance<T: Pod>(
            &mut self,
            path: [u8; 4],
            schema: &Schema<T>,
            _: &mut T,
        ) -> Result<(), file::Error> {
            file::assert_locked_layout(schema.tag, schema.version, file::layout::<T>());
            self.0.push((path, schema.tag));
            Ok(())
        }

        fn reading(&self) -> bool {
            false
        }

        fn migrated(&mut self) {
            panic!("writing the registered layout should not migrate")
        }
    }

    let machine = Machine::new(stock()).unwrap();
    let mut seen = Witness(Vec::new());
    Machine::visit(&mut machine.scalars(), &mut seen).unwrap();
    assert_eq!(
        seen.0,
        [
            ([0, 0, 0, 0], *b"ODBD"),
            ([1, 0, 0, 0], *b"ODSL"),
            ([2, 1, 0, 0], *b"ODPU"),
            ([2, 2, 0, 0], *b"ODPU"),
            ([3, 0, 0, 0], *b"ODPN"),
            ([4, 0, 0, 0], *b"ODRF"),
        ]
    );
}

#[test]
fn the_launch_is_part_of_the_identity() {
    let print = |config| Machine::new(config).unwrap().identity().fingerprint;
    let same = print(stock());
    assert_eq!(same, print(stock()));
    let mut seeded = stock();
    seeded.power.seed ^= 1;
    for other in [
        seeded,
        Config {
            run: BoardRun::Bk12,
            ..stock()
        },
        Config {
            lock: VerticalLock::Free,
            ..stock()
        },
        Config {
            links: Card::Card3.links(),
            ..stock()
        },
        Config {
            rifle: true,
            ..stock()
        },
    ] {
        assert_ne!(same, print(other));
    }
}

#[test]
fn an_impossible_state_is_refused() {
    let (machine, cut) = running();
    let check = |cut, change: fn(&mut Scalars)| {
        let mut scalars = machine.scalars();
        change(&mut scalars);
        Machine::validate_cut(&scalars, &machine.params, cut).is_ok()
    };
    assert!(check(cut, |_| {}));
    // Both ends of the interval the present line can be cut in.
    let next = machine.board.beam.line_start;
    let line = top_odyssey::timing::LINE_TICKS;
    assert!(check(Time::md(next), |_| {}));
    assert!(check(Time::md(next - line + 1), |_| {}));
    assert!(!check(Time::md(next - line), |_| {}));
    assert!(!check(Time::md(next + 1), |_| {}));

    let changes: [fn(&mut Scalars); 7] = [
        |s| s.card = Card::Card3.links().canonical(),
        |s| s.jack.connected = true,
        |s| s.board.beam.line_start += 1,
        |s| s.board.beam.line_in_field += 1,
        |s| s.board.beam.field_start = 1,
        |s| s.board.video = LineVideo::NO_SIGNAL,
        |s| s.board.ball.vertical = top_odyssey::ball::Lag::at(u16::MAX),
    ];
    for (index, change) in changes.into_iter().enumerate() {
        assert!(!check(cut, change), "change {index}");
    }
}

#[test]
fn a_restore_brings_back_the_size_of_the_target() {
    // The sizes are not in the state: the BK12 ball grows with a rifle card.
    let config = Config {
        run: BoardRun::Bk12,
        links: Card::Card10.links(),
        ..Config::default()
    };
    let mut played = Machine::new(config).unwrap();
    played.step_line();
    let mut fresh = Machine::new(config).unwrap();
    fresh.load_scalars(&played.scalars());
    assert_eq!(fresh.board, played.board);
}

/// ADR-0066 §3.1: the content identity of a card. It names saved slots and
/// movies, so it never changes.
#[test]
fn a_card_has_one_permanent_digest() {
    let cards = (1..=12).map(|number| Card::from_number(number).unwrap().links());
    let mut digests: Vec<_> = cards.clone().map(|links| card_digest(&links)).collect();
    digests.sort_unstable();
    digests.dedup();
    assert_eq!(digests.len(), 12);
    // Computed from the ADR with another program.
    let first = [
        0xc5, 0x79, 0x99, 0x62, 0xf3, 0x87, 0x0d, 0xe9, 0x0a, 0x8e, 0x03, 0xd0, 0x92, 0xc6, 0x55,
        0x94, 0xdc, 0x24, 0x9d, 0x51, 0x0f, 0xa8, 0x11, 0x42, 0x9c, 0x4e, 0xd8, 0x94, 0x22, 0x6b,
        0x01, 0xa9,
    ];
    assert_eq!(card_digest(&Card::Card1.links()), first);
    for links in cards {
        let bytes = card_bytes(&links);
        assert_eq!(card_from_bytes(&bytes), Some(links.canonical()));
        let mut nets = *links.nets();
        nets.reverse();
        let reversed = LinkSet::from_nets(nets).unwrap();
        assert_eq!(card_digest(&reversed), card_digest(&links));
    }
    assert_eq!(card_from_bytes(&[0; 64]), Some(LinkSet::EMPTY));
    // One pin alone, and a short form.
    let mut lone = [0; 64];
    lone[7] = 4;
    assert_eq!(card_from_bytes(&lone), None);
    assert_eq!(card_from_bytes(&[0; 63]), None);
}
