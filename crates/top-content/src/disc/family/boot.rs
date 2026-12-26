// SPDX-License-Identifier: MPL-2.0
//! Console boot evidence used by the shared disc resolver.
//!
//! 1. `PlayStation` boots the ISO root's `SYSTEM.CNF` BOOT entry on the cdrom
//!    device, or PSX.EXE by default. BOOT2 is outside this rule. \[1].
//! 2. Saturn's first data block begins with the SYSTEM ID hardware field.
//!    Dreamcast has a different hardware ID at the start of its boot data
//!    track. The Dreamcast probe needs that track from the density-aware
//!    importer for GD-ROM, or the second session for MIL-CD. \[2]\[3].
//!
//! References
//! - \[1] Sony `PlayStation` Operating System manual, application boot,
//!   <https://psx.arthus.net/sdk/Psy-Q/DOCS/Devrefs/os.pdf#page=15>;
//!   psx-spx (single-source for fallback), <https://psx-spx.consoledev.net/cdromfileformats/>
//! - \[2] Sega Disc Format Standard Specification, System ID (official),
//!   <https://docs.exodusemulator.com/Archives/SSDDV25/segahtml/prgg/sofg/disc/hon/p04_10.htm>
//! - \[3] Dreamcast Wiki, IP.BIN (single-source),
//!   <https://dreamcast.wiki/IP.BIN>

use top_core::iso9660::{Block, DataTrack, Extent, Volume};

use super::{DiscError, Probe};

pub(super) fn playstation(track: &mut DataTrack<'_, DiscError>, volume: &Volume) -> Probe<bool> {
    let (mut config, mut exe) = (None, None);
    volume.visit_root_files(track, |name, extent| {
        if name.eq_ignore_ascii_case(b"SYSTEM.CNF") {
            config = Some(extent);
        } else if name.eq_ignore_ascii_case(b"PSX.EXE") {
            exe = Some(extent);
        }
    })?;
    if let Some(Extent { start, bytes }) = config.filter(|extent| extent.bytes > 0) {
        let block = track.block(start)?;
        let bytes = &block[..bytes.min(2048) as usize];
        return Ok(bytes
            .split(|&byte| matches!(byte, b'\r' | b'\n'))
            .any(|line| {
                let Some(separator) = line.iter().position(|&byte| byte == b'=') else {
                    return false;
                };
                let value = line[separator + 1..].trim_ascii();
                line[..separator].trim_ascii().eq_ignore_ascii_case(b"BOOT")
                    && value
                        .get(..6)
                        .is_some_and(|device| device.eq_ignore_ascii_case(b"cdrom:"))
                    && value.len() > 6
            }));
    }
    if let Some(exe) = exe.filter(|extent| extent.bytes >= 8) {
        return Ok(track.block(exe.start)?.starts_with(b"PS-X EXE"));
    }
    Ok(false)
}

pub(super) fn saturn_boot_sector(block: &Block) -> bool {
    block.starts_with(b"SEGA SEGASATURN ")
}

/// Check the first 2,048-byte boot block of the selected Dreamcast data track.
/// The caller selects the track using the disc's density or session layout.
#[must_use]
pub fn dreamcast_boot_sector(block: &Block) -> bool {
    block.starts_with(b"SEGA SEGAKATANA ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dreamcast_hardware_id_is_at_the_start_of_the_boot_block() {
        let mut block = [0; 2048];
        block[1..17].copy_from_slice(b"SEGA SEGAKATANA ");
        assert!(!dreamcast_boot_sector(&block));
        block[..16].copy_from_slice(b"SEGA SEGAKATANA ");
        assert!(dreamcast_boot_sector(&block));
        block[..16].copy_from_slice(b"SEGA SEGASATURN ");
        assert!(!dreamcast_boot_sector(&block));
    }
}
