// SPDX-License-Identifier: MPL-2.0
//! Right-jack 24LC256 facade over `top-a2600`.
//!
//! The device and its image live in `crates/top-a2600/src/eeprom.rs`. The
//! write-cycle length depends on [`Config`](super::Config) and `CPU_TICKS`,
//! which stay here so every clock value has one source.

pub use top_a2600::eeprom::{EEPROM_LEN, Image, PATH, Serial};

pub(super) const fn busy_cycles(config: super::Config) -> u64 {
    config.ticks_per_second().div_ceil(200 * super::CPU_TICKS)
}
