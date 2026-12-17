// SPDX-License-Identifier: MPL-2.0
//! Game Boy family audio processing unit, shared by M-GB and M-GBA.
//!
//! Placeholder for M-GB (epic #742). Planned variants: DMG, CGB and AGB (the
//! last is consumed by the Game Boy Advance family). The research cut for the
//! APU writes the hardware specification here, in the order set by
//! `docs/process/CLEAN-ROOM.md`. Implementation follows from that header.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
