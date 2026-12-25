// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use crate::{bus::ScsiPhase, cd, cd::Track, command, mode, mode::Descriptor, position, sense};

#[test]
fn phase_codes() {
    let codes = [
        ScsiPhase::DataOut,
        ScsiPhase::DataIn,
        ScsiPhase::Command,
        ScsiPhase::Status,
        ScsiPhase::MessageOut,
        ScsiPhase::MessageIn,
    ]
    .map(ScsiPhase::code);
    assert_eq!(codes, [0, 1, 2, 3, 6, 7]);
}

#[test]
fn command_fields() {
    let read6 = [0x08, 0xFF, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0];
    assert_eq!(command::address6(&read6), 0x1F_0203);
    assert_eq!(command::count6(&read6), 256);
    let read10 = [0x28, 0, 1, 2, 3, 4, 9, 5, 6, 0, 0, 0];
    assert_eq!(command::address(&read10), 0x0102_0304);
    assert_eq!(command::count(&read10), 0x0506);
    let read12 = [0xA8, 0, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0];
    assert_eq!(command::count(&read12), 0x0506_0708);
    let lengths = [0x00, 0x1A, 0x28, 0x5A, 0xA8, 0xBE, 0xD8].map(command::cdb_len);
    assert_eq!(lengths, [6, 6, 10, 10, 12, 12, 10]);
}

#[test]
fn positions() {
    assert_eq!(position::field(0, true), [0, 0, 2, 0]);
    assert_eq!(position::field(0x1234, false), [0, 0, 0x12, 0x34]);
    assert_eq!(
        position::bcd_msf(74 * 4500 + 59 * 75 + 74),
        [0x74, 0x59, 0x74]
    );
    assert_eq!(position::bcd_frames([0x01, 0x02, 0x03]), Some(4653));
    assert_eq!(position::bcd_frames([0x01, 0x60, 0x03]), None);
    assert_eq!(position::bcd_frames([0x0A, 0, 0]), None);
}

#[test]
fn table_of_contents() {
    let track = |number| {
        (1..=2).contains(&number).then_some(Track {
            lba: u32::from(number - 1) * 1000,
            adr: 1,
            control: if number == 1 { 4 } else { 0 },
        })
    };
    let all = cd::toc(0, 2, track, 3000, false).unwrap();
    assert_eq!(all[..4], [0, 26, 1, 2]);
    assert_eq!(all[4..12], [0, 0x14, 1, 0, 0, 0, 0, 0]);
    assert_eq!(all[12..20], [0, 0x10, 2, 0, 0, 0, 3, 0xE8]);
    assert_eq!(all[20..], [0, 0x10, 0xAA, 0, 0, 0, 0x0B, 0xB8]);
    let end = cd::toc(0xAA, 2, track, 3000, true).unwrap();
    assert_eq!(end, [0, 10, 1, 2, 0, 0x10, 0xAA, 0, 0, 0, 42, 0]);
    assert_eq!(cd::toc(3, 2, track, 3000, true), None);
}

#[test]
fn other_replies() {
    assert_eq!(sense::fixed([5, 0x20, 1])[2], 5);
    assert_eq!(sense::fixed([5, 0x20, 1])[12..14], [0x20, 1]);
    let data = cd::current_position(1, [0x10, 2, 1], [1, 2, 3, 4], [5, 6, 7, 8]);
    assert_eq!(
        cd::subchannel(0x11, &data),
        [0, 0x11, 0, 12, 1, 0x10, 2, 1, 1, 2, 3, 4, 5, 6, 7, 8]
    );
    assert_eq!(cd::header(2, [0, 1, 2, 3]), [2, 0, 0, 0, 0, 1, 2, 3]);
    assert_eq!(cd::capacity(0x1234, 2048), [0, 0, 0x12, 0x34, 0, 0, 8, 0]);
}

#[test]
fn mode_lists() {
    let descriptor = Descriptor {
        density: 0x81,
        blocks: 0x01_0203,
        length: 2336,
    };
    let mut list = mode::reply(Some(descriptor));
    mode::push_page(&mut list, 0x0E, &[4, 5, 6]);
    mode::push_page(&mut list, 0x2A, &[]);
    let whole = list.clone();
    mode::finish(&mut list, 255);
    assert_eq!(list[0], 18);
    assert_eq!(list[1..], whole[1..]);

    let (first, pages) = mode::split(&list).unwrap();
    assert_eq!(first, Some(descriptor));
    let (code, parameters, rest) = mode::page(pages).unwrap();
    assert_eq!((code, parameters), (0x0E, &[4, 5, 6][..]));
    assert_eq!(mode::page(rest), Some((0x2A, &[][..], &[][..])));
    assert_eq!(mode::page(&pages[..4]), None);
    assert_eq!(mode::split(&list[..10]), None);
    assert_eq!(mode::split(&[0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0]), None);

    mode::finish(&mut list, 5);
    assert_eq!(list, [4, 0, 0, 8, 0x81]);
    let mut empty = mode::reply(None);
    mode::finish(&mut empty, 0);
    assert_eq!(empty, Vec::new());
}
