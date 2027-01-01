// SPDX-License-Identifier: MPL-2.0
//! Serial devices and cabinet ports of the ZN motherboards. The keys are made
//! up, and the expected answers come from a second program that follows the
//! published description of the chip with one formula per state bit.

use top_arcade_psx::controller::{Delays, Panel};
use top_arcade_psx::motherboard::{Cabinet, Fittings, MainMemory, Memories, Motherboard};
use top_arcade_psx::security::{Cipher, SecurityChip};
use top_state::{Pod, Put};

const ROUTING: u32 = 0x1fa1_0300;
const COINS: u32 = 0x1fa2_0000;
const NOBODY: u8 = 0x0c;
const CONTROLLER: u8 = 0x8c;
const ANALOG: u8 = 0x10;
const TRACKBALL: u8 = 0x20;
const KEY: [u8; 8] = [0x80, 0x01, 0x42, 0x24, 0x18, 0xe7, 0x3c, 0xc3];
/// A chip with this key has a state of zero after one low bit.
const DEAD: [u8; 8] = [0; 8];
const SENT: [u8; 10] = [0x00, 0xff, 0x55, 0xaa, 0x12, 0x34, 0x56, 0x78, 0x00, 0x00];
const ANSWER: [u8; 10] = [0x19, 0x7f, 0xad, 0x20, 0x85, 0xfd, 0xd3, 0x67, 0x9d, 0x4e];
/// The console clock: 50 µs are 1693.44 clocks and 5 µs are 169.344.
const DELAYS: Delays = Delays::at(33_868_800);

fn fittings() -> Fittings {
    Fittings {
        memories: Memories {
            main: MainMemory::Mebibytes4,
            large_sound: false,
            second_video: false,
        },
        ciphers: [Cipher::new(KEY), Cipher::new(DEAD)],
        delays: DELAYS,
    }
}

/// Sends a byte and gives the one that comes back.
fn swap(board: &mut Motherboard, fittings: &Fittings, byte: u8) -> u8 {
    (0..8).fold(0, |back, bit| {
        board.fall(fittings);
        let level = board.data();
        board.rise(fittings, (byte >> bit) & 1 != 0);
        back | (u8::from(level) << bit)
    })
}

/// Waits for the next acknowledge pulse, checks its times and takes a byte.
fn answer(board: &mut Motherboard, fittings: &Fittings, cabinet: &Cabinet) -> u8 {
    assert!(!board.acknowledge());
    assert_eq!(board.wait(), Some(1693));
    board.step(1692, fittings, cabinet);
    assert!(!board.acknowledge());
    board.step(1, fittings, cabinet);
    assert!(board.acknowledge());
    assert_eq!(board.wait(), Some(169));
    board.step(169, fittings, cabinet);
    assert!(!board.acknowledge());
    assert_eq!(board.wait(), None);
    swap(board, fittings, 0)
}

#[test]
fn a_chip_answers_as_described() {
    let fittings = fittings();
    let mut board = Motherboard::new();
    // D2 low: the chip of the motherboard only.
    board.write(&fittings, ROUTING, NOBODY & !0x04);
    for (sent, expected) in SENT.into_iter().zip(ANSWER) {
        assert_eq!(swap(&mut board, &fittings, sent), expected, "{sent:02x}");
    }
    // A new selection starts again, even in the middle of a byte.
    board.fall(&fittings);
    board.write(&fittings, ROUTING, NOBODY);
    assert!(board.data());
    board.write(&fittings, ROUTING, NOBODY & !0x04);
    assert_eq!(swap(&mut board, &fittings, SENT[0]), ANSWER[0]);
    // Writing the same selection again changes nothing.
    board.write(&fittings, ROUTING, NOBODY & !0x04);
    assert_eq!(swap(&mut board, &fittings, SENT[1]), ANSWER[1]);
}

#[test]
fn high_bits_never_use_the_key() {
    let expected = [0xab, 0x66, 0x22, 0x1e];
    for key in [KEY, DEAD] {
        let cipher = Cipher::new(key);
        let mut chip = SecurityChip::new();
        chip.select(true);
        for byte in expected {
            for bit in 0..8 {
                chip.fall();
                assert_eq!(chip.output(), (byte >> bit) & 1 != 0);
                chip.rise(&cipher, true);
            }
        }
    }
}

