// SPDX-License-Identifier: MPL-2.0
//! Session glue for Game Boy CDL-guided RGBDS source export (`#844`).

use alloc::{string::String, vec::Vec};
use top_core::{
    System,
    gb::{Gb, GbExt},
};
use top_host_api::{CdlFlags, DebugError};
use top_probe::{gb_export::export_rgbds, gb_symbols::GbSymbols};

use super::{gb::ROM, gb_tools::GbTools};

/// Export the mounted Game Boy cartridge ROM as re-assemblable RGBDS 1.0 source
/// guided by retained CDL coverage and imported symbols.
///
/// # Errors
/// Returns [`DebugError::Unavailable`] when CDL logging is disabled, or
/// [`DebugError::InvalidTarget`] when the ROM image cannot be exported.
pub(crate) fn export_source(
    system: &System<Gb>,
    tools: &GbTools,
    symbols: &GbSymbols,
) -> Result<String, DebugError> {
    let image = system.gb_cart().rom();
    let flags: Vec<u8> = tools
        .cdl_read(ROM, 0, image.len())?
        .into_iter()
        .map(CdlFlags::bits)
        .collect();
    export_rgbds(image, &flags, symbols)
        .map(|export| export.source)
        .map_err(|_| DebugError::InvalidTarget)
}
