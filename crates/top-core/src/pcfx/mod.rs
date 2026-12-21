// SPDX-License-Identifier: MPL-2.0
//! NEC PC-FX (`pcfx`) — M-PCFX, epic #856.
//!
//! [`board`] holds the board specification: memory map, bus timing, interrupts, timer,
//! controller ports, backup memory and reset. Each chip's specification lives in its own
//! module; the RAINBOW decoder is specified in `top-huc6271`.

pub mod board;
pub mod huc6261;
pub mod soundbox;
