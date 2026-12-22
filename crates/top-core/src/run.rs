// SPDX-License-Identifier: MPL-2.0
//! Building blocks for a composition's stoppable scheduler.

pub use crate::exec::{
    Hit, MAX_MASTERS, Pass, PassReport, Reason, Receipt, ReceiptUpdate, Receipts, RunMark, flatten,
    site_order, take_ties, take_ties_by,
};
