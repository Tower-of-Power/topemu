// SPDX-License-Identifier: MPL-2.0
//! Commercial cartridge, with its SIMMs programmed or blank.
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
//! 5. The SIMMs of a set with a disc are blank, all bits one (model). How a
//!    new cabinet leaves the factory is not known.
//!
//! # References
//! - docs/research/cps3/README.md §1, §3 and §4 (single-source).
//! - `crates/top-arcade/src/romset/cps3.rs`, keys and sockets.

use super::needs_disc;
use alloc::{vec, vec::Vec};
use top_arcade::{GameDef, LoadedRegions, RegionId, romset::cps3 as sets};
use top_arcade_cps3::{Board, CHIP_BYTES, Cartridge, Chip, Mode, Port, Timing};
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
    let blank = needs_disc(game);
    let chips = (1..)
        .zip(cart.simms)
        .flat_map(|(slot, chips)| (0..chips).map(move |chip| (slot, chip)))
        .map(|(slot, chip)| {
            let bytes = match regions.get(sets::simm(slot, chip)) {
                Some(bytes) => bytes.into(),
                None if blank => vec![0xff; CHIP_BYTES].into(),
                None => return Err(StateError::Identity),
            };
            Ok(Chip { slot, chip, bytes })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mode = if cart.security.plain_operands {
        Mode::Fetch
    } else {
        Mode::Program
    };
    let security = Cartridge::keyed(cart.security.key, mode);
    Board::new(boot.into(), chips, Some(security), TIMING, cart.fram)
        .map_err(|_| StateError::Identity)
}
