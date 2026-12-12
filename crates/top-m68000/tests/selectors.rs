// SPDX-License-Identifier: MPL-2.0
use top_m68000::{Act, Cond, EDGE_LIST, ENTRIES, Kind, MICRO_OPS};

#[test]
fn generated_selector_ids_round_trip() {
    for uop in MICRO_OPS {
        let kind = uop.kind.raw();
        let act = uop.act.raw();
        assert_eq!(Kind::from_raw(kind).unwrap().raw(), kind);
        assert_eq!(Act::from_raw(act).unwrap().raw(), act);
    }
    for act in ENTRIES.iter().filter_map(|entry| entry.select) {
        let raw = act.raw();
        assert_eq!(Act::from_raw(raw).unwrap().raw(), raw);
    }
    for edge in EDGE_LIST {
        let raw = edge.cond.raw();
        assert_eq!(Cond::from_raw(raw).unwrap().raw(), raw);
    }
    assert!(Act::from_raw(u16::MAX).is_none());
    assert!(Kind::from_raw(u8::MAX).is_none());
    assert!(Cond::from_raw(u8::MAX).is_none());
}
