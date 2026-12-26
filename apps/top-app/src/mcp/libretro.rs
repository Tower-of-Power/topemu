// SPDX-License-Identifier: MPL-2.0
//! Hosted libraries use the desktop catalog and the MCP session's save root.

use std::{io, path::Path};

use top_content::Source;
use top_libretro_host::HostedMemoryView;
use top_mcp::{LibretroCore, LoadRequest, Machine, Region, RegionMemory, Result, ToolError};
use top_runtime::config::Config;

use super::{Host, Session, TIMEOUT, format_refusal, session_folders, start};
use crate::{
    folders,
    launch::libretro::{CoreLookup, desktop_config, stage_with_catalog},
};

fn failed(error: io::Error) -> ToolError {
    ToolError(error.to_string())
}

impl Host {
    fn catalog(&self) -> Result<(Config, CoreLookup)> {
        let folders = folders::headless_folders().map_err(failed)?;
        let config = if self.explicit_config {
            self.config.clone()
        } else {
            desktop_config(&folders).map_err(failed)?
        };
        let lookup = CoreLookup::scan(&folders, &config);
        Ok((config, lookup))
    }

    pub(super) fn list_cores(&self) -> Result<Vec<LibretroCore>> {
        let (_, lookup) = self.catalog()?;
        Ok(lookup
            .catalog
            .cores()
            .iter()
            .map(|core| LibretroCore {
                id: core.id.clone(),
                path: core.path.clone(),
                name: core.display_name.clone(),
                extensions: core.extensions.clone(),
            })
            .collect())
    }

    pub(super) fn start_libretro(
        &self,
        core: &Path,
        request: &LoadRequest,
    ) -> Result<Box<dyn Machine>> {
        let (mut config, lookup) = self.catalog()?;
        let path = lookup.resolve(core).map_err(failed)?;
        if !request.path.is_file() {
            return Err(ToolError(format!(
                "There is no game at {}.",
                request.path.display()
            )));
        }
        crate::bios::set_path(
            &mut config,
            crate::bios::FOLDER,
            Some(&self.bios_folder(request)?.to_string_lossy()),
        );
        let (folders, scratch) = session_folders(request).map_err(failed)?;
        let staged = stage_with_catalog(
            &config,
            &folders,
            &path,
            Some(&Source::file(&request.path)),
            None,
            &lookup.catalog,
            &request.options,
        )
        .map_err(format_refusal)?;
        start(request, &staged, scratch)
    }
}

impl Session {
    fn hosted_memory<T: Send + 'static>(
        &self,
        read: impl FnOnce(HostedMemoryView<'_>) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.game
            .runtime
            .inspect_hosted_memory(move |view| {
                read(view.ok_or_else(|| ToolError::new("No hosted memory is available."))?)
            })
            .map_err(failed)?
            .recv_timeout(TIMEOUT)
            .map_err(|error| ToolError(format!("Could not inspect hosted memory: {error}")))?
    }
}

// Reserve the first two IDs for raw buffers. Descriptor numbers stay stable
// even when a core omits a buffer or publishes an unreadable descriptor.
impl RegionMemory for Session {
    fn regions(&mut self) -> Result<Vec<Region>> {
        self.hosted_memory(|view| {
            let mut regions = Vec::new();
            let mut add = |id, name, data: &[u8]| {
                if !data.is_empty() {
                    regions.push(Region {
                        id,
                        name,
                        size: data.len() as u64,
                        writable: false,
                    });
                }
            };
            add(0, "system_ram".into(), view.system_ram);
            add(1, "save_ram".into(), view.save_ram);
            for (index, region) in view.regions.iter().enumerate() {
                add(index as u64 + 2, format!("map_{index}"), region.data);
            }
            Ok(regions)
        })
    }

    fn read(&mut self, id: u64, offset: u64, len: u64) -> Result<Vec<u8>> {
        self.hosted_memory(move |view| {
            let invalid = || ToolError::new("Invalid libretro memory range.");
            let data = match id {
                0 => view.system_ram,
                1 => view.save_ram,
                _ => {
                    let index = usize::try_from(id - 2).map_err(|_| invalid())?;
                    view.regions.get(index).ok_or_else(invalid)?.data
                }
            };
            let start = usize::try_from(offset).map_err(|_| invalid())?;
            let count = usize::try_from(len).map_err(|_| invalid())?;
            data.get(start..)
                .and_then(|bytes| bytes.get(..count))
                .map(<[u8]>::to_vec)
                .ok_or_else(invalid)
        })
    }
}
