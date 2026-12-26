// SPDX-License-Identifier: MPL-2.0
//! # CD-i label, Ready pregap and CD Bridge identification
//!
//! The family resolver keeps all matches on all data tracks. For a CD-i
//! mount, the first track tells the player how to list tracks in the
//! lead-in. The CDIC receives the disc type in the seconds field of point
//! `$A0` (see `top_disc::LeadIn`). No image bytes change.
//!
//! ## Format map
//!
//! | Format | Evidence | Type |
//! |---|---|---|
//! | Plain | Block 16, bytes 0–6, type 1 or 2, `CD-I `, version 1 | `$10` |
//! | Ready | Same label in a Form 1 sector at absolute 00:02:16 in the first audio pause | `$00` |
//! | Bridge | ISO 9660 primary volume, bytes 8–39, `CD-RTOS CD-BRIDGE` with space padding | `$20` |
//!
//! ## Behaviour and quirks
//!
//! 1. Plain labels use the program start (INDEX 01) as block zero.
//!    Ready requires INDEX 01 at or after 00:30:00 (official \[1]\[2]).
//!    A stored pause may start at 00:00:00 or 00:02:00. Probe file frame
//!    166 or 16 respectively and require the matching sector address.
//!    Refuse ambiguous origins. Recover sample byte order and scrambling
//!    on a copy, just as a data command does (`top_disc::mode2`, quirk 7).
//! 2. A bridge needs a valid primary descriptor and root extent. The
//!    system identifier is official for the profile in \[3]. Neither an
//!    XA sector nor a filename alone identifies a CD-i application.
//! 3. Lead-in types follow \[2]\[4] (high confidence). Choosing the first
//!    track for a mount is import policy. A later signature can make a
//!    disc a candidate without changing the first track's table of contents.
//!    An unknown type stays unknown, and an explicit type takes precedence.
//!
//! ## Known unknowns
//!
//! U-4695 covers other bridge layouts and player application discovery.
//!
//! ## References
//!
//! - \[1] Philips CD-i Full Functional Specification, chapter III, §2,
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap3>
//! - \[2] Philips and Sony CD-i Ready application note (October 1991,
//!   tentative), <https://icdia.co.uk/docs/index.html>
//! - \[3] DICOM PS3.12 F.2.2.1, <https://dicom.nema.org/medical/Dicom/2015c/output/chtml/part12/sect_F.2.2.html>
//! - \[4] psx-spx, CDROM Subchannels, <https://psx-spx.consoledev.net/cdromformat/>

use top_core::iso9660::{Block, DataTrack, Volume, primary_volume};
use top_disc::{
    CdMedia, CdRawStatus, DiscType, Frame,
    mode2::{self, Form, SectorFormat},
};

use super::{DiscError, ErrorKind, ProbeError, ResidentDisc, data_payload, read_error};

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

fn plain_label(block: &[u8]) -> bool {
    matches!(block, [1 | 2, b'C', b'D', b'-', b'I', b' ', 1, ..])
}

