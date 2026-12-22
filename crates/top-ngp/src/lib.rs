// SPDX-License-Identifier: MPL-2.0
//! Neo Geo Pocket and Pocket Color family devices (ADR-0019).
//!
//! The family crate owns the Pocket tick rate, the battery calendar
//! ([`rtc`]), the shutdown tracker ([`shutdown`]), the optional HLE BIOS support
//! ([`hle`]) and the durable save
//! protocol ([`persist`]: sealed formats, the transactional store, the
//! publication fence and the writer, all without I/O).
//! The `System<Ngp>` composition and the TMP95C061 peripherals live in
//! `top-core::ngp`, which re-exports family items to preserve their public paths.
//! Cartridge flash lives in `top-cart::ngp`. This crate is independent of
//! `top-core` and `top-content`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod hle;
pub mod persist;
pub mod rtc;
pub mod shutdown;
pub mod sound;

/// Scheduler ticks per second on the Pocket grid: one tick is 1/12,288,000 s
/// (ADR-0019 "One clock grid", SYS §12). This is the only definition of the
/// number. `top-core::ngp` and the RTC take it from here.
pub const TICKS_PER_SECOND: u64 = 12_288_000;
