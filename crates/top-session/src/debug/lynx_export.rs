// SPDX-License-Identifier: MPL-2.0
//! Mount-time container bytes and read-only glue for Lynx CDL export.

use alloc::{boxed::Box, string::String, vec::Vec};
use top_core::{
    System,
    cartridge::lynx::Resolved,
    lynx::{Lynx, LynxDebugExt},
};
use top_host_api::{CdlFlags, DebugError, lynx as api};
use top_probe::{
    lynx_export::{export_bll, export_cartridge},
    m65sc02::Profile,
    symbols::Symbols,
};

use super::lynx::LynxSharedObserver;

/// The board retains the original BLL program or the mounted cartridge ROM.
/// Keep the container bytes it omitted when mounting the payload.
pub(crate) struct Container {
    header: Box<[u8]>,
    trailer: Box<[u8]>,
}

impl Container {
    pub(crate) fn from_resolved(resolved: &Resolved<'_>) -> Self {
        let (header, trailer) = resolved.container_bytes();
        Self {
            header: Box::from(header),
            trailer: Box::from(trailer),
        }
    }

    pub(crate) fn export_source(
        &self,
        system: &System<Lynx>,
        observer: &LynxSharedObserver,
        profile: Profile,
        symbols: &Symbols,
    ) -> Result<String, DebugError> {
        let result = if let Some((load, payload)) = system.lynx_bll_program() {
            let flags: Vec<_> = observer
                .cdl_read(api::DRAM, u64::from(load), payload.len())?
                .into_iter()
                .map(CdlFlags::bits)
                .collect();
            export_bll(
                &self.header,
                payload,
                &self.trailer,
                &flags,
                load,
                profile,
                symbols,
            )
        } else {
            let rom = system.lynx_cart_rom_bytes();
            let flags: Vec<_> = observer
                .cdl_read(api::CART_ROM, 0, rom.len())?
                .into_iter()
                .map(CdlFlags::bits)
                .collect();
            export_cartridge(
                &self.header,
                rom,
                &flags,
                system.lynx_cart_debug().banks,
                system.lynx_cart_rom_offsets(),
                profile,
            )
        };
        result.map_err(|_| DebugError::InvalidTarget)
    }
}
