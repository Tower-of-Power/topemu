// SPDX-License-Identifier: MPL-2.0
//! Unit tests of the rules this crate states.

use crate::event::{DEFAULT_KEY_MAP, default_key};
use crate::inventory::{INTERFACES, Support, find, supported_count};
use crate::limits::HEAP_BYTES;
use crate::module::{FileKind, InfoError, LoadError, check_flat_size, parse_info};
use crate::object::{GateRange, IAPPLET, IBASE, Interface, SOURCED, slot_of};
use crate::state::Runtime;
use crate::storage::{fits_save_quota, is_save_path};

#[test]
fn key_map_and_function_agree() {
    for (i, &(control, key)) in DEFAULT_KEY_MAP.iter().enumerate() {
        assert_eq!(default_key(control), key);
        assert!(DEFAULT_KEY_MAP[i + 1..].iter().all(|r| r.0 != control));
    }
}

#[test]
fn inventory_names_are_unique() {
    for (i, entry) in INTERFACES.iter().enumerate() {
        assert!(
            INTERFACES[i + 1..].iter().all(|e| e.name != entry.name),
            "{}",
            entry.name
        );
        assert_eq!(find(entry.name), Some(entry));
    }
    let others = INTERFACES
        .iter()
        .filter(|e| e.support != Support::Yes)
        .count();
    assert_eq!(supported_count() + others, INTERFACES.len());
    assert_eq!(find("iapplet"), None);
}

#[test]
fn sourced_tables_start_with_their_parent() {
    for interface in SOURCED {
        let methods = interface.methods.expect("sourced");
        if let Some(parent) = interface.extends {
            let parent = SOURCED.iter().find(|i| i.name == parent).expect("listed");
            assert!(
                methods.starts_with(parent.methods.expect("sourced")),
                "{}",
                interface.name
            );
        }
    }
    assert_eq!(slot_of(&IBASE, "Release"), Some(1));
    assert_eq!(slot_of(&IAPPLET, "HandleEvent"), Some(2));
    let unsourced = Interface {
        name: "IShell",
        methods: None,
        extends: Some("IBase"),
    };
    assert_eq!(slot_of(&unsourced, "AddRef"), None);
}

#[test]
fn gates_round_trip_and_reject_the_rest() {
    let range = GateRange {
        base: 0xF000_0000,
        gates: 3,
    };
    for index in 0..3 {
        let address = range.address_of(index).expect("in range");
        assert_eq!(range.index_of(address), Some(index));
        assert_eq!(range.index_of(address | 1), None);
    }
    assert_eq!(range.address_of(3), None);
    assert_eq!(range.index_of(0xF000_000C), None);
    assert_eq!(range.index_of(0xEFFF_FFFC), None);
}

#[test]
fn flat_module_size() {
    assert_eq!(check_flat_size(0), Err(LoadError::Empty));
    assert_eq!(check_flat_size(1), Ok(()));
    assert_eq!(check_flat_size(HEAP_BYTES - 1), Ok(()));
    assert_eq!(check_flat_size(HEAP_BYTES), Err(LoadError::TooLarge));
}

#[test]
fn file_kinds() {
    assert_eq!(FileKind::from_extension("MOD"), FileKind::Module);
    assert_eq!(FileKind::from_extension("mif"), FileKind::Info);
    assert_eq!(FileKind::from_extension("bar"), FileKind::Resource);
    assert_eq!(FileKind::from_extension("sig"), FileKind::Signature);
    assert_eq!(FileKind::from_extension(""), FileKind::Data);
    assert_eq!(parse_info(&[]), Err(InfoError::LayoutNotSourced));
}

#[test]
fn runtime_starts_with_no_timer() {
    let runtime = Runtime::initial(1_234);
    assert_eq!(runtime.clock.time_base_ms, 1_234);
    assert_eq!(runtime.clock.uptime_ms, 0);
    assert!(runtime.timers.iter().all(|t| !t.active));
}

#[test]
fn save_data_rules() {
    assert!(is_save_path("udata"));
    assert!(is_save_path("udata/slot1"));
    assert!(!is_save_path("udata2/slot1"));
    assert!(!is_save_path("data/udata"));
    assert!(fits_save_quota(65_535, 1));
    assert!(!fits_save_quota(65_536, 1));
    assert!(!fits_save_quota(u32::MAX, 1));
}
