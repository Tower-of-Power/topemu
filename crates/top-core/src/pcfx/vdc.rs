// SPDX-License-Identifier: MPL-2.0
//! `HuC6270` slots at ports 400–5FF and the A4/A8/B4/B8 apertures.
//!
//! 1. Each chip has 64 Kiwords of VRAM and a private SATB, DMA and pending
//!    CPU access. IRQ sources are 3 and 1 respectively. \[1]\[2]
//! 2. A2 selects control/status or data. Either byte address activates the
//!    word strobe, reading its low byte or zero-extending a write. \[1]
//! 3. The VDCs finish their dot work in A/B order before the encoder changes
//!    sync. Each receives the same free-running dot clock on the console. \[3]
//!
//! ## Known unknowns
//!
//! U-1722 tracks the CPU and DMA service phase.
//! U-1743 tracks the horizontal phase against KING and Rainbow.
//!
//! ## References
//!
//! 1. [Console board](super::board), notes 3–8 (single-source for lanes).
//! 2. [Shared VDC](top_huc6270), VRAM population and DMA.
//! 3. [Encoder](super::huc6261), timing and VDC input.

use top_huc6270::{Port, Vdc, VramGeometry};

pub(super) const PATHS: [[u8; 4]; 2] = [*b"VDC0", *b"VDC1"];

pub(super) fn new(index: usize) -> Vdc {
    Vdc::new_stamped(VramGeometry::PcFx, PATHS[index])
}

pub(super) const fn port(address: u32) -> Port {
    if address & 4 == 0 {
        Port::ControlWord
    } else {
        Port::DataWord
    }
}
