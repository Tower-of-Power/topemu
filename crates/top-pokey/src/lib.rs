// SPDX-License-Identifier: MPL-2.0
//! Atari POKEY sound and I/O chip, shared by the Atari 5200 and 7800.
//! The shared hardware specification belongs here (issue #457). Atari 7800
//! cartridge sound wiring is specified in `top-core` (issue #585).
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
