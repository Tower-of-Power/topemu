// SPDX-License-Identifier: MPL-2.0
//! Boot inputs and disc identity of an installed CD unit. The units, their RAM
//! and the numbered notes 10–12 are in `top_pce::cd`.

use alloc::boxed::Box;

use sha2::{Digest, Sha256};
use top_state::{MemId, file::Medium};

pub use top_pce::cd::{
    ARCADE_PRO_FIRMWARE_SHA1, BRAM_LEN, CdBoard, CdUnit, FirmwareRole, GamesExpressHardwareError,
    SuperProvider,
};
pub(in crate::pce) use top_pce::cd::{
    BRAM, BRAM_CHUNK, BRAM_PATH, BRAM_START, BramState, PORT_START, SUPER_CHUNK, SUPER_END,
    SUPER_PATH, SUPER_RAM, SUPER_SIG, SUPER_START, SuperRam, SuperState, new_bram, peek_ram,
    write_ram,
};

use crate::CdMedia;

pub(in crate::pce) const WORK: MemId = MemId {
    path: super::transport::PATH,
    key: 1,
};
pub(in crate::pce) const STAGED: MemId = MemId {
    path: super::transport::PATH,
    key: 2,
};

/// Boot inputs for an installed CD unit. The immutable disc manifest is in
/// tray-slot order. Slot zero is initially inserted when the list is nonempty.
pub struct CdBoot<'a> {
    pub board: CdBoard,
    pub firmware: &'a [u8],
    pub discs: Box<[CdMedia]>,
    pub bram: Option<&'a [u8; BRAM_LEN]>,
}

pub(in crate::pce) fn medium(media: &CdMedia) -> Option<Medium> {
    let lead_out = media.lead_out();
    if media.tracks().is_empty()
        || lead_out <= super::playback::BIAS
        || !media.contains_frame(super::playback::BIAS)
    {
        return None;
    }
    let hash = media.fingerprint().unwrap_or_else(|| {
        // Unfingerprinted resident fixtures still bind the track geometry
        // as well as the raw and subcode digest.
        let mut h = Sha256::new();
        h.update(b"PCE CD resident v1");
        h.update(media.media_digest());
        h.update(lead_out.to_be_bytes());
        for track in media.tracks() {
            h.update(track.start.to_be_bytes());
            h.update(track.index_one.to_be_bytes());
            h.update([u8::from(track.data)]);
        }
        if let Some(layout) = media.layout() {
            for session in layout.sessions() {
                h.update([session.first_track, session.last_track]);
                h.update(session.start.to_be_bytes());
                h.update(session.lead_out.to_be_bytes());
            }
        }
        h.finalize().into()
    });
    Some(Medium {
        hash,
        len: u64::from(lead_out) * (2352 + 96),
    })
}
