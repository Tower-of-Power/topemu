// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 hardware units that need no kernel (ADR-0036).
//!
//! [`controller`] holds the devices a jack accepts, their levels and their pot
//! transfer. [`open_bios`] is the bundled monitor image. Cartridges live in
//! `top_cart::a5200`. The hardware contract, its numbered quirks and the
//! references are in the header of `top_core::a5200`, which also holds the
//! board, the scheduler and the state.

#![no_std]
#![forbid(unsafe_code)]

pub mod controller;
pub mod open_bios;
