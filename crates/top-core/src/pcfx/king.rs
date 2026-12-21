// SPDX-License-Identifier: MPL-2.0
//! HuC6272 KING slot at ports 600–6FF and AC/BC data apertures.
//! IRQ source 2. #687 mounts registers and KRAM here, then #703 and #712
//! attach the SCSI target and its transfer stages. See [board](super::board).
//!
//! CORE1 has no attached chip in this slot.

use super::devices::Device;

pub(super) struct King;

impl Device for King {}
