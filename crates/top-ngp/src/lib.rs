// SPDX-License-Identifier: MPL-2.0
//! Neo Geo Pocket and Pocket Color family devices (ADR-0019).
//!
//! The family crate owns the Pocket tick rate and the battery calendar
//! ([`rtc`]). The `System<Ngp>` composition, the TMP95C061 peripherals, the
//! cartridge flash and every integration point stay in `top-core::ngp`, which
//! re-exports these items so existing paths keep working. This crate must not
//! depend on `top-core` or `top-content`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

pub mod rtc;

/// Scheduler ticks per second on the Pocket grid: one tick is 1/12,288,000 s
/// (ADR-0019 "One clock grid", SYS §12). This is the only definition of the
/// number. `top-core::ngp` and the RTC take it from here.
pub const TICKS_PER_SECOND: u64 = 12_288_000;
