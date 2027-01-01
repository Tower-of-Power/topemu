// SPDX-License-Identifier: MPL-2.0
//! Commercial cartridge with preinstalled SIMMs.
//!
//! # Behaviour and quirks
//! 1. The boot flash is one sixteen-bit part, so area 0 has two byte lanes
//!    (inferred). The other areas have four.
//! 2. WCR selector n adds n wait clocks. Holes read FF. Both are model
//!    values, as the cabinet bus is not measured (U-5681).
//! 3. Flash latencies are the typical datasheet values, 8 µs for a byte,
//!    1 s for a sector and 32 s for a chip, at 25 MHz. They are recalled and
//!    not checked against the datasheet (U-5683).
//! 4. Video DMA moves one beat in two clocks and the list copy takes 100
//!    clocks (model, same as the diagnostic).
//!
//! # References
//! - docs/research/cps3/README.md §1, §3 and §4 (single-source).
//! - `crates/top-arcade/src/romset/cps3.rs`, keys and sockets.

use alloc::vec::Vec;
use top_arcade::{GameDef, LoadedRegions, RegionId, romset::cps3 as sets};
use top_arcade_cps3::{Board, Cartridge, Chip, Mode, Port, Timing};
use top_state::StateError;

const AREA: Port = Port {
    width: 4,
    waits: [0, 1, 2, 3],
    idle: [0; 4],
    undriven: [255; 4],
};

const TIMING: Timing = Timing {
    ports: [Port { width: 2, ..AREA }, AREA, AREA, AREA],
    flash_cycles: [200, 25_000_000, 800_000_000],
    dma_cycles: 2,
    list_cycles: 100,
};

pub(super) fn mount(game: &GameDef, regions: &LoadedRegions) -> Result<Board, StateError> {
    let cart = sets::CARTRIDGES
        .iter()
        .find(|cart| cart.set.set_name == game.set.set_name)
        .ok_or(StateError::IncompatibleOption("CPS-3 security cartridge"))?;
    let boot = regions.get(RegionId::MainCpu).ok_or(StateError::Identity)?;
    let chips = (1..=6)
        .flat_map(|slot| (0..8).map(move |chip| (slot, chip)))
        .filter_map(|(slot, chip)| {
            Some(Chip {
                slot,
                chip,
                bytes: regions.get(sets::simm(slot, chip))?.into(),
            })
        })
        .collect::<Vec<_>>();
    let mode = if cart.security.plain_operands {
        Mode::Fetch
    } else {
        Mode::Program
    };
    let security = Cartridge::keyed(cart.security.key, mode);
    Board::new(boot.into(), chips, Some(security), TIMING, cart.fram)
        .map_err(|_| StateError::Identity)
}
