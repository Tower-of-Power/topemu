// SPDX-License-Identifier: MPL-2.0
//! `HuC6272` KING at ports 600–6FF and AC/BC data apertures, IRQ source 2.
//! The board supplies raster/latch edges and waits; the chip owns KRAM,
//! register effects and each transfer continuation. See ADR-0037 §4.

pub(super) use top_huc6272::King;
