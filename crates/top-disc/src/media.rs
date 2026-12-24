// SPDX-License-Identifier: MPL-2.0
//! Normalized disc timeline, sectors and the host frame provider.

use alloc::{boxed::Box, string::String, sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};

/// Control bit of a data track.
const CONTROL_DATA: u8 = 4;

/// Positions are absolute 75 Hz frames, including the 150-frame MSF bias.
#[derive(Clone, Copy, Debug)]
pub struct CdTrack {
    pub start: u32,
    pub index_one: u32,
    pub data: bool,
}

/// One normalized timeline frame, including any materialized pregap.
#[derive(Clone)]
pub struct CdSector {
    /// Raw Mode 1/XA bytes or little-endian interleaved stereo PCM.
    pub raw: [u8; 2352],
    /// The 96 packed P–W symbols following the two sync symbols.
    pub subcode: [u8; 96],
}

/// Main-channel interpretation supplied by the normalized frame source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectorKind {
    Mode1,
    Audio,
}

/// One normalized frame. Sources must fill every byte on success.
#[derive(Clone)]
pub struct Frame {
    pub raw: [u8; 2352],
    pub subcode: [u8; 96],
    pub kind: SectorKind,
}
impl Default for Frame {
    fn default() -> Self {
        Self {
            raw: [0; 2352],
            subcode: [0; 96],
            kind: SectorKind::Audio,
        }
    }
}

/// Host failure, never guest data or serialized machine state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MediaFault {
    pub frame: u32,
    pub container: String,
    pub path: String,
    pub code: u32,
    pub reason: String,
}

/// Immutable normalized media. Reads may block the host thread; guest time
/// cannot advance until the entire requested frame is available. The host
/// must validate container CRCs before returning success.
pub trait FrameSource: Send + Sync {
    /// Versioned canonical identity of the admitted source.
    fn identity(&self) -> [u8; 32];
    /// SHA-256 of raw bytes followed by subcode, computed with the identity pass.
    fn media_digest(&self) -> [u8; 32];
    /// Read one absolute timeline frame, including materialized gaps.
    /// # Errors
    /// Reports host I/O, CRC or identity failures without inventing bytes.
    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault>;
}

/// Shared immutable timeline, identity and normalized frame provider.
/// `CdToc` remains the resident import API's compatibility name.
#[derive(Clone, Default)]
pub struct CdMedia {
    tracks: Box<[CdTrack]>,
    lead_out: u32,
    /// `Arc<Vec<_>>` so `Box<[CdSector]>` → `Vec` → `Arc` keeps the same
    /// sector allocation. `Arc<[CdSector]>` would copy every byte.
    sectors: Arc<Vec<CdSector>>,
    media_digest: [u8; 32],
    fingerprint: Option<[u8; 32]>,
    source: Option<Arc<dyn FrameSource>>,
    layout: Option<Arc<crate::CdLayout>>,
    evidence: Option<Arc<dyn crate::SectorEvidenceSource>>,
    lead_in: crate::LeadIn,
    /// Control bits of each track, or empty when the importer supplied none.
    controls: Box<[u8]>,
}
/// Compatibility name for resident CUE/BIN callers.
pub type CdToc = CdMedia;
impl CdMedia {
    #[must_use]
    /// Admission requires the first track to start at frame zero: importers
    /// must materialize the initial pregap, rather than faulting on its reads.
    pub fn new(tracks: Box<[CdTrack]>, lead_out: u32) -> Option<Self> {
        Self::try_new(tracks, lead_out).ok()
    }

