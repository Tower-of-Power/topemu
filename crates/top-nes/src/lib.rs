// SPDX-License-Identifier: MPL-2.0
//! NES, Famicom and Dendy hardware modules (ADR-0029).

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]
// Moving family-internal items across a crate boundary makes them public.
#![allow(clippy::missing_panics_doc, clippy::must_use_candidate)]

extern crate alloc;

pub mod cpu;
pub mod family_basic;
pub mod game_genie;
pub mod joy;
pub mod nsf;
pub mod profile;
pub mod sunsoft5b;
pub mod three_d_block;
pub mod vrc7_audio;
pub mod ym2413_audio;
