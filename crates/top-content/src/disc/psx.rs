// SPDX-License-Identifier: MPL-2.0
//! The lead-in of a `PlayStation` disc, from the licence text on it.
//!
//! # Used in
//!
//! The `PlayStation` launch path, before the disc goes into the drive.
//!
//! # Overview
//!
//! The groove of a retail disc carries four characters that name its sales
//! region, and the drive gives a disc without them to no console
//! (`crates/top-psx-cdc/src/controller.rs`). No image format records them. The
//! disc also names its region in plain text, in the system area of the first
//! data track. This module reads the text and gives the characters that belong
//! to it.
//!
//! The import, the identity of a disc and its family do not depend on this.
//!
//! # Register / port map
//!
//! The user data of the fifth sector (`doc (psx-spx)` \[1]):
//!
//! | Offset | Text |
//! |---|---|
//! | `0x00` | `Licensed  by`, with ten spaces on either side |
//! | `0x20` | `Sony Computer Entertainment` and the region |
//!
//! | Region text | Characters | Sold in |
//! |---|---|---|
//! | `Inc.` | `SCEI` | Japan and Asia |
//! | `Amer  ica `, on older discs `of America` | `SCEA` | North America |
//! | `Euro pe   ` | `SCEE` | Europe |
//!
//! # Behaviour and quirks
//!
//! 1. The text is split over the line in odd places, so spaces do not count
//!    (`choice`). The name of the region may stand anywhere after the maker
//!    (`single-source (Mednafen)` \[2]): a North American disc of 1995 has
//!    `of America` there (measured on the image with the SHA-1
//!    `0737af9c6531e7a141666c63a1e3c7e78baeb693`). A place counts before
//!    `Inc.`, which can end the name of any company (`choice`).
//! 2. A disc with another text or none gets no characters. The drive then
//!    refuses it as it refuses a copy.
//! 3. The text is not what the drive of a real console reads. A disc whose
//!    text and groove disagree would be taken for the wrong region
//!    (`inferred`; no such disc is known to us).
//!
//! # Known unknowns
//!
//! None.
//!
//! # References
//!
//! 1. `psx-spx`, "CDROM Format", system area,
//!    <https://psx-spx.consoledev.net/cdromformat/>. Community specification.
//! 2. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:libretro.c:3097-3165`.
//!    Read for behaviour.

use top_disc::{CdMedia, Frame, LeadIn};

use super::{
    DiscError,
    family::{data_payload, read_error},
};

/// The sector of the first data track that holds the text.
const SECTOR: u32 = 4;
/// Bytes of the longest text.
const TEXT: usize = 0x46;
/// The text up to the region, without spaces.
const MAKER: &[u8] = b"LicensedbySonyComputerEntertainment";
/// In the order of the search.
const REGIONS: [(&[u8], [u8; 4]); 3] = [
    (b"America", *b"SCEA"),
    (b"Europe", *b"SCEE"),
    (b"Inc.", *b"SCEI"),
];

fn characters(user: &[u8]) -> Option<[u8; 4]> {
    let text: Vec<u8> = user[..TEXT]
        .iter()
        .copied()
        .filter(|&byte| byte != b' ')
        .collect();
    let region = text.strip_prefix(MAKER)?;
    REGIONS
        .iter()
        .find(|(name, _)| region.windows(name.len()).any(|text| text == *name))
        .map(|&(_, characters)| characters)
}

