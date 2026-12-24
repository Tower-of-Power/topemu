// SPDX-License-Identifier: MPL-2.0
//! Console boot evidence used by the shared disc resolver.
//!
//! 1. CD-i places its volume descriptor at data block 16. The CD-i Ready
//!    application note uses absolute 00:02:16 in a stored first audio-track
//!    pregap when INDEX 01 is at or after 00:30:00. Official \[1]\[2].
//!    Check for the label at file frame 16 or 166. Its header must identify
//!    absolute 00:02:16. This admits an image based at 00:02:00 or 00:00:00,
//!    respectively (import policy, using the LBA/MSF relationship in \[7]).
//!    The probe recognizes scrambled or word-swapped labels on a temporary
//!    copy, preserving the original stored bytes (single-source, \[7]).
//! 2. A CD Bridge PVD can explicitly name `CD-RTOS CD-BRIDGE`. That
//!    identifies a bridge candidate. Other layouts and the player's full
//!    application discovery are open under U-4695. Official \[3].
//! 3. `PlayStation` boots the ISO root's `SYSTEM.CNF` BOOT entry on the cdrom
//!    device, or PSX.EXE by default. BOOT2 is outside this rule. \[4].
//! 4. Saturn's first data block begins with the SYSTEM ID hardware field.
//!    Dreamcast has a different hardware ID at the start of its boot data
//!    track. The Dreamcast probe needs that track from the density-aware
//!    importer for GD-ROM, or the second session for MIL-CD. \[5]\[6].
//!
//! References
//! - \[1] Philips CD-i Full Functional Specification, chapter III,
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap3>
//! - \[2] Philips and Sony CD-i Ready application note (October 1991,
//!   tentative), <https://icdia.co.uk/docs/index.html>
//! - \[3] DICOM PS3.12 F.2.2, <https://dicom.nema.org/medical/Dicom/2015c/output/chtml/part12/sect_F.2.2.html>
//! - \[4] Sony `PlayStation` Operating System manual, application boot,
//!   <https://psx.arthus.net/sdk/Psy-Q/DOCS/Devrefs/os.pdf#page=15>;
//!   psx-spx (single-source for fallback), <https://psx-spx.consoledev.net/cdromfileformats/>
//! - \[5] Sega Disc Format Standard Specification, System ID (official),
//!   <https://docs.exodusemulator.com/Archives/SSDDV25/segahtml/prgg/sofg/disc/hon/p04_10.htm>
//! - \[6] Dreamcast Wiki, IP.BIN (single-source),
//!   <https://dreamcast.wiki/IP.BIN>
//! - \[7] MAME CD-i CD interface, `src/mame/philips/cdicdic.cpp:752–810`,
//!   <https://github.com/mamedev/mame/blob/043dda967f580d5d926117ce2c0d01320e5379f/src/mame/philips/cdicdic.cpp#L752-L810>

use top_core::iso9660::{Block, DataTrack, Extent, primary_volume};
use top_disc::mode2::{self, Form, SectorFormat};

use super::{DiscError, ErrorKind, Probe};

const LABEL_BLOCK: u32 = 16;
pub(in crate::disc) const READY_LABEL_FRAME: u32 = 150 + LABEL_BLOCK;
const READY_MIN_INDEX_ONE: u32 = 30 * 75;

/// Positive CD-i format evidence. A hybrid can provide multiple signatures.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CdiEvidence {
    pub plain: bool,
    pub ready: bool,
    pub bridge: bool,
}

pub(in crate::disc) fn ready_index_one(index_one: u32) -> bool {
    index_one >= READY_MIN_INDEX_ONE
}

pub(in crate::disc) fn ready_label(raw: &[u8; 2352]) -> bool {
    const HEADER: [u8; 4] = [0, 2, 0x16, 2];
    let matches = |raw: &[u8; 2352]| {
        raw[12..16] == HEADER
            && mode2::format(raw) == SectorFormat::Mode2Form1
            && plain_label(mode2::data(raw, Form::One))
    };
    if matches(raw) {
        return true;
    }
    let mut candidate = *raw;
    if !candidate.starts_with(&mode2::SYNC) {
        for word in candidate.as_chunks_mut::<2>().0 {
            word.swap(0, 1);
        }
        if !candidate.starts_with(&mode2::SYNC) {
            return false;
        }
    }
    if candidate[12..16] != HEADER {
        mode2::scramble(&mut candidate);
    }
    matches(&candidate)
}

pub(in crate::disc) fn ready_prefix(
    stored_gap: u32,
    declared_prefix: Option<u32>,
    mut read: impl FnMut(u32) -> Result<[u8; 2352], DiscError>,
) -> Result<Option<u32>, DiscError> {
    let mut resolved = None;
    for prefix in [0, 150] {
        let label_frame = READY_LABEL_FRAME - prefix;
        if declared_prefix.is_none_or(|declared| declared == prefix)
            && ready_index_one(stored_gap.saturating_add(prefix))
            && label_frame < stored_gap
            && ready_label(&read(label_frame)?)
        {
            if resolved.is_some() {
                return Err(DiscError::new(
                    ErrorKind::InvalidTimeline,
                    "CD-i Ready label appears at both supported pregap offsets",
                ));
            }
            resolved = Some(prefix);
        }
    }
    Ok(resolved)
}

fn plain_label(block: &[u8]) -> bool {
    matches!(block.first(), Some(1 | 2)) && &block[1..7] == b"CD-I \x01"
}

pub(super) fn cdi_plain(
    blocks: u32,
    read: &mut impl FnMut(u32) -> Result<Block, DiscError>,
    evidence: &mut CdiEvidence,
) -> Result<(), DiscError> {
    if blocks > LABEL_BLOCK {
        let label = read(LABEL_BLOCK)?;
        evidence.plain |= plain_label(&label);
    }
    Ok(())
}

pub(super) fn probe_iso(
    track: &mut DataTrack<'_, DiscError>,
    cdi: &mut CdiEvidence,
) -> Probe<bool> {
    let Some(volume) = primary_volume(track)? else {
        return Ok(false);
    };
    cdi.bridge |= volume.descriptor[8..40].trim_ascii_end() == b"CD-RTOS CD-BRIDGE";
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
