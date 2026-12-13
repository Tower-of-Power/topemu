// SPDX-License-Identifier: MPL-2.0
//! Aligned, file-backed `RawAudio` frames per crates/top-content/src/mmi/mod.rs notes 9-11.

use std::io::{BufReader, Read};

use sha2::{Digest, Sha256};
use top_core::{Frame, FrameSource, MediaFault, SectorKind};

use super::{ErrorKind, Identity, MemberSource, MmiError, PAIRS_PER_ABA};

const PAIR_BYTES: u64 = 4;

/// The verified `RawAudio` member and its normalized ABA extent. Clones share
/// the source descriptor. The frame reader requires no decoded PCM cache.
#[derive(Clone, Debug)]
pub struct AnalogSource {
    source: MemberSource,
    skip_pairs: u64,
    real_pairs: u64,
    groups: u64,
    tail_silence_pairs: u16,
    normalized_identity: [u8; 32],
    media_digest: [u8; 32],
}

impl AnalogSource {
    #[must_use]
    pub const fn source(&self) -> &MemberSource {
        &self.source
    }

    #[must_use]
    pub const fn skip_pairs(&self) -> u64 {
        self.skip_pairs
    }

    #[must_use]
    pub const fn real_pairs(&self) -> u64 {
        self.real_pairs
    }

    #[must_use]
    pub const fn groups(&self) -> u64 {
        self.groups
    }

    #[must_use]
    pub const fn tail_silence_pairs(&self) -> u16 {
        self.tail_silence_pairs
    }

    /// Read a signed ABA. Before zero the analog timeline supplies silence.
    /// Inside the extent only the final group's declared tail is zero-padded.
    ///
    /// # Errors
    /// Returns a media fault after the admitted extent or on a failed member read.
    pub fn read_aba(&self, aba: i64, out: &mut Frame) -> Result<(), MediaFault> {
        let mut frame = Frame {
            kind: SectorKind::Audio,
            ..Frame::default()
        };
        if let Ok(aba) = u64::try_from(aba) {
            let fault = |reason: String| MediaFault {
                // The FrameSource contract reports u32 frames. Preserve a larger
                // signed request in the diagnostic for callers of this method.
                frame: u32::try_from(aba).unwrap_or(u32::MAX),
                container: "MMI RawAudio".to_owned(),
                path: self.source.name().to_owned(),
                code: 1,
                reason,
            };
            if aba >= self.groups {
                return Err(fault(format!("ABA {aba} is outside 0..{}", self.groups)));
            }
            // Admitted counts bound the group and the full source byte range.
            let offset = (self.skip_pairs + aba * PAIRS_PER_ABA) * PAIR_BYTES;
            let len = group_bytes(aba, self.groups, self.tail_silence_pairs);
            self.source
                .read_exact_at(offset, &mut frame.raw[..len])
                .map_err(|error| fault(format!("ABA {aba}, member byte {offset}: {error}")))?;
        }
        *out = frame;
        Ok(())
    }
}

impl FrameSource for AnalogSource {
    fn identity(&self) -> [u8; 32] {
        self.normalized_identity
    }

    fn media_digest(&self) -> [u8; 32] {
        self.media_digest
    }

    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        self.read_aba(i64::from(frame), out)
    }
}

pub(super) fn admit(
    source: MemberSource,
    skip_pairs: u64,
    digital_end: u32,
) -> Result<AnalogSource, MmiError> {
    let audio_error =
        |detail: String| MmiError::new(ErrorKind::AudioExtent, detail).context(source.name());
    if !source.len().is_multiple_of(PAIR_BYTES) {
        return Err(audio_error(format!(
            "stereo PCM requires a multiple of {PAIR_BYTES} bytes, got {}",
            source.len()
        )));
    }
    let total_pairs = source.len() / PAIR_BYTES;
    let real_pairs = total_pairs.checked_sub(skip_pairs).ok_or_else(|| {
        audio_error(format!(
            "lead-in requires {skip_pairs} stereo pairs, got {total_pairs}"
        ))
    })?;
    let groups = real_pairs.div_ceil(PAIRS_PER_ABA);
    // The digital timeline starts at ABA 0, including its materialized pregap.
    if groups < u64::from(digital_end) {
        return Err(audio_error(format!(
            "digital interval requires {digital_end} analog groups, got {groups} from {real_pairs} pairs"
        )));
    }
    let tail_silence_pairs = u16::try_from(groups * PAIRS_PER_ABA - real_pairs)
        .map_err(|error| audio_error(error.to_string()))?;
    let media_digest = hash_groups(&source, skip_pairs, groups, tail_silence_pairs)?;
    let mut normalized = Identity::new(b"mld-analog-v1");
    normalized.field(&0u32.to_le_bytes()); // Origin ABA.
    normalized.field(&skip_pairs.to_le_bytes());
    normalized.field(&real_pairs.to_le_bytes());
    normalized.field(&tail_silence_pairs.to_le_bytes());
    normalized.field(&media_digest);
    // Bind the unbounded pre-origin silence as a rule. The frame byte stream
    // starts at ABA 0 and includes all real pairs and the final padded group.
    normalized.field(b"silence-before-origin");
    Ok(AnalogSource {
        source,
        skip_pairs,
        real_pairs,
        groups,
        tail_silence_pairs,
        normalized_identity: normalized.finish(),
        media_digest,
    })
}

fn hash_groups(
    source: &MemberSource,
    skip_pairs: u64,
    groups: u64,
    tail_silence_pairs: u16,
) -> Result<[u8; 32], MmiError> {
    let mut input =
        BufReader::with_capacity(64 * 1024, source.data.reader(skip_pairs * PAIR_BYTES));
    let mut digest = Sha256::new();
    let mut group = Frame::default();
    for index in 0..groups {
        let len = group_bytes(index, groups, tail_silence_pairs);
        input.read_exact(&mut group.raw[..len]).map_err(|error| {
            MmiError::new(
                ErrorKind::AudioExtent,
                format!("read normalized group {index}: {error}"),
            )
            .context(source.name())
        })?;
        group.raw[len..].fill(0);
        digest.update(group.raw);
        digest.update(group.subcode);
    }
    Ok(digest.finalize().into())
}

fn group_bytes(index: u64, groups: u64, tail_silence_pairs: u16) -> usize {
    if index + 1 == groups {
        2352 - usize::from(tail_silence_pairs) * 4
    } else {
        2352
    }
}
