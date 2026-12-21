// SPDX-License-Identifier: MPL-2.0
//! Object Processor adapter for #607. Post phrase requests with OP as owner.
//! Capture HDB in `Device::sample`, publish local writes in `Device::effects`,
//! and raise Tom source 2 on STOP or GPU IRQ3 for a GPU interrupt object.
use super::{device::Device, machine::OP};

pub(super) const CHUNK: ([u8; 4], [u8; 4]) = (*b"JOPR", [3, 2, 0, 0]);

#[derive(Default)]
pub(super) struct ObjectProcessor;

impl Device for ObjectProcessor {}

impl ObjectProcessor {
    pub const MASTER: u8 = OP;

    #[expect(
        clippy::unused_self,
        reason = "dormant adapter hook gains device state in the owning cut"
    )]
    pub fn idle(&self) -> bool {
        true
    }

    /// The rank ceiling during a pass gap with RELEASE clear.
    #[expect(
        clippy::unused_self,
        reason = "dormant adapter hook gains device state in the owning cut"
    )]
    pub fn held_rank(&self) -> Option<u8> {
        None
    }
}
