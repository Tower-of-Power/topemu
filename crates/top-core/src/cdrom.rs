// SPDX-License-Identifier: MPL-2.0
//! Mode 1 ECMA-130 product code over the raw sector and NGCD sector evidence
//! view (ADR-0016). P and Q have two check symbols per word. XA correction is
//! tracked by U-0210.
use crate::MediaFault;
use sha2::{Digest, Sha256};

/// Provenance of a sector's 2,352-byte main channel (ADR-0016).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum MainChannelEvidence {
    /// Supplied 2,352-byte raw main channel (MODE1/2352, CHD `MODE1_RAW`, or Audio).
    SuppliedRaw = 1,
    /// Reconstructed from 2,048 cooked user bytes (MODE1/2048, ISO, or CHD MODE1).
    ReconstructedCooked = 2,
    /// Synthesized virtual pregap or postgap sector.
    VirtualGap = 3,
    /// Provenance unavailable (legacy or synthetic `CdMedia` without an attached evidence view).
    Unknown = 4,
}

/// Provenance of a sector's subchannel Q bytes (ADR-0016).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubcodeEvidence {
    /// No subcode supplied; synthesized from layout.
    Synthesized,
    /// Supplied subcode whose 12-byte Q channel passed CRC-16.
    SuppliedValidQ([u8; 12]),
    /// Supplied subcode whose 12-byte Q channel failed CRC-16, preserved before replacement.
    SuppliedInvalidQ([u8; 12]),
    /// No position subcode exists for this synthesized inter-session address.
    Unavailable,
}

/// Provenance of a sector's track index for position reports (ADR-0016).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexEvidence {
    /// Taken from a valid supplied ADR=1 position Q channel.
    SuppliedValidQ(u8),
    /// Taken from an explicitly authored track index point.
    AuthoredLayout(u8),
    /// Synthesized default (0 before INDEX 01, 1 at or after INDEX 01).
    Synthesized(u8),
    /// Address outside any track extent.
    Unavailable,
}

impl IndexEvidence {
    #[must_use]
    pub const fn value(self) -> u8 {
        match self {
            Self::Unavailable => 0,
            Self::SuppliedValidQ(v) | Self::AuthoredLayout(v) | Self::Synthesized(v) => v,
        }
    }
}

/// Immutable per-sector NGCD evidence alongside the normalized frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SectorEvidence {
    pub main: MainChannelEvidence,
    pub subcode: SubcodeEvidence,
    pub index: IndexEvidence,
}

/// Immutable per-sector evidence view and format-independent protection key.
pub trait SectorEvidenceSource: Send + Sync {
    /// Versioned SHA-256 of the NGCD evidence view across `0..lead_out`.
    fn evidence_digest(&self) -> [u8; 32];
    /// SHA-256 of track 1's 2,048 user bytes from INDEX 01 through its last
    /// program sector, in ascending LBA order (`None` for audio-only discs).
    fn data_track_user_sha256(&self) -> Option<[u8; 32]>;
    /// Redump SHA-1 over track 1's original 2,352-byte program sectors.
    /// Returns None when any of those sectors was reconstructed from cooked data.
    fn data_track_raw_sha1(&self) -> Option<[u8; 20]> {
        None
    }
    /// Inspect the evidence view of one absolute frame (`0..lead_out`).
    ///
    /// # Errors
    /// Reports host I/O, CRC, or timeline faults without inventing bytes.
    fn sector_evidence(&self, frame: u32) -> Result<SectorEvidence, MediaFault>;
}

/// Canonical run-length SHA-256 hasher for the NGCD evidence view (`v1`).
/// Two discs from different containers with identical `SectorEvidence` at every
/// frame `0..lead_out` produce identical digests.
pub struct EvidenceHasher {
    hasher: Sha256,
    current: Option<(SectorEvidence, u32)>,
}

