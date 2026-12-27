// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com two-console serial cable.
//!
//! # Used in
//!
//! The Game.com and Pocket Pro in either position \[1].
//!
//! # Overview
//!
//! Two independent logic lines cross the UARTs. Each SM8521 supplies its
//! own bit clock from timer 0, including in HALT \[2]. The cable neither
//! interprets frames nor negotiates a rate.
//!
//! # Register / port map
//!
//! ```text
//! TxDB (51) -> peer RxDB (50)     low = 0, high = 1 (idle)
//! 002Bh..002Eh   URTT, URTR, URTS, URTC
//! 0050h..0051h   TM0C, TM0D
//! 0010h, 0012h   IE0, IF0 bit 3   shared send/receive request
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Each bit lasts 32 matches, with eight data bits low bit first,
//!    optional parity and one or two stops (official \[2]). Receiver
//!    sampling at mid-bit and keeping the first unread byte on overrun
//!    are inferred (U-4456).
//! 2. A change at tick t arrives at t + 1, before any sample there.
//!    One half main period is the minimum causal delay of the bench
//!    \[3]. Crossing the pins without inversion is inferred \[1]\[2].
//! 3. A step ending and a CPU write starting on the same tick drive
//!    only their final level \[3]\[4]. Reset releases the transmitter
//!    without driving the peer's transmitter or clearing the input.
//!
//! # Known unknowns
//!
//! - U-4455 covers cable wiring and the protocols used by software.
//! - U-4456 covers propagation, sampling phase and error behaviour.
//!
//! # References
//!
//! 1. `docs/research/gamecom/README.md:208-215` (single-source for Pocket Pro).
//! 2. Sharp SM8521 data sheet pp. 3, 5, 23–26, 31, 47–50 and
//!    `crates/top-sm8521/src/lib.rs:189-197`.
//! 3. ADR-0040 §2.7, `docs/adr/0040-multi-machine-bench.md:338-369`.
//! 4. ADR-0052 §4, `docs/adr/0052-gamecom-family.md:99-113`.

/// One reference tick between changing the output and driving the peer.
pub const LATENCY: u64 = 1;

/// Cross the two pins in receiving-end order. The bench supplies at most
/// one value per end, in order of driving end.
pub fn cross(driven: &[(u8, u64)]) -> impl Iterator<Item = (u8, u64)> {
    driven.iter().rev().map(|&(end, level)| (end ^ 1, level))
}
