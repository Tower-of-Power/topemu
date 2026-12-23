// SPDX-License-Identifier: MPL-2.0
//! Attached SNES cartridge devices. The kernel-free boards are in `top-snes`;
//! the Super Game Boy stays here because it contains the Game Boy machine.

pub(super) use top_snes::chips::{bsx_st, cx4, misc, msu1, nec_dsp, sa1, st018, sufami_turbo};

pub(super) mod sgb;

#[cfg(test)]
mod misc_tests;
#[cfg(test)]
mod sa1_tests;
#[cfg(test)]
mod superfx_tests;
