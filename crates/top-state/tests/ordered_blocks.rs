// SPDX-License-Identifier: MPL-2.0
#![forbid(unsafe_code)]
use top_state::{MemBlock, MemClass, MemId, ordered_blocks};

const FIRST: MemId = MemId {
    path: [0; 4],
    key: 16,
};
const SECOND: MemId = MemId { key: 17, ..FIRST };
const CHILD: MemId = MemId {
    path: [2, 1, 0, 0],
    key: 1,
};

struct Board {
    ram: MemBlock,
    child: MemBlock,
}

impl Board {
    ordered_blocks!(ram => FIRST, child => CHILD);
}

fn block(id: MemId) -> MemBlock {
    MemBlock::new(id, MemClass::Volatile, 8)
}

#[test]
fn order_matches_mem_id_and_rejects_reserved_keys() {
    assert!(MemId::ordered(&[]));
    assert!(MemId::ordered(&[FIRST]));
    assert!(!MemId::ordered(&[MemId { key: 0, ..FIRST }]));
    let ids = [
        FIRST,
        SECOND,
        CHILD,
        MemId {
            path: [2, 0, 255, 255],
            key: 255,
        },
        MemId {
            path: [5, 1, 0, 0],
            key: 1,
        },
    ];
    for a in ids {
        for b in ids {
            assert_eq!(MemId::ordered(&[a, b]), a < b);
        }
    }
}

#[test]
fn both_visitors_use_the_same_table() {
    let mut board = Board {
        ram: block(FIRST),
        child: block(CHILD),
    };
    let mut ids = Vec::new();
    board.blocks(|b| ids.push(b.id()));
    board.blocks_mut(|b| ids.push(b.id()));
    assert_eq!(ids, [FIRST, CHILD, FIRST, CHILD]);
}

#[test]
#[should_panic(expected = "assertion")]
fn wrong_field_binding_is_detected() {
    let board = Board {
        ram: block(SECOND),
        child: block(CHILD),
    };
    board.blocks(|_| {});
}

#[test]
fn an_out_of_range_update_leaves_the_block_unchanged() {
    let mut ram = block(FIRST);
    assert!(ram.update(6, 2, |bytes| bytes.fill(0x5a)));
    for (at, len) in [(7, 2), (8, 1), (usize::MAX, 2)] {
        assert!(!ram.update(at, len, |_| panic!("refused range reached the edit")));
    }
    assert_eq!(ram.bytes(), [0, 0, 0, 0, 0, 0, 0x5a, 0x5a]);
}
