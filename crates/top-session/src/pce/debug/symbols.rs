// SPDX-License-Identifier: MPL-2.0
//! Project `HuC6280` logical, bus and image addresses onto debugger sidecars.

use alloc::{string::String, sync::Arc};
use top_core::{
    System,
    pce::{Pce, PceResolvedAddress, PceSpace},
};
use top_host_api::{DebugError, PCE_CPU_SOURCE, PceBankAddress, PceCodeAddress, Probe, SourceView};
use top_probe::symbols::pce::{PceSymbols, StorageAddress};

use super::PceSession;

impl PceSession {
    /// Install sidecar metadata before publishing the session.
    /// Existing rules keep their bound coordinates.
    pub fn set_pce_symbols(&mut self, symbols: Arc<PceSymbols>) {
        self.debugger.exec.obs.symbols = symbols;
    }
}

pub(super) fn rom_offset(
    system: &System<Pce>,
    storage: Option<top_core::pce::StorageByte>,
) -> Option<u32> {
    let byte = StorageAddress::from(storage?);
    (system.pce_debug_storage_id(PceSpace::Card) == Some(byte.store)).then_some(byte.offset)
}

fn coordinates(
    logical: Option<u16>,
    physical: Option<PceBankAddress>,
    rom: Option<u32>,
) -> impl Iterator<Item = PceCodeAddress> {
    [
        rom.map(PceCodeAddress::Rom),
        physical.map(PceCodeAddress::Physical),
        logical.map(PceCodeAddress::Logical),
    ]
    .into_iter()
    .flatten()
}

pub(super) fn source_coordinate(
    symbols: &PceSymbols,
    logical: u16,
    physical: Option<PceBankAddress>,
    rom: Option<u32>,
) -> Option<u32> {
    coordinates(Some(logical), physical, rom)
        .map(PceCodeAddress::pc)
        .find(|&pc| symbols.source().line_for(pc).is_some())
}

pub(super) fn logical_source(
    system: &System<Pce>,
    symbols: &PceSymbols,
    address: PceResolvedAddress,
) -> Option<u32> {
    source_coordinate(
        symbols,
        address.logical,
        Some(address.physical),
        rom_offset(system, address.storage),
    )
}

pub(super) fn label(
    system: &System<Pce>,
    symbols: &PceSymbols,
    address: PceCodeAddress,
) -> Option<(String, u32)> {
    let (logical, physical, rom) = match address {
        PceCodeAddress::Logical(pc) => {
            let at = system.pce_resolve_address(pc);
            (Some(pc), Some(at.physical), rom_offset(system, at.storage))
        }
        PceCodeAddress::Physical(at) => {
            let storage = system.pce_peek_physical(at.physical()).storage;
            (None, Some(at), rom_offset(system, storage))
        }
        PceCodeAddress::Rom(offset) => (None, None, Some(offset)),
    };
    symbols
        .resolve_candidates(coordinates(logical, physical, rom))
        .map(|(name, distance)| (name.into(), distance))
}

pub(super) fn view(session: &PceSession, pc: Option<u32>, interleaved: bool) -> Option<SourceView> {
    let symbols = &session.debugger.exec.obs.symbols;
    let address = pc.map_or_else(
        || {
            Some(PceCodeAddress::Logical(
                session.system.pce_cpu().registers.pc,
            ))
        },
        PceCodeAddress::from_pc,
    );
    let coordinate = match address {
        Some(PceCodeAddress::Logical(pc)) => logical_source(
            &session.system,
            symbols,
            session.system.pce_resolve_address(pc),
        ),
        Some(PceCodeAddress::Physical(at)) => {
            let storage = session.system.pce_peek_physical(at.physical()).storage;
            coordinates(None, Some(at), rom_offset(&session.system, storage))
                .map(PceCodeAddress::pc)
                .find(|&pc| symbols.source().line_for(pc).is_some())
        }
        _ => address.map(PceCodeAddress::pc),
    };
    crate::debug::source::excerpt(symbols.source(), coordinate, interleaved, |start, rows| {
        session.listing(PCE_CPU_SOURCE, start, rows)
    })
}

pub(super) fn check_rom(system: &System<Pce>, address: PceCodeAddress) -> Result<(), DebugError> {
    if let PceCodeAddress::Rom(offset) = address
        && system
            .pce_debug_bytes(PceSpace::Card)
            .is_none_or(|bytes| (offset as usize) >= bytes.len())
    {
        return Err(DebugError::InvalidTarget);
    }
    Ok(())
}
