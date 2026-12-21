// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 system composition. Hardware specifications live in the device and board modules.

mod board;
mod cart;
mod expansion;
mod io;
mod sound;

/// Reference domain for the Atari 7800 composition in both operating modes.
pub const REFERENCE_DOMAIN: top_time::DomainId = top_time::A7800Timebase::REFERENCE_DOMAIN;
/// Native MARIA raster source. The compatibility raster retains the TIA tag.
pub const MARIA_SOURCE: top_bus::av::SourceId = top_bus::av::SourceId::Maria;
