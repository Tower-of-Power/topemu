// SPDX-License-Identifier: MPL-2.0
//! SCSI-2: bus signals, command fields and the reply formats of a CD drive.
//!
//! # Used in
//!
//! Controllers (initiators) and drives (targets) of any machine. The crate
//! has no clock and no state: it names lines and phases, reads fields of
//! command blocks and builds replies. When a drive answers, what it refuses
//! and how it identifies itself belong to the drive.
//!
//! # Modules
//!
//! - [`bus`]: phases, the lines of both sides, and the [`bus::ScsiBus`]
//!   boundary between a controller and its target.
//! - [`command`]: length, address and count fields.
//! - [`sense`]: status codes and the fixed sense format.
//! - [`position`]: BCD, minute-second-frame and block addresses.
//! - [`cd`]: table of contents, subchannel, header and capacity replies.
//! - [`mode`]: mode parameter lists.
//!
//! # Conventions
//!
//! Multi-byte fields are big-endian. A block address counts from the first
//! block of the program area; the disc timeline starts 150 frames earlier.
//! There are 75 frames in a second.
//!
//! # References
//!
//! - \[1] ANSI X3.131-1994, *Small Computer System Interface - 2*: bus phases
//!   (6.1), command descriptor block (7.2), status (7.3), REQUEST SENSE
//!   (8.2.14), mode parameters (8.3.3), CD-ROM devices (14).
//! - \[2] The drive notes 7 and 9 to 12 in the header of `top-huc6272`, from
//!   which these formats were taken, with their own sources.
//!
//! Research provenance: the formats were written for the drive in \[2] and
//! moved here. The section numbers of \[1] are recalled, not checked again.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod bus;
pub mod cd;
pub mod command;
pub mod mode;
pub mod position;
pub mod sense;

#[cfg(test)]
mod tests;
