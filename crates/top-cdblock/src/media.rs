// SPDX-License-Identifier: MPL-2.0
//! Immutable backing for CD block sector references. A provider failure is
//! a host error. The kernel restores the cut before the failed read.
//!
//! The cache holds at most the 200 buffered frames and a second set of 200
//! for a host transfer that outlives deletion. A miss reads the same
//! normalized frame from the admitted source. Cache contents, paths and
//! errors are excluded from machine identity and state files.

use alloc::{boxed::Box, collections::BTreeMap};
use top_disc::{CdMedia, Frame, MediaFault};

type Raw = [u8; crate::SECTOR_BYTES];

pub(super) type Cache = BTreeMap<u32, Box<Raw>>;

/// Inspection can consult the existing frames but must never fill or
/// evict them. A failed peek leaves the next guest access unaffected.
pub(super) enum Access<'a> {
    Active(&'a mut Cache),
    Passive(&'a Cache),
}

impl Access<'_> {
    /// The caller selects a range or derives a result before the next
    /// access. A provider never sees a request outside the admitted disc.
    pub(super) fn read<T>(
        &mut self,
        media: &CdMedia,
        fad: u32,
        use_frame: impl FnOnce(&Raw) -> T,
    ) -> Result<Option<T>, MediaFault> {
        if let Some(sector) = media.sector(fad) {
            return Ok(Some(use_frame(&sector.raw)));
        }
        if !media.contains_frame(fad) {
            return Ok(None);
        }
        let cached = match self {
            Self::Active(frames) => frames.get(&fad),
            Self::Passive(frames) => frames.get(&fad),
        };
        if let Some(raw) = cached {
            return Ok(Some(use_frame(raw)));
        }
        let mut frame = Frame::default();
        media.read_frame(fad, &mut frame)?;
        let result = use_frame(&frame.raw);
        if let Self::Active(frames) = self {
            if frames.len() == 2 * crate::BLOCKS {
                frames.clear();
            }
            frames.insert(fad, Box::new(frame.raw));
        }
        Ok(Some(result))
    }
}
