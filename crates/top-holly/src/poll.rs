// SPDX-License-Identifier: MPL-2.0
//! # Registers that a program can poll without a visible effect
//!
//! Firmware and games wait in short loops that read one register until a bit
//! changes. A machine that keeps its clocks behind and looks for work after
//! every device access does both for each pass of such a loop. This module
//! names the registers for which it does not have to. It is one rule for every
//! machine with a Holly, and describes the model of this crate, not the chip.
//!
//! ## The rule
//!
//! A read of up to one word is *free* when it changes nothing in the board,
//! and when its value is known without bringing more than the raster up to the
//! present. After a free read no request, no line and no event is different, so
//! the machine does not have to look for work. What the clocks are owed stays
//! owed: the machine settles it at the next access that is not free, at the
//! next event or at a cut, whichever is first.
//!
//! | Register | Block | Why its read is free |
//! |---|---|---|
//! | `SB_ISTNRM` | system bus | Its bits change only at an event or by a write |
//! | `SPG_STATUS` | CORE | It compares the raster with other registers |
//!
//! ## Conditions
//!
//! 1. **Before the next event.** Every point where the raster or a render can
//!    raise an interrupt is an event of the machine, and it runs each one at
//!    its tick. Until then `SB_ISTNRM` keeps its value, and a raster that moves
//!    alone raises nothing ([`Spg::advance_before_event`]). A machine that
//!    finds itself at or past such a point settles everything as for any other
//!    device.
//! 2. **Lines from outside.** Bits 30 and 31 of `SB_ISTNRM` sum up the
//!    external lines and the errors. The machine carries a change of an
//!    external line to Holly when it happens: at an event or in the access that
//!    causes it.
//! 3. **Nothing else.** `SB_ISTEXT` and `SB_ISTERR` would pass the same test,
//!    but no measured loop reads them. A register is added with a measurement.
//!
//! [`Spg::advance_before_event`]: crate::spg::Spg::advance_before_event

use crate::core_regs::SPG_STATUS;
use crate::sb::SB_ISTNRM;

/// Whether a read at `offset` of the system bus block is free.
#[must_use]
pub const fn system_bus(offset: u32) -> bool {
    offset & !3 == SB_ISTNRM
}

/// Whether a read at `offset` of the CORE block is free, once the raster is at
/// the present.
#[must_use]
pub const fn graphics_core(offset: u32) -> bool {
    offset & !3 == SPG_STATUS
}
