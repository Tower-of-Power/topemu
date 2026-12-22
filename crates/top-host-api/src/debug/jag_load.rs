// SPDX-License-Identifier: MPL-2.0
//! Jaguar shared-bus load over a complete Tom field.

use crate::Time;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JagBusLoad {
    /// Transfers granted during the field.
    pub transfers: u64,
    /// Reference ticks of bus ownership within the field.
    pub busy: u64,
    /// Reference ticks spent waiting by the transfers granted in the field.
    pub wait: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JagLoadView {
    pub start: Time,
    pub end: Time,
    pub m68k: JagBusLoad,
    pub gpu: JagBusLoad,
    pub dsp: JagBusLoad,
    pub object_processor: JagBusLoad,
    pub blitter: JagBusLoad,
}