pub(in crate::disc) fn ready_label(raw: &[u8; 2352]) -> bool {
    let mut candidate = *raw;
    mode2::recover_data(&mut candidate, [0, 2, 0x16])
        && mode2::format(&candidate) == SectorFormat::Mode2Form1
        && plain_label(mode2::data(&candidate, Form::One))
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
            && stored_gap.saturating_add(prefix) >= READY_MIN_INDEX_ONE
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

pub(super) fn ready(disc: &ResidentDisc) -> Result<bool, DiscError> {
    let first = &disc.manifest().tracks[0];
    if first.data
        || first.index_one < READY_MIN_INDEX_ONE
        || !disc.manifest().layout.track(1).is_some_and(|track| {
            track.stored_start <= READY_LABEL_FRAME && track.stored_pregap == CdRawStatus::Stored
        })
    {
        return Ok(false);
    }
    let mut frame = Frame::default();
    disc.toc()
        .read_normalized(READY_LABEL_FRAME, &mut frame)
        .map_err(|error| read_error(&error))?;
    Ok(ready_label(&frame.raw))
}

/// Share the validated volume with the other ISO boot probes. A malformed
/// descriptor is a non-match, while a host read failure aborts the probe.
pub(super) fn probe_data(
    blocks: u32,
    read: &mut impl FnMut(u32) -> Result<Block, DiscError>,
    evidence: &mut CdiEvidence,
) -> Result<Option<Volume>, DiscError> {
    if blocks <= LABEL_BLOCK {
        return Ok(None);
    }
    let label = read(LABEL_BLOCK)?;
    if plain_label(&label) {
        evidence.plain = true;
        return Ok(None);
    }
    let mut read_block = |lba| {
        if lba == LABEL_BLOCK {
            Ok(label)
        } else {
            read(lba)
        }
    };
    match primary_volume(&mut DataTrack::new(blocks, &mut read_block)) {
        Ok(Some(volume)) => {
            evidence.bridge |= volume.descriptor[8..40]
                .strip_prefix(b"CD-RTOS CD-BRIDGE")
                .is_some_and(|padding| padding.iter().all(|&byte| byte == b' '));
            Ok(Some(volume))
        }
        Ok(None) | Err(ProbeError::Malformed) => Ok(None),
        Err(ProbeError::Read(error)) => Err(error),
    }
}

impl ResidentDisc {
    /// Share the admitted timeline with a CD-i player. Derive the lead-in
    /// from this disc, independently of any library scan or family choice.
    ///
    /// # Errors
    /// Reports a host failure reading the label or volume descriptors.
    pub fn cdi_media(&self) -> Result<CdMedia, DiscError> {
        let mut lead_in = self.toc().lead_in();
        if lead_in.disc_type.is_none() {
            lead_in.disc_type = self.cdi_disc_type()?;
        }
        Ok(self.toc().clone().with_lead_in(lead_in))
    }

    fn cdi_disc_type(&self) -> Result<Option<DiscType>, DiscError> {
        let first = &self.manifest().tracks[0];
        if !first.data {
            return Ok(ready(self)?.then_some(DiscType::Standard));
        }
        let mut read = |lba| {
            let at = first.index_one + lba;
            let mut frame = Frame::default();
            self.toc()
                .read_normalized(at, &mut frame)
                .map_err(|error| read_error(&error))?;
            data_payload(at, &frame)
        };
        let mut evidence = CdiEvidence::default();
        probe_data(first.program, &mut read, &mut evidence)?;
        Ok(if evidence.plain {
            Some(DiscType::Cdi)
        } else if evidence.bridge {
            Some(DiscType::Xa)
        } else {
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{identify_disc, import_cooked_iso};
    use top_disc::LeadIn;

    fn label() -> [u8; 2352] {
        let mut sector = [0; 2352];
        sector[..12].copy_from_slice(&mode2::SYNC);
        sector[12..16].copy_from_slice(&[0, 2, 0x16, 2]);
        sector[16..24].copy_from_slice(&[0, 0, 8, 0, 0, 0, 8, 0]);
        sector[24..31].copy_from_slice(b"\x02CD-I \x01");
        mode2::seal_form1(&mut sector);
        sector
    }

    #[test]
    fn ready_requires_a_form_one_label_at_the_right_address() {
        let raw = label();
        assert!(ready_label(&raw));
        for (offset, value) in [(14, 0x15), (15, 1), (20, 1), (24, 0xff), (30, 2)] {
            let mut bad = raw;
            bad[offset] = value;
            assert!(!ready_label(&bad), "byte {offset}");
        }
        let mut form_two = raw;
        form_two[18] = mode2::SUBMODE_FORM2;
        form_two[22] = mode2::SUBMODE_FORM2;
        mode2::seal_form2(&mut form_two);
        assert!(!ready_label(&form_two));
    }

    #[test]
    fn ready_origin_must_be_unique_and_index_one_late_enough() {
        let raw = label();
        let probe = |gap, prefix| ready_prefix(gap, prefix, |_| Ok(raw));
        assert_eq!(probe(2099, None).unwrap(), None);
        assert_eq!(probe(2100, None).unwrap(), Some(150));
        assert_eq!(probe(2249, Some(0)).unwrap(), None);
        assert_eq!(probe(2250, Some(0)).unwrap(), Some(0));
        assert_eq!(
            probe(2250, None).unwrap_err().kind(),
            ErrorKind::InvalidTimeline
        );
    }

    #[test]
    fn cdi_mount_keeps_lead_in_evidence_and_skips_short_tracks() {
        let disc = import_cooked_iso(&vec![0; 16 * 2048]).unwrap();
        assert_eq!(disc.cdi_media().unwrap().lead_in(), LeadIn::default());
        let mut bytes = vec![0; 17 * 2048];
        bytes[16 * 2048..][..7].copy_from_slice(b"\x02CD-I \x01");
        for explicit in [None, Some(DiscType::Other(0x33))] {
            let disc = import_cooked_iso(&bytes).unwrap();
            let fingerprint = disc.fingerprint();
            let (toc, manifest) = disc.into_parts();
            let lead = LeadIn {
                disc_type: explicit,
                wobble: Some(*b"TEST"),
            };
            let disc = ResidentDisc::from_parts(toc.with_lead_in(lead), fingerprint, manifest);
            assert!(identify_disc(Some(&disc)).unwrap().cdi.plain);
            let mounted = disc.cdi_media().unwrap();
            assert_eq!(
                mounted.lead_in().disc_type,
                explicit.or(Some(DiscType::Cdi))
            );
            assert_eq!(mounted.lead_in().wobble, lead.wobble);
            assert_eq!(disc.toc().lead_in(), lead);
            assert_eq!(mounted.sectors().as_ptr(), disc.toc().sectors().as_ptr());
        }
    }

    #[test]
    fn a_descriptor_read_failure_is_not_an_unidentified_disc() {
        let mut evidence = CdiEvidence::default();
        let mut read = |lba| {
            let mut block = [0; 2048];
            if lba == 16 {
                block[..7].copy_from_slice(b"\x01CD001\x01");
                Ok(block)
            } else {
                Err(DiscError::new(ErrorKind::Io, "missing sector"))
            }
        };
        let result = probe_data(18, &mut read, &mut evidence);
        assert!(matches!(result, Err(error) if error.kind() == ErrorKind::Io));
        assert_eq!(evidence, CdiEvidence::default());
    }
}
