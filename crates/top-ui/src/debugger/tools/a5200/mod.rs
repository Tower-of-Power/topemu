// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 debugger pages. The chip pages read console-neutral views, so
//! another machine with the same chip shows them too.
pub(super) mod display_list;
pub(super) mod dma;
pub(super) mod faults;
pub(super) mod gtia;
pub(super) mod memory;
pub(super) mod pokey;