/// What is known of the lead-in of a disc for the `PlayStation`: what the
/// import knows, and the four characters that belong to its licence text.
/// They are missing if the disc has no such text.
///
/// # Errors
/// Reports a sector that the host cannot read.
pub fn playstation_lead_in(disc: &CdMedia) -> Result<LeadIn, DiscError> {
    let mut lead_in = LeadIn {
        wobble: None,
        ..disc.lead_in()
    };
    let tracks = disc.tracks();
    let Some(first) = tracks.iter().position(|track| track.data) else {
        return Ok(lead_in);
    };
    let end = tracks
        .get(first + 1)
        .map_or(disc.lead_out(), |next| next.start);
    let at = tracks[first].index_one + SECTOR;
    if at < end {
        let mut frame = Frame::default();
        disc.read_normalized(at, &mut frame)
            .map_err(|error| read_error(&error))?;
        lead_in.wobble = characters(&data_payload(at, &frame)?);
    }
    Ok(lead_in)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use top_disc::{CdTrack, DiscType, FrameSource, MediaFault, SectorKind, mode2};

    use super::*;

    const LINE: &[u8; 32] = b"          Licensed  by          ";

    /// One sector with a text and zeros around it.
    struct Pressing {
        at: u32,
        text: Vec<u8>,
        broken: bool,
    }

    impl FrameSource for Pressing {
        fn identity(&self) -> [u8; 32] {
            [1; 32]
        }

        fn media_digest(&self) -> [u8; 32] {
            [2; 32]
        }

        fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
            if self.broken {
                return Err(MediaFault {
                    frame,
                    container: "test".into(),
                    path: "disc".into(),
                    code: 5,
                    reason: "gone".into(),
                });
            }
            *out = Frame::default();
            out.kind = SectorKind::Mode1;
            out.raw[..12].copy_from_slice(&mode2::SYNC);
            out.raw[15] = mode2::MODE;
            out.raw[16..24].copy_from_slice(&[0, 0, 8, 0, 0, 0, 8, 0]);
            if frame == self.at {
                out.raw[24..24 + self.text.len()].copy_from_slice(&self.text);
            }
            mode2::seal_form1(&mut out.raw);
            Ok(())
        }
    }

    /// A disc with these tracks, given as start, index one and kind.
    fn disc(tracks: &[(u32, u32, bool)], lead_out: u32, source: Pressing) -> CdMedia {
        let tracks = tracks
            .iter()
            .map(|&(start, index_one, data)| CdTrack {
                start,
                index_one,
                data,
            })
            .collect();
        CdMedia::new(tracks, lead_out)
            .unwrap()
            .with_frame_source(Arc::new(source))
            .unwrap()
    }

    fn pressing(at: u32, line: &[u8]) -> Pressing {
        Pressing {
            at,
            text: [LINE, line].concat(),
            broken: false,
        }
    }

    fn wobble(line: &[u8]) -> Option<[u8; 4]> {
        let disc = disc(&[(0, 150, true)], 200, pressing(154, line));
        playstation_lead_in(&disc).unwrap().wobble
    }

    #[test]
    fn the_text_names_the_region() {
        for (line, characters) in [
            (&b"Sony Computer Entertainment Inc.\n"[..], b"SCEI"),
            (b"Sony Computer Entertainment Amer  ica ", b"SCEA"),
            (b"Sony Computer Entertainment of America", b"SCEA"),
            (b"Sony Computer Entertainment Euro pe   ", b"SCEE"),
            (b"Sony Computer EntertainmentEuropeInc.", b"SCEE"),
        ] {
            assert_eq!(wobble(line), Some(*characters));
        }
    }

    #[test]
    fn another_text_or_none_names_no_region() {
        assert_eq!(wobble(b""), None);
        assert_eq!(wobble(b"Sony Computer Entertainment "), None);
        assert_eq!(wobble(b"Somebody Else Entertainment Europe"), None);
        let empty = Pressing {
            at: 154,
            text: Vec::new(),
            broken: false,
        };
        let empty = disc(&[(0, 150, true)], 200, empty);
        assert_eq!(playstation_lead_in(&empty).unwrap(), LeadIn::default());
    }

    #[test]
    fn only_the_fifth_sector_of_the_first_data_track_counts() {
        let line = b"Sony Computer Entertainment Euro pe   ";
        let first = [(0, 150, true), (200, 200, true)];
        let read = |tracks: &[_], lead_out, at| {
            let disc = disc(tracks, lead_out, pressing(at, line));
            playstation_lead_in(&disc).unwrap().wobble
        };
        assert_eq!(read(&first, 300, 154), Some(*b"SCEE"));
        assert_eq!(read(&first, 300, 155), None);
        assert_eq!(read(&first, 300, 204), None);
        // After an audio track.
        let second = [(0, 150, false), (200, 210, true)];
        assert_eq!(read(&second, 300, 214), Some(*b"SCEE"));
        // Too short, and without data.
        assert_eq!(read(&[(0, 150, true)], 154, 154), None);
        assert_eq!(read(&[(0, 150, false)], 300, 154), None);
    }

    #[test]
    fn what_the_import_knows_is_kept() {
        let known = LeadIn {
            disc_type: Some(DiscType::Xa),
            wobble: Some(*b"SCEA"),
        };
        let source = pressing(154, b"Sony Computer Entertainment Inc.\n");
        let disc = disc(&[(0, 150, true)], 200, source).with_lead_in(known);
        let lead_in = playstation_lead_in(&disc).unwrap();
        assert_eq!(lead_in.disc_type, Some(DiscType::Xa));
        assert_eq!(lead_in.wobble, Some(*b"SCEI"));
    }

    #[test]
    fn a_disc_that_cannot_be_read_is_an_error() {
        let source = Pressing {
            broken: true,
            ..pressing(154, b"")
        };
        let disc = disc(&[(0, 150, true)], 200, source);
        assert!(playstation_lead_in(&disc).is_err());
    }
}