    /// Admit a timeline with a contextual explanation on failure.
    /// # Errors
    /// Refuses missing initial pregap or invalid track/index/lead-out bounds.
    pub fn try_new(tracks: Box<[CdTrack]>, lead_out: u32) -> Result<Self, &'static str> {
        if tracks.first().is_some_and(|track| track.start != 0) {
            return Err("first track must start at frame 0; materialize the initial pregap");
        }
        if tracks.is_empty()
            || tracks.len() > 99
            || lead_out >= 450_000
            || tracks[0].index_one != 150
            || tracks.iter().enumerate().any(|(i, t)| {
                t.start > t.index_one
                    || t.index_one >= tracks.get(i + 1).map_or(lead_out, |next| next.start)
            })
        {
            return Err("invalid CD timeline: tracks, INDEX 01 or lead-out");
        }
        Ok(Self {
            tracks,
            lead_out,
            ..Self::default()
        })
    }
    /// Admit tracks with a validated session-aware layout.
    ///
    /// # Errors
    /// Refuses inconsistent legacy track descriptors and session extents.
    pub fn with_layout(
        tracks: Box<[CdTrack]>,
        layout: Arc<crate::CdLayout>,
    ) -> Result<Self, &'static str> {
        if tracks.len() != layout.tracks().len()
            || tracks.iter().zip(layout.tracks()).any(|(track, extent)| {
                track.start != extent.start || track.index_one != extent.index_one
            })
        {
            return Err("CD track descriptors disagree with layout");
        }
        let lead_out = layout
            .sessions()
            .last()
            .ok_or("missing CD session")?
            .lead_out;
        Ok(Self {
            tracks,
            lead_out,
            layout: Some(layout),
            ..Self::default()
        })
    }

    /// Session and index extents when supplied by the importer.
    #[must_use]
    pub fn layout(&self) -> Option<&Arc<crate::CdLayout>> {
        self.layout.as_ref()
    }

    /// Read the equivalent raw BIN main channel, with explicit provenance.
    /// Synthesized frames supply normalized bytes. Unavailable frames return
    /// zero bytes with unavailable status. Subcode is kept in the frame's
    /// separate field. Use the normalized reader for audio playback.
    ///
    /// # Errors
    /// Reports an address outside the timeline or a provider fault.
    pub fn read_raw(&self, frame: u32, out: &mut Frame) -> Result<crate::CdRawStatus, MediaFault> {
        if !self.contains_frame(frame) {
            return Err(normalized_fault(frame, "frame outside admitted media"));
        }
        let status = self
            .layout()
            .map_or(crate::CdRawStatus::Unavailable, |layout| {
                layout
                    .track_at(frame)
                    .map_or(crate::CdRawStatus::Synthesized, |(_, track)| {
                        track
                            .raw_status(frame)
                            .unwrap_or(crate::CdRawStatus::Unavailable)
                    })
            });
        self.read_normalized(frame, out)?;
        if status == crate::CdRawStatus::Unavailable {
            out.raw.fill(0);
        }
        Ok(status)
    }

    /// Attach contiguous normalized sectors, beginning at the first track start,
    /// or at frame 0 when the disc carries a session layout.
    ///
    /// A layout with a density map stores only frames that lie in an area, in
    /// area order. Gap frames are omitted and a read there returns no sector.
    #[must_use]
    pub fn with_sectors(mut self, sectors: Box<[CdSector]>) -> Option<Self> {
        if sectors.len() != self.stored_sector_count()? {
            return None;
        }
        let mut hash = Sha256::new();
        for sector in &sectors {
            hash.update(sector.raw.as_slice());
            hash.update(sector.subcode.as_slice());
        }
        self.source = None;
        self.evidence = None;
        self.media_digest = hash.finalize().into();
        self.fingerprint = None;
        self.sectors = Arc::new(Vec::from(sectors));
        Some(self)
    }

    /// Attach an admitted immutable host provider. Both hashes come from the
    /// provider's full timeline pass or its host-metadata identity cache. This
    /// method trusts those hashes; it does not read or verify the source itself.
    #[must_use]
    pub fn with_frame_source(mut self, source: Arc<dyn FrameSource>) -> Option<Self> {
        let fingerprint = source.identity();
        if self.tracks.is_empty() || self.fingerprint.is_some_and(|id| id != fingerprint) {
            return None;
        }
        self.fingerprint = Some(fingerprint);
        self.media_digest = source.media_digest();
        self.source = Some(source);
        self.evidence = None;
        self.sectors = Arc::new(Vec::new());
        Some(self)
    }

    /// Attach an immutable NGCD sector-evidence view alongside the normalized media.
    #[must_use]
    pub fn with_evidence(mut self, evidence: Arc<dyn crate::SectorEvidenceSource>) -> Self {
        self.evidence = Some(evidence);
        self
    }

    /// Immutable NGCD sector-evidence view, when supplied by the importer.
    #[must_use]
    pub fn evidence(&self) -> Option<&Arc<dyn crate::SectorEvidenceSource>> {
        self.evidence.as_ref()
    }

    /// Attach what the importer knows of the lead-in. It is outside the
    /// identity and the digest, so it must follow from the disc's contents;
    /// nothing here checks that.
    #[must_use]
    pub const fn with_lead_in(mut self, lead_in: crate::LeadIn) -> Self {
        self.lead_in = lead_in;
        self
    }

    /// Properties of the lead-in; empty when the importer supplied none.
    #[must_use]
    pub const fn lead_in(&self) -> crate::LeadIn {
        self.lead_in
    }

    /// Attach the control bits of each track as Q has them: pre-emphasis 1,
    /// copy permitted 2, data 4, four channels 8. They are outside the identity
    /// and the digest, so they must follow from the disc's contents. None when
    /// they do not fit the tracks.
    #[must_use]
    pub fn with_controls(mut self, controls: Box<[u8]>) -> Option<Self> {
        let fits = |(track, &control): (&CdTrack, &u8)| {
            control < 16 && (control & CONTROL_DATA != 0) == track.data
        };
        if controls.len() != self.tracks.len() || !self.tracks.iter().zip(&controls).all(fits) {
            return None;
        }
        self.controls = controls;
        Some(self)
    }

    /// Control bits of a track, by its index in [`Self::tracks`]. Without bits
    /// from the importer, only the one for data can be set.
    #[must_use]
    pub fn control(&self, index: usize) -> Option<u8> {
        let track = self.tracks.get(index)?;
        let plain = if track.data { CONTROL_DATA } else { 0 };
        Some(self.controls.get(index).copied().unwrap_or(plain))
    }

    /// Whether the timeline covers this frame and a provider backs it.
    /// A frame in the gap of a density map is not covered.
    #[must_use]
    pub fn contains_frame(&self, frame: u32) -> bool {
        self.first_frame()
            .is_some_and(|start| start <= frame && frame < self.lead_out)
            && self.frame_has_sector(frame)
            && (self.source.is_some() || self.sector(frame).is_some())
    }

    fn frame_has_sector(&self, frame: u32) -> bool {
        self.layout()
            .is_none_or(|layout| layout.density().is_none() || layout.has_sector(frame))
    }

    /// Read an absolute frame and require the admitted track's kind.
    ///
    /// # Errors
    /// Reports an invalid position, a media source failure or a frame kind
    /// that disagrees with the timeline.
    pub fn read_frame(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        self.read_normalized(frame, out)?;
        if self
            .data_at(frame)
            .is_some_and(|data| data != (out.kind == SectorKind::Mode1))
        {
            return Err(normalized_fault(
                frame,
                "frame kind disagrees with admitted timeline",
            ));
        }
        Ok(())
    }

    /// Read an absolute timeline frame. The stored type of a CHD pregap may
    /// differ from its program track.
    ///
    /// # Errors
    /// Reports an invalid position or a media source failure.
    ///
    /// # Panics
    /// Panics if a resident extent violates the validated media layout.
    pub fn read_normalized(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if !self.contains_frame(frame) {
            return Err(normalized_fault(frame, "frame outside admitted media"));
        }
        if let Some(source) = &self.source {
            if Some(source.identity()) != self.fingerprint {
                return Err(normalized_fault(frame, "media identity changed"));
            }
            source.read(frame, out).map_err(|mut error| {
                error.frame = frame;
                error
            })?;
        } else {
            // The existing resident CUE path is a frame source too.
            let sector = self.sector(frame).expect("validated resident extent");
            out.raw = sector.raw;
            out.subcode = sector.subcode;
            out.kind = if self.data_at(frame).unwrap_or_default() {
                SectorKind::Mode1
            } else {
                SectorKind::Audio
            };
        }
        Ok(())
    }

    /// Absolute frame where the lead-out starts.
    #[must_use]
    pub const fn lead_out(&self) -> u32 {
        self.lead_out
    }

    /// Tracks in number order.
    #[must_use]
    pub fn tracks(&self) -> &[CdTrack] {
        &self.tracks
    }

    /// SHA-256 of each sector's raw bytes followed by its packed subcode.
    #[must_use]
    pub const fn media_digest(&self) -> [u8; 32] {
        self.media_digest
    }

    /// Attach the versioned canonical fingerprint computed by the host
    /// importer after all sectors have been finalized.
    #[must_use]
    pub fn with_fingerprint(mut self, fingerprint: [u8; 32]) -> Self {
        self.fingerprint = Some(fingerprint);
        self
    }

    /// Versioned canonical fingerprint, when supplied by a host importer.
    #[must_use]
    pub const fn fingerprint(&self) -> Option<[u8; 32]> {
        self.fingerprint
    }

    /// Resident sectors, beginning at the first track start. Empty for an
    /// external frame source; use `FrameSource::read` for container-independent reads.
    #[must_use]
    pub fn sectors(&self) -> &[CdSector] {
        self.sectors.as_slice()
    }

    /// One stereo pair of a resident sector, by absolute sample position.
    #[must_use]
    pub fn pcm_frame(&self, position: u64) -> Option<[i16; 2]> {
        let sector = u32::try_from(position / 588).ok()?;
        let offset = usize::try_from(position % 588).ok()? * 4;
        let raw = &self.sector(sector)?.raw;
        Some([
            i16::from_le_bytes([raw[offset], raw[offset + 1]]),
            i16::from_le_bytes([raw[offset + 2], raw[offset + 3]]),
        ])
    }

    /// Resident sector at an absolute frame. `None` for an external source
    /// and for a frame in the gap of a density map.
    #[must_use]
    pub fn sector(&self, pos: u32) -> Option<&CdSector> {
        let index = self.stored_index(pos)?;
        self.sectors.get(index)
    }

    fn stored_sector_count(&self) -> Option<usize> {
        if let Some(layout) = self.layout()
            && let Some(map) = layout.density()
        {
            let mut count = 0usize;
            for area in map.areas() {
                count = count.checked_add((area.end.checked_sub(area.start)?) as usize)?;
            }
            return Some(count);
        }
        let start = self.first_frame()?;
        Some((self.lead_out.checked_sub(start)?) as usize)
    }

    fn stored_index(&self, pos: u32) -> Option<usize> {
        if !self.frame_has_sector(pos) {
            return None;
        }
        if let Some(layout) = self.layout()
            && let Some(map) = layout.density()
        {
            let mut base = 0usize;
            for area in map.areas() {
                if (area.start..area.end).contains(&pos) {
                    return base.checked_add((pos - area.start) as usize);
                }
                base = base.checked_add((area.end.checked_sub(area.start)?) as usize)?;
            }
            return None;
        }
        Some(pos.checked_sub(self.first_frame()?)? as usize)
    }

    /// Kind of disc. Without a layout this is an ordinary CD.
    #[must_use]
    pub fn media_kind(&self) -> crate::MediaKind {
        self.layout()
            .map_or(crate::MediaKind::Cd, |layout| layout.media_kind())
    }
    fn first_frame(&self) -> Option<u32> {
        self.tracks.first().map(|track| {
            if self.layout.is_some() {
                0
            } else {
                track.start
            }
        })
    }

    fn data_at(&self, frame: u32) -> Option<bool> {
        if let Some(layout) = self.layout() {
            return layout
                .track_at(frame)
                .map(|(number, _)| self.tracks[usize::from(number) - 1].data);
        }
        self.track(frame)
            .checked_sub(1)
            .map(|index| self.tracks[index].data)
    }

    /// One-based number of the last track starting at or before this frame.
    /// Zero without tracks. The lead-out still reports the last track.
    #[must_use]
    pub fn track(&self, pos: u32) -> usize {
        self.tracks.partition_point(|t| t.start <= pos)
    }
}

