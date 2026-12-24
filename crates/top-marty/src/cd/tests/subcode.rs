// SPDX-License-Identifier: MPL-2.0
//! Ports of the subcode.
use super::audio::{TRACK_3, mixed, play, subcode, tracks};
use super::*;

const STATUS: u16 = 0x04cc;
const SYMBOL: u16 = 0x04cd;
/// Time of a symbol, up to the next tick.
const STEP: u64 = CD_SECTOR.div_ceil(98);

#[test]
fn a_loop_reads_every_symbol_of_the_audio() {
    let mut cd = mixed();
    assert_eq!((cd.read(STATUS), cd.read(SYMBOL)), (0, 0));
    let start = play(&mut cd, TRACK_3, TRACK_3 + 3, 0);
    let mut symbols = Vec::new();
    while cd.now < start + 4 * CD_SECTOR {
        cd.advance(cd.now + STEP / 3);
        match cd.read(STATUS) {
            0 => {}
            1 => symbols.push(cd.read(SYMBOL)),
            other => panic!("{other}"),
        }
    }
    let frames: Vec<_> = (0..3).flat_map(|frame| subcode(TRACK_3 + frame)).collect();
    assert_eq!(symbols, frames);
    // The last one stays.
    assert_eq!(cd.read(SYMBOL), subcode(TRACK_3 + 2)[95]);
}

#[test]
fn a_symbol_that_nobody_takes_is_lost() {
    let mut cd = mixed();
    let start = play(&mut cd, TRACK_3, TRACK_3 + 9, 0);
    let first = subcode(TRACK_3);
    // The two syncs do not show.
    cd.advance(start + 2 * CD_SECTOR / 98 - 1);
    assert_eq!((cd.peek(STATUS), cd.peek(SYMBOL)), (0, 0));
    cd.advance(start + 2 * STEP);
    assert_eq!((cd.peek(STATUS), cd.peek(SYMBOL)), (1, first[0]));
    cd.advance(start + 3 * STEP);
    assert_eq!((cd.read(STATUS), cd.peek(SYMBOL)), (3, first[1]));
    // Only the read of the symbol clears the two bits.
    assert_eq!(cd.read(STATUS), 3);
    assert_eq!(cd.read(SYMBOL), first[1]);
    assert_eq!((cd.read(STATUS), cd.read(SYMBOL)), (0, first[1]));
    // One waits over the end of the frame.
    cd.advance(start + CD_SECTOR - 1);
    cd.read(SYMBOL);
    cd.advance(start + CD_SECTOR + STEP);
    assert_eq!((cd.read(STATUS), cd.peek(SYMBOL)), (0, first[95]));
    cd.advance(start + 5 * CD_SECTOR + STEP);
    let held = subcode(TRACK_3 + 4)[95];
    assert_eq!((cd.read(STATUS), cd.peek(SYMBOL)), (3, held));
}

#[test]
fn a_pause_holds_the_subcode_and_a_stop_keeps_the_last() {
    let mut cd = mixed();
    let start = play(&mut cd, TRACK_3, TRACK_3 + 9, 0);
    cd.advance(start + 40 * STEP);
    answer(&mut cd, 0xa0 | PAUSE);
    cd.read(SYMBOL);
    let symbol = cd.peek(SYMBOL);
    settle(&mut cd);
    cd.advance(cd.now + 7 * CD_SECTOR);
    assert_eq!((cd.read(STATUS), cd.read(SYMBOL)), (0, symbol));
    answer(&mut cd, 0xa0 | RESUME);
    assert_eq!((cd.read(STATUS), cd.read(SYMBOL)), (0, symbol));
    cd.advance(cd.now + STEP);
    assert_eq!(cd.read(STATUS), 1);
    // The next symbol of the frame.
    let symbol = symbol.wrapping_add(5);
    assert_eq!(cd.peek(SYMBOL), symbol);
    for change in [
        |cd: &mut Drive| cd.write(0x04c0, RESET),
        |cd: &mut Drive| cd.set_disc(true),
    ] {
        let mut other = Drive {
            cd: cd.cd,
            disc: cd.disc.clone(),
        };
        change(&mut other);
        assert_eq!((other.read(STATUS), other.read(SYMBOL)), (1, symbol));
        assert_eq!(other.read(STATUS), 0);
        assert!(other.validate(other.now).is_ok());
    }
}

#[test]
fn data_in_a_play_and_a_repeat_give_subcode() {
    // Audio up to frame 299, then data.
    let mut cd = tracks(&[(0, 150, false), (300, 300, true)]);
    let start = play(&mut cd, 299, 301, 1);
    cd.advance(start + CD_SECTOR);
    assert_eq!(cd.read(SYMBOL), subcode(299)[95]);
    cd.advance(start + CD_SECTOR + 2 * STEP);
    assert_eq!((cd.read(STATUS), cd.read(SYMBOL)), (1, subcode(300)[0]));
    // On the way back nothing new comes.
    cd.advance(start + 2 * CD_SECTOR);
    assert_eq!((cd.read(STATUS), cd.read(SYMBOL)), (3, subcode(300)[95]));
    let again = start + 2 * CD_SECTOR + cd.play.back;
    cd.advance(again + STEP);
    assert_eq!((cd.read(STATUS), cd.read(SYMBOL)), (0, subcode(300)[95]));
    cd.advance(again + 2 * STEP);
    assert_eq!((cd.read(STATUS), cd.read(SYMBOL)), (1, subcode(299)[0]));
}
