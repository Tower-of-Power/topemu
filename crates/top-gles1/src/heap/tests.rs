// SPDX-License-Identifier: MPL-2.0
use alloc::vec;

use super::*;

const PATH: [u8; 4] = [2, 0, 0, 0];
const ROOM: usize = 256;

fn image(name: u32, len: u32) -> Record {
    Record {
        kind: Kind::Image,
        name,
        len,
        ..Record::default()
    }
}

/// Name, place and length of every allocation, by slot.
fn places(heap: &Heap) -> Vec<(u32, u32, u32)> {
    let records = heap.table().records();
    records.map(|(_, r)| (r.name, r.at, r.len)).collect()
}

/// An arena of 256 bytes with allocations of 32, 40 and 1 bytes, all ones.
fn three() -> Heap {
    let mut heap = Heap::new(PATH, ROOM);
    for (name, len) in [(1, 32), (2, 40), (3, 1)] {
        let slot = heap.insert(image(name, len)).unwrap();
        heap.store(slot, 0, &vec![1; len as usize]);
    }
    assert_eq!(heap.table().check(ROOM), Ok(()));
    heap
}

#[test]
fn records_keep_every_field() {
    for kind in Kind::ALL {
        let record = Record {
            kind,
            level: 0x0102,
            name: 0x0304_0506,
            at: 7,
            len: 8,
            info: [9, 10, 11, 12, 13, 14, 15, u32::MAX],
        };
        assert_eq!(Record::decode(&record.encode()), Some(record));
    }
    assert_eq!(Record::default().encode(), [0; RECORD]);
    let mut unknown = [0; RECORD];
    unknown[0] = 7;
    assert_eq!(Record::decode(&unknown), None);
}

#[test]
fn the_first_gap_that_fits() {
    let mut heap = three();
    assert_eq!(places(&heap), [(1, 0, 32), (2, 32, 40), (3, 96, 1)]);
    heap.free(1);
    // Slot and gap of the second are free: 64 bytes, then 128 at the end.
    assert_eq!(heap.insert(image(4, 65)), Ok(1));
    assert_eq!(heap.insert(image(5, 33)), Ok(3));
    assert_eq!(heap.insert(image(6, 0)), Ok(4));
    let want = [(1, 0, 32), (4, 128, 65), (3, 96, 1), (5, 32, 33), (6, 0, 0)];
    assert_eq!(places(&heap), want);
    assert_eq!(heap.insert(image(7, 33)), Err(Full));
    assert_eq!(heap.insert(image(7, 32)), Ok(5));
    assert_eq!(heap.table().check(ROOM), Ok(()));
}

#[test]
fn freed_memory_is_zero() {
    let mut heap = three();
    for slot in 0..3 {
        heap.free(slot);
    }
    for block in heap.blocks() {
        assert!(block.bytes().iter().all(|byte| *byte == 0));
    }
}

#[test]
fn a_replacement_is_all_or_nothing() {
    let mut heap = three();
    let bytes = |heap: &Heap| heap.blocks().map(|block| block.bytes().to_vec());
    let before = bytes(&heap);
    // Two of them fit, the third does not.
    let new = [image(1, 32), image(2, 96), image(4, 96)];
    assert_eq!(heap.replace(&[0, 1], &new), Err(Full));
    assert_eq!(bytes(&heap), before);
    // The memory of both is one gap now, and what comes there is zero.
    assert_eq!(heap.replace(&[0, 1], &new[1..2]), Ok(vec![0]));
    assert_eq!(places(&heap), [(2, 0, 96), (3, 96, 1)]);
    let record = heap.record(0);
    assert_eq!(heap.data(&record), [0; 96]);
}

#[test]
fn the_table_can_be_full() {
    let mut heap = Heap::new(PATH, 32);
    let names = vec![image(1, 0); SLOTS];
    assert_eq!(
        heap.replace(&[], &names).map(|slots| slots.len()),
        Ok(SLOTS)
    );
    assert_eq!(heap.insert(image(1, 0)), Err(Full));
    assert_eq!(heap.replace(&[9], &[image(1, 1)]), Ok(vec![9]));
}

/// The lowest free slot, with a table that is scanned in parts.
#[test]
fn slots_beyond_the_first_part() {
    let mut heap = Heap::new(PATH, 32);
    for slot in 0..130 {
        assert_eq!(heap.insert(image(1, 0)), Ok(slot));
    }
    heap.free(129);
    heap.free(3);
    assert_eq!(heap.table().records().count(), 128);
    let two = [image(2, 0), image(3, 0)];
    assert_eq!(heap.replace(&[70], &two), Ok(vec![3, 70]));
    assert_eq!(heap.replace(&[], &two), Ok(vec![129, 130]));
}

/// Whether the arena of [`three`] is still a good one with this record in a slot.
fn with(slot: usize, change: impl FnOnce(&mut Record)) -> Result<(), StateError> {
    let mut heap = three();
    let mut record = heap.record(slot);
    change(&mut record);
    heap.set_record(slot, &record);
    heap.table().check(ROOM)
}

const REFUSED: Result<(), StateError> = Err(StateError::InvalidScalar);

#[test]
fn a_table_that_points_outside_is_refused() {
    assert_eq!(with(2, |_| ()), Ok(()));
    assert_eq!(with(2, |r| r.at = 256), REFUSED);
    assert_eq!(with(2, |r| r.at = u32::MAX - 31), REFUSED);
    assert_eq!(with(2, |r| r.len = 161), REFUSED);
    assert_eq!(with(2, |r| r.len = u32::MAX), REFUSED);
}

#[test]
fn a_table_with_an_overlap_is_refused() {
    assert_eq!(with(0, |r| r.len = 33), REFUSED);
    assert_eq!(with(2, |r| r.at = 64), REFUSED);
    // Two records with the same place.
    assert_eq!(with(2, |r| (r.at, r.len) = (32, 40)), REFUSED);
}

/// The gaps are the list of the free memory, so what a record does not have can be given again.
#[test]
fn a_loaded_table_continues_as_the_first() {
    let mut first = three();
    first.free(1);
    let mut second = Heap::new(PATH, ROOM);
    for (to, from) in second.blocks_mut().into_iter().zip(first.blocks()) {
        assert!(to.write(0, from.bytes()));
    }
    for len in [33, 0, 100, 64, 32, 1] {
        let (one, other) = (first.insert(image(9, len)), second.insert(image(9, len)));
        assert_eq!(one, other, "{len} bytes");
    }
    assert_eq!(places(&first), places(&second));
}

#[test]
fn a_table_has_its_length() {
    assert!(Table::new(&[0; RECORD]).is_none());
    assert!(Table::new(&vec![0; TABLE + 1]).is_none());
}

#[test]
fn a_broken_record_is_refused() {
    assert_eq!(with(3, |r| r.name = 1), REFUSED);
    assert_eq!(with(3, |r| (r.kind, r.at) = (Kind::Buffer, 32)), REFUSED);
    assert_eq!(with(3, |r| r.kind = Kind::Buffer), Ok(()));
    // A place between two units.
    assert_eq!(
        with(3, |r| *r = Record {
            at: 129,
            ..image(4, 1)
        }),
        REFUSED
    );
    let mut heap = three();
    assert!(heap.table.write(5 * RECORD, &[7]));
    assert_eq!(heap.table().check(ROOM), REFUSED);
}
