// SPDX-License-Identifier: MPL-2.0
//! Transfer registers against reference 3 of the crate header.

use top_rdp::Dp;
use top_rdp::dp::{command, status};

fn fetch_all(dp: &mut Dp) -> Vec<u32> {
    let mut seen = Vec::new();
    while let Some(address) = dp.next_fetch() {
        seen.push(address);
        dp.fetched();
    }
    seen
}

#[test]
fn a_transfer_starts_at_the_end_write_and_can_be_extended() {
    let mut dp = Dp::default();
    dp.write_start(0xff00_1007);
    assert_eq!(dp.start, 0x1000);
    assert_eq!(dp.status, status::START_PENDING);
    assert_eq!(dp.next_fetch(), None);
    dp.write_start(0x2000);
    dp.write_end(0x2010);
    assert_eq!(dp.status, 0);
    assert_eq!(fetch_all(&mut dp), [0x2000, 0x2008]);
    // Extending works after the transfer has finished.
    dp.write_end(0x2018);
    assert_eq!(fetch_all(&mut dp), [0x2010]);
    assert_eq!((dp.current, dp.end), (0x2018, 0x2018));
}

#[test]
fn a_second_transfer_waits_for_the_first() {
    let mut dp = Dp::default();
    dp.write_start(0x100);
    dp.write_end(0x110);
    dp.write_start(0x800);
    dp.write_end(0x808);
    assert_eq!(dp.status, status::START_PENDING | status::END_PENDING);
    // The registers read as written; the running transfer is unchanged.
    assert_eq!((dp.start, dp.end, dp.current), (0x800, 0x808, 0x100));
    // A further end write now belongs to the waiting transfer.
    dp.write_end(0x810);
    assert_eq!(fetch_all(&mut dp), [0x100, 0x108, 0x800, 0x808]);
    assert_eq!(dp.status, 0);
}

#[test]
fn an_empty_transfer_is_valid() {
    let mut dp = Dp::default();
    dp.write_start(0x400);
    dp.write_end(0x400);
    assert_eq!((dp.status, dp.current), (0, 0x400));
    assert!(!dp.running());
}

#[test]
fn freeze_pauses_and_flush_ends() {
    let mut dp = Dp::default();
    dp.write_start(0);
    dp.write_end(0x20);
    dp.write_status(command::SET_FREEZE);
    assert_eq!(dp.next_fetch(), None);
    dp.write_status(command::CLEAR_FREEZE);
    assert_eq!(dp.next_fetch(), Some(0));
    dp.fetched();
    dp.write_status(command::SET_FLUSH);
    dp.write_status(command::CLEAR_FLUSH);
    assert_eq!((dp.next_fetch(), dp.current), (None, 8));
}

#[test]
fn status_writes() {
    let mut dp = Dp {
        clock: 1,
        command_busy: 2,
        pipe_busy: 3,
        tmem_busy: 4,
        ..Dp::default()
    };
    dp.write_status(command::SET_XBUS | command::CLEAR_CLOCK);
    assert_eq!((dp.status, dp.clock), (status::XBUS, 0));
    dp.write_status(command::CLEAR_COMMAND_BUSY);
    assert_eq!((dp.command_busy, dp.pipe_busy, dp.tmem_busy), (0, 3, 4));
    dp.write_status(command::CLEAR_PIPE_BUSY | command::CLEAR_XBUS);
    dp.write_status(command::CLEAR_TMEM_BUSY);
    assert_eq!((dp.status, dp.pipe_busy, dp.tmem_busy), (0, 0, 0));
}
