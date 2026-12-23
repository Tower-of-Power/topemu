// SPDX-License-Identifier: MPL-2.0
//! The kernel's declaration macros reach consumers through the facade.

use top_systems::{Resource, ResourceTable, register_masters, static_table};

register_masters!(Master { Cpu, Video });

fn table() -> &'static ResourceTable {
    static_table!(ResourceTable::exact::<
        { Master::COUNT },
        { Resource::Global as usize + 1 },
    >(|hash| hash))
}

#[test]
fn declaration_macros_expand_through_the_facade() {
    assert_eq!([Master::Cpu as usize, Master::Video as usize], [0, 1]);
    assert!(core::ptr::eq(table(), table()));
}