#[test]
fn a_low_level_wins_on_the_shared_line() {
    let fittings = fittings();
    let alone = |routing| {
        let mut board = Motherboard::new();
        board.write(&fittings, ROUTING, routing);
        SENT.map(|byte| swap(&mut board, &fittings, byte))
    };
    let (first, second) = (alone(0x08), alone(0x04));
    assert_eq!(first, ANSWER);
    assert_ne!(first, second);
    let both = alone(0x00);
    let expected: [u8; 10] = std::array::from_fn(|at| first[at] & second[at]);
    assert_eq!(both, expected);
    // Nobody is selected after power-on.
    let mut board = Motherboard::new();
    assert_eq!(
        board.read(&fittings, &Cabinet::default(), ROUTING),
        Some(NOBODY)
    );
    assert_eq!(swap(&mut board, &fittings, 0), 0xff);
    assert_eq!(board.wait(), None);
}

#[test]
fn a_digital_report_is_the_switches_and_one_byte() {
    let fittings = fittings();
    let mut cabinet = Cabinet::default();
    let mut board = Motherboard::new();
    cabinet.panel.switches = 0xad;
    board.write(&fittings, ROUTING, CONTROLLER);
    assert_eq!(answer(&mut board, &fittings, &cabinet), 0x1d);
    // The inputs are taken once for each selection.
    cabinet.panel.switches = 0x05;
    assert_eq!(answer(&mut board, &fittings, &cabinet), 0x00);
    // No acknowledge follows the last byte, and nothing follows it.
    assert_eq!(board.wait(), None);
    for _ in 0..300 {
        assert_eq!(swap(&mut board, &fittings, 0), 0);
    }
    board.write(&fittings, ROUTING, NOBODY);
    assert!(board.data());
    board.write(&fittings, ROUTING, CONTROLLER);
    assert_eq!(answer(&mut board, &fittings, &cabinet), 0x15);
}

#[test]
fn analog_inputs_win_over_trackballs() {
    let fittings = fittings();
    let analog = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef];
    let cabinet = Cabinet {
        panel: Panel {
            analog,
            trackball: [1; 4],
            ..Panel::default()
        },
        ..Cabinet::default()
    };
    let mut board = Motherboard::new();
    board.write(&fittings, ROUTING, CONTROLLER | ANALOG | TRACKBALL);
    assert_eq!(answer(&mut board, &fittings, &cabinet), 0x8f);
    for byte in analog {
        assert_eq!(answer(&mut board, &fittings, &cabinet), byte);
    }
    assert_eq!(board.wait(), None);
}

#[test]
fn a_trackball_reports_how_far_it_moved() {
    let fittings = fittings();
    let mut cabinet = Cabinet::default();
    let mut board = Motherboard::new();
    let mut report = |positions, expected: [u8; 6]| {
        cabinet.panel.trackball = positions;
        board.write(&fittings, ROUTING, CONTROLLER | TRACKBALL);
        assert_eq!(answer(&mut board, &fittings, &cabinet), 0x6f);
        for byte in expected {
            assert_eq!(answer(&mut board, &fittings, &cabinet), byte);
        }
        board.write(&fittings, ROUTING, NOBODY);
    };
    report(
        [0x0123, 0x0456, 0x0789, 0x0abc],
        [0x23, 0x41, 0x56, 0x89, 0xa7, 0xbc],
    );
    // Nothing moved, then one step back and one step past the end.
    report([0x0123, 0x0456, 0x0789, 0x0abc], [0; 6]);
    report(
        [0x0122, 0x0457, 0x0789, 0x0abc],
        [0xff, 0x0f, 0x01, 0x00, 0x00, 0x00],
    );
}