fn normalized_fault(frame: u32, reason: &str) -> MediaFault {
    MediaFault {
        frame,
        container: String::from("normalized"),
        path: String::new(),
        code: 0,
        reason: String::from(reason),
    }
}

impl FrameSource for CdMedia {
    fn identity(&self) -> [u8; 32] {
        self.fingerprint.unwrap_or(self.media_digest)
    }
    fn media_digest(&self) -> [u8; 32] {
        self.media_digest
    }
    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        self.read_frame(frame, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admission_requires_materialized_initial_pregap() {
        let error = CdToc::try_new(
            alloc::vec![CdTrack {
                start: 150,
                index_one: 150,
                data: true
            }]
            .into_boxed_slice(),
            200,
        )
        .err()
        .unwrap();
        assert_eq!(
            error,
            "first track must start at frame 0; materialize the initial pregap"
        );
    }

    /// Track 1 starts its program at INDEX 01 = 00:02:00, INDEX 00 never
    /// follows INDEX 01, and each INDEX 01 precedes the next track and the
    /// lead-out.
    #[test]
    fn toc_rejects_inconsistent_layouts() {
        let t = |start, index_one| CdTrack {
            start,
            index_one,
            data: true,
        };
        let toc =
            |tracks: alloc::vec::Vec<CdTrack>, end| CdToc::new(tracks.into_boxed_slice(), end);
        assert!(toc(alloc::vec![t(0, 150), t(158, 160)], 170).is_some());
        assert!(toc(alloc::vec![t(0, 151)], 170).is_none());
        assert!(toc(alloc::vec![t(0, 150), t(161, 160)], 170).is_none());
        assert!(toc(alloc::vec![t(0, 150), t(150, 160)], 170).is_none());
        assert!(toc(alloc::vec![t(0, 150), t(158, 170)], 170).is_none());
    }
}
