// SPDX-License-Identifier: MPL-2.0
//! Synthetic disc side shared by the unit tests. No real media is involved.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use top_disc::{CdMedia, CdTrack};
use top_state::{Pod, Put};

use crate::{LdFormat, LdRegions, LdSide, PictureVbi, VbiEntry, VbiField, VbiTable};

pub const LEAD_IN: u32 = 4;
pub const ACTIVE: u32 = 74;
pub const LEAD_OUT: u32 = 3;
/// First frame of the second track, and the end of the digital stream.
pub const TRACK_TWO: u32 = 200;
pub const DIGITAL_END: u32 = 400;

struct Bytes(Vec<u8>);
impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Positional savestate bytes, also used to compare two states.
pub fn encoded(state: &impl Pod) -> Vec<u8> {
    let mut out = Bytes(Vec::new());
    state.put(&mut out);
    out.0
}

/// Savestate file bytes, with the field headers.
pub fn encoded_file(state: &impl Pod) -> Vec<u8> {
    let mut out = Bytes(Vec::new());
    state.put_file(&mut out);
    out.0
}

pub fn digital() -> CdMedia {
    let track = |start, index_one, data| CdTrack {
        start,
        index_one,
        data,
    };
    let tracks: Box<[_]> = Box::new([track(0, 150, true), track(TRACK_TWO, 210, false)]);
    CdMedia::new(tracks, DIGITAL_END).unwrap()
}

pub fn vbi(count: u32) -> VbiTable {
    let entry = |field, code| VbiEntry {
        field,
        valid: true,
        code,
        stop: false,
    };
    VbiTable::new(
        (0..count)
            .map(|index| PictureVbi {
                field_a: entry(VbiField::A, 0xf8_0000 + index),
                field_b: entry(VbiField::B, 0),
            })
            .collect(),
    )
}

pub fn side(format: LdFormat) -> LdSide {
    let digital = Arc::new(digital().with_fingerprint([1; 32]));
    LdSide {
        sequence: 0,
        side: 0,
        format,
        regions: LdRegions {
            lead_in: LEAD_IN,
            active: ACTIVE,
            lead_out: LEAD_OUT,
        },
        analog: digital.clone(),
        digital,
        vbi: vbi(LEAD_IN + ACTIVE + LEAD_OUT),
        video_identity: [2; 32],
        identity: [3; 32],
    }
}

pub fn sides() -> Vec<LdSide> {
    vec![side(LdFormat::Cav)]
}