impl EvidenceHasher {
    #[must_use]
    pub fn new(lead_out: u32) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(b"NGCD evidence view v1\0");
        hasher.update(lead_out.to_le_bytes());
        Self {
            hasher,
            current: None,
        }
    }

    pub fn push(&mut self, evidence: SectorEvidence) {
        match &mut self.current {
            Some((prev, count)) if *prev == evidence => *count += 1,
            Some(_) => {
                self.flush();
                self.current = Some((evidence, 1));
            }
            None => self.current = Some((evidence, 1)),
        }
    }

    fn flush(&mut self) {
        let Some((evidence, count)) = self.current.take() else {
            return;
        };
        self.hasher.update(count.to_le_bytes());
        self.hasher.update([evidence.main as u8]);
        match evidence.subcode {
            SubcodeEvidence::Synthesized => self.hasher.update([0]),
            SubcodeEvidence::SuppliedValidQ(q) => {
                self.hasher.update([1]);
                self.hasher.update(q);
            }
            SubcodeEvidence::Unavailable => self.hasher.update([3]),
            SubcodeEvidence::SuppliedInvalidQ(q) => {
                self.hasher.update([2]);
                self.hasher.update(q);
            }
        }
        match evidence.index {
            IndexEvidence::SuppliedValidQ(v) => self.hasher.update([1, v]),
            IndexEvidence::AuthoredLayout(v) => self.hasher.update([2, v]),
            IndexEvidence::Synthesized(v) => self.hasher.update([3, v]),
            IndexEvidence::Unavailable => self.hasher.update([4]),
        }
    }

    #[must_use]
    pub fn finish(mut self) -> [u8; 32] {
        self.flush();
        self.hasher.finalize().into()
    }
}

/// Extract BCD index from a valid 12-byte Q block when ADR == 1.
#[must_use]
pub const fn q_position_index(q: &[u8; 12]) -> Option<u8> {
    if q[0] & 0x0f != 1 {
        return None;
    }
    let hi = q[2] >> 4;
    let lo = q[2] & 0x0f;
    if hi < 10 && lo < 10 {
        Some(hi * 10 + lo)
    } else {
        None
    }
}

fn double(x: u8) -> u8 {
    (x << 1) ^ if x & 0x80 == 0 { 0 } else { 0x1d }
}

fn symbols<const N: usize>(raw: &mut [u8; 2352], offsets: [usize; N]) -> bool {
    let (mut sum, mut weighted) = (0, 0);
    for &offset in &offsets {
        sum ^= raw[offset];
        weighted = double(weighted) ^ raw[offset];
    }
    if sum == 0 {
        return false;
    }
    // A single bad symbol has magnitude S(1), and its distance from
    // the end determines the power of alpha in S(alpha).
    let mut power = sum;
    for &offset in offsets.iter().rev() {
        if power == weighted {
            raw[offset] ^= sum;
            return true;
        }
        power = double(power);
    }
    false
}

pub(crate) fn correct(raw: &mut [u8; 2352], p: bool, q: bool) -> bool {
    let mut changed = false;
    for lane in 0..2 {
        if p {
            for column in 0..43 {
                let indices = core::array::from_fn::<_, 26, _>(|i| match i {
                    24 => 2076 + 2 * column + lane,
                    25 => 2162 + 2 * column + lane,
                    _ => 12 + lane + 2 * column + 86 * i,
                });
                changed |= symbols(raw, indices);
            }
        }
        if q {
            for row in 0..26 {
                let indices = core::array::from_fn::<_, 45, _>(|i| match i {
                    43 => 2248 + 2 * row + lane,
                    44 => 2300 + 2 * row + lane,
                    _ => 12 + lane + 2 * ((44 * i + 43 * row) % 1118),
                });
                changed |= symbols(raw, indices);
            }
        }
    }
    changed
}

pub(crate) fn edc(bytes: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xd801_8001 & 0u32.wrapping_sub(crc & 1));
        }
    }
    crc
}

// PC-FX sees logical block addresses; the shared media timeline includes the
// 150-frame lead-in bias. The normalized frame supplies PCM/raw and P–W together.
impl top_huc6272::scsi::CdDisc for crate::CdMedia {
    type Fault = MediaFault;

    fn last_track(&self) -> u8 {
        u8::try_from(self.tracks().len()).unwrap_or_default()
    }

    fn track(&self, number: u8) -> Option<top_huc6272::scsi::Track> {
        let track = self.tracks().get(usize::from(number.checked_sub(1)?))?;
        Some(top_huc6272::scsi::Track {
            lba: track.index_one - 150,
            adr: 1,
            control: if track.data { 4 } else { 0 },
        })
    }

    fn lead_out(&self) -> u32 {
        self.lead_out().saturating_sub(150)
    }

    fn read(
        &self,
        lba: u32,
        raw: &mut [u8; 2352],
        subcode: &mut [u8; 96],
    ) -> Result<bool, MediaFault> {
        let mut frame = crate::Frame::default();
        self.read_normalized(lba.saturating_add(150), &mut frame)?;
        *raw = frame.raw;
        *subcode = frame.subcode;
        Ok(frame.kind == crate::SectorKind::Mode1)
    }
}
