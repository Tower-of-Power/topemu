// SPDX-License-Identifier: MPL-2.0
//! PC-FX CD target slot, owned separately from the KING SCSI host.
//! No CPU register or separate IRQ. #703 mounts the target here and routes
//! its cause levels through KING. See ADR-0037 §§4, 8.
//!
//! CORE1 has no attached chip in this slot.

use super::devices::Device;

pub(super) struct Drive;

impl Device for Drive {}