#[test]
fn a_report_that_is_broken_off_is_dropped() {
    let fittings = fittings();
    let cabinet = Cabinet::default();
    let mut board = Motherboard::new();
    // While it prepares, in the pulse and in the middle of a byte.
    for (clocks, falls) in [([1000, 0], 0), ([1693, 100], 0), ([1693, 169], 3)] {
        board.write(&fittings, ROUTING, CONTROLLER);
        for clocks in clocks {
            board.step(clocks, &fittings, &cabinet);
        }
        for _ in 0..falls {
            board.fall(&fittings);
            board.rise(&fittings, true);
        }
        board.write(&fittings, ROUTING, NOBODY);
        assert!(board.data() && !board.acknowledge());
        assert_eq!(board.wait(), None);
        board.write(&fittings, ROUTING, CONTROLLER);
        assert_eq!(answer(&mut board, &fittings, &cabinet), 0x1f);
        board.write(&fittings, ROUTING, NOBODY);
    }
}

#[test]
fn the_controller_needs_all_three_bits() {
    let fittings = fittings();
    for routing in 0..=u8::MAX {
        let mut board = Motherboard::new();
        board.write(&fittings, ROUTING, routing);
        let chosen = board.wait().is_some();
        assert_eq!(chosen, routing & 0x8c == 0x8c, "{routing:02x}");
        assert_eq!(
            board.read(&fittings, &Cabinet::default(), ROUTING),
            Some(routing)
        );
    }
}

#[test]
fn closed_contacts_read_zero_at_their_port() {
    let mut fittings = fittings();
    let board = Motherboard::new();
    let cabinet = Cabinet {
        players: [0x11, 0x22, 0x44, 0x88],
        service: 0x01,
        system: 0x80,
        ..Cabinet::default()
    };
    let read = |fittings: &Fittings, at| board.read(fittings, &cabinet, at);
    for (at, value) in [
        (0x1fa0_0000, 0xee),
        (0x1fa0_0100, 0xdd),
        (0x1fa0_0200, 0xfe),
        (0x1fa0_0300, 0x7f),
        (0x1fa1_0000, 0xbb),
        (0x1fa1_0100, 0x77),
        (0x1fa1_0200, 0x61),
        (0x1fa3_0000, 0xff),
        (0x1fb2_0007, 0xff),
    ] {
        assert_eq!(read(&fittings, at), Some(value), "{at:x}");
    }
    for port in [
        0x1fa0_0000,
        0x1fa0_0300,
        0x1fa1_0000,
        0x1fa1_0200,
        ROUTING,
        COINS,
    ] {
        for lane in 1..4 {
            assert_eq!(read(&fittings, port + lane), Some(0xff));
        }
        assert_eq!(read(&fittings, port + 4), None);
    }
    // The EEPROM and the game board answer elsewhere.
    for at in [0x1f00_0000, 0x1faf_0000, 0x1fb0_0000, 0x1fb2_0008] {
        assert_eq!(read(&fittings, at), None, "{at:x}");
    }
    fittings.memories = Memories {
        main: MainMemory::Mebibytes16,
        large_sound: true,
        second_video: true,
    };
    assert_eq!(read(&fittings, 0x1fa1_0200), Some(0x6f));
}

#[test]
fn the_coin_register_keeps_its_byte() {
    let fittings = fittings();
    let cabinet = Cabinet::default();
    let mut board = Motherboard::new();
    board.write(&fittings, COINS, 0xb3);
    board.write(&fittings, COINS + 1, 0xff);
    board.write(&fittings, 0x1fa3_0000, 0xff);
    assert_eq!(board.coins(), 0xb3);
    assert_eq!(board.read(&fittings, &cabinet, COINS), Some(0xb3));
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn a_save_between_any_two_edges_continues_the_same() {
    let fittings = fittings();
    let cabinet = Cabinet::default();
    let mut board = Motherboard::new();
    for routing in [0x00, CONTROLLER | ANALOG] {
        board.write(&fittings, ROUTING, routing);
        for edge in 0_u32..64 {
            let mut bytes = Bytes(Vec::new());
            Pod::put(&board, &mut bytes);
            let mut other = Motherboard::new();
            Pod::get(&mut other, &mut bytes.0.as_slice()).unwrap();
            assert_eq!(other, board);
            for board in [&mut board, &mut other] {
                board.step(board.wait().unwrap_or(0), &fittings, &cabinet);
                if edge.is_multiple_of(2) {
                    board.fall(&fittings);
                } else {
                    board.rise(&fittings, edge.is_multiple_of(3));
                }
            }
            assert_eq!(other, board);
        }
    }
}
