// SPDX-License-Identifier: MPL-2.0
//! Read-only Jaguar main-bus arbitration evidence.

use alloc::{sync::Arc, vec::Vec};

use super::{JagBusLoad, LastWriter};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JagBusEntry {
    /// Half-open reference-tick interval. Master IDs and waiter bits index
    /// the field's master list.
    Span {
        start: u64,
        end: u64,
        owner: Option<u8>,
        waiting: u8,
    },
    /// A beat opened a DRAM row. The address identifies physical DRAM.
    Page {
        at: u64,
        bank: u8,
        row: u32,
        address: u32,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JagBusField {
    pub start: u64,
    pub end: u64,
    pub masters: Vec<(&'static str, JagBusLoad)>,
    pub entries: Vec<JagBusEntry>,
    /// Entries stop at the recording limit. The totals cover the full field.
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct JagBusView {
    pub field: Option<Arc<JagBusField>>,
    /// Current last-writer evidence for the requested physical DRAM byte.
    pub writer: Option<(u32, LastWriter)>,
}
