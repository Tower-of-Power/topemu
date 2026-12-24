// SPDX-License-Identifier: MPL-2.0
//! The disk controller without a drive.

use super::super::*;
use crate::disk::DiskWord;

/// The usual sync word.
const SYNC: u16 = 0x4489;

/// Runs `lines` lines with three disk slots in each. Returns the words
/// moved.
fn lines(paula: &mut PaulaState, lines: u32) -> u32 {
    let mut words = 0;
    for _ in 0..lines {
        let mut left = 227;
        while left != 0 {
            left -= paula.run(left);
        }
        for _ in 0..3 {
            words += u32::from(paula.take_disk_word().is_some());
        }
    }
    words
}

fn ready(sync: u16) -> PaulaState {
    let mut paula = PaulaState::reset();
    paula.set_dma(DMA_DISK);
    paula.write_dsksync(sync);
    paula.write_adkcon(SET_CLR | ADK_FAST);
    assert_eq!(paula.intreq, 0);
    paula
}

#[test]
fn a_read_that_waits_for_the_sync_word_raises_nothing() {
    let mut paula = ready(SYNC);
    paula.write_adkcon(SET_CLR | ADK_WORDSYNC);
    paula.write_dsklen(0x8000 | 0x64);
    paula.write_dsklen(0x8000 | 0x64);
    assert_eq!(lines(&mut paula, 1000), 0);
    assert_eq!(paula.intreq, 0);
    // A byte of zeros, DMA on, no match.
    assert_eq!(paula.read_dskbytr(), 0xC000);
    assert_eq!(paula.read_dskbytr(), 0x4000);
    paula.write_dsklen(0x4000);
    assert_eq!(paula.read_dskbytr(), 0x2000);
}

#[test]
fn dma_needs_two_writes_and_ends_after_its_words() {
    let mut paula = ready(SYNC);
    paula.write_dsklen(0x8000 | 0x64);
    assert_eq!(lines(&mut paula, 100), 0);
    paula.write_dsklen(0x8000 | 0x64);
    // Two words in a line of 227 clocks.
    assert_eq!(lines(&mut paula, 40), 81);
    assert_eq!(paula.intreq, 0);
    assert_eq!(lines(&mut paula, 100), 19);
    assert_eq!(paula.intreq, INT_DSKBLK);
    assert_eq!(paula.read_dskbytr() & 0x4000, 0);
}

#[test]
fn a_transfer_stops_when_dma_goes_off() {
    let mut paula = ready(SYNC);
    paula.write_dsklen(0xC000 | 0x64);
    paula.write_dsklen(0xC000 | 0x64);
    paula.run(1000);
    assert_eq!(paula.take_disk_word(), Some(DiskWord::FromMemory));
    paula.set_dma(0);
    assert_eq!(paula.take_disk_word(), None);
    paula.set_dma(DMA_DISK);
    paula.write_dsklen(0);
    assert_eq!(paula.take_disk_word(), None);
    assert_eq!(paula.intreq, 0);
}

#[test]
fn a_length_of_zero_ends_at_once() {
    let mut paula = ready(SYNC);
    paula.write_dsklen(0x8000);
    assert_eq!(paula.intreq, 0);
    paula.write_dsklen(0x8000);
    assert_eq!(paula.intreq, INT_DSKBLK);
}

#[test]
fn the_sync_word_zero_is_found_once() {
    let mut paula = ready(SYNC);
    paula.write_adkcon(SET_CLR | ADK_WORDSYNC);
    paula.write_dsklen(0x8000 | 0x01);
    paula.write_dsklen(0x8000 | 0x01);
    paula.write_dsksync(0);
    assert_eq!(paula.intreq, INT_DSKSYN);
    paula.write_intreq(INT_DSKSYN);
    paula.write_dsksync(0);
    assert_eq!(paula.intreq, 0);
    assert_eq!(paula.read_dskbytr() & 0x1000, 0x1000);
    assert_eq!(lines(&mut paula, 5), 1);
    assert_eq!(paula.intreq, INT_DSKBLK);
}

#[test]
fn a_read_starts_at_once_when_the_sync_word_is_zero() {
    let mut paula = ready(0);
    paula.write_adkcon(SET_CLR | ADK_WORDSYNC);
    paula.write_dsklen(0x8000 | 0x02);
    paula.write_dsklen(0x8000 | 0x02);
    assert_eq!(lines(&mut paula, 5), 2);
    assert_eq!(paula.intreq, INT_DSKBLK);
}
