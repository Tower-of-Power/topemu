// SPDX-License-Identifier: MPL-2.0
//! GD-ROM layout, identity and in-memory GDI / CHD import.

use alloc::vec;
use alloc::vec::Vec;
use sha2::{Digest, Sha256};

use crate::{
    CD_LEAD_OUT_LIMIT, CdIndex, CdLayout, CdMedia, CdRawStatus, CdSector, CdSession, CdTrack,
    CdTrackExtent, Density, DensityArea, DensityMap, Frame, FrameSource, GD_LEAD_OUT_LIMIT,
    HIGH_DENSITY_START_FAD, MediaKind, open_chd, open_gdi,
};

fn extent(start: u32, index_one: u32, end: u32) -> CdTrackExtent {
    CdTrackExtent {
        start,
        stored_start: start,
        index_one,
        program_end: end,
        raw_program_end: end,
        end,
        indices: vec![
            CdIndex {
                number: 0,
                absolute: start,
            },
            CdIndex {
                number: 1,
                absolute: index_one,
            },
        ]
        .into_boxed_slice(),
        stored_pregap: CdRawStatus::Synthesized,
        virtual_pregap: CdRawStatus::Synthesized,
    }
}

fn ordinary(lead_out: u32) -> Result<CdLayout, &'static str> {
    CdLayout::new(
        vec![CdSession {
            first_track: 1,
            last_track: 1,
            start: 0,
            lead_out,
        }]
        .into_boxed_slice(),
        vec![extent(0, 150, lead_out)].into_boxed_slice(),
    )
}

fn gdrom(lead_out: u32) -> Result<CdLayout, &'static str> {
    let density = DensityMap::new(
        vec![
            DensityArea {
                start: 0,
                end: 200,
                density: Density::Single,
            },
            DensityArea {
                start: 45_000,
                end: lead_out,
                density: Density::High,
            },
        ]
        .into_boxed_slice(),
    )
    .expect("areas");
    CdLayout::with_density(
        vec![
            CdSession {
                first_track: 1,
                last_track: 1,
                start: 0,
                lead_out: 200,
            },
            CdSession {
                first_track: 2,
                last_track: 2,
                start: 45_000,
                lead_out,
            },
        ]
        .into_boxed_slice(),
        vec![
            extent(0, 150, 200),
            extent(45_000, HIGH_DENSITY_START_FAD, lead_out),
        ]
        .into_boxed_slice(),
        density,
    )
}

#[test]
fn ordinary_lead_out_edges() {
    assert!(ordinary(CD_LEAD_OUT_LIMIT - 1).is_ok());
    assert!(ordinary(CD_LEAD_OUT_LIMIT).is_err());
}

#[test]
fn high_density_lead_out_edges() {
    assert!(gdrom(GD_LEAD_OUT_LIMIT).is_ok());
    assert!(gdrom(GD_LEAD_OUT_LIMIT + 1).is_err());
}

#[test]
fn layout_without_density_keeps_identity_bytes() {
    let layout = ordinary(200).expect("ordinary");
    assert!(layout.density().is_none());
    assert_eq!(layout.media_kind(), MediaKind::Cd);
    let bytes = layout.identity_bytes();
    assert_eq!(bytes, pinned_ordinary_layout_identity());
    assert!(!bytes.windows(4).any(|w| w == b"DENS"));

    let sector = CdSector {
        raw: [0x11; 2352],
        subcode: [0x22; 96],
    };
    let media = CdMedia::new(
        vec![CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]
        .into_boxed_slice(),
        151,
    )
    .expect("timeline")
    .with_sectors(vec![sector; 151].into_boxed_slice())
    .expect("sectors");
    let mut hash = Sha256::new();
    for _ in 0..151 {
        hash.update([0x11; 2352]);
        hash.update([0x22; 96]);
    }
    let pinned: [u8; 32] = hash.finalize().into();
    assert_eq!(media.media_digest(), pinned);
    assert_eq!(media.identity(), pinned);
}

fn pinned_ordinary_layout_identity() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"TOP-CD-LAYOUT\0");
    for value in [1u32, 1, 1] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&[1, 1]);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&200u32.to_le_bytes());
    for value in [0u32, 0, 150, 200, 200, 200] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&[1, 1]);
    out.extend_from_slice(&2u32.to_le_bytes());
    out.push(0);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.push(1);
    out.extend_from_slice(&150u32.to_le_bytes());
    out
}

fn raw_sector(tag: u8) -> Vec<u8> {
    vec![tag; 2352]
}

fn cooked_sector(tag: u8) -> Vec<u8> {
    vec![tag; 2048]
}

fn audio_le(tag: u8) -> Vec<u8> {
    let mut raw = vec![0u8; 2352];
    for (i, pair) in raw.chunks_exact_mut(2).enumerate() {
        pair[0] = tag;
        pair[1] = u8::try_from(i % 251).unwrap_or(0);
    }
    raw
}

struct DiscFiles {
    t1: Vec<u8>,
    t2: Vec<u8>,
    t3: Vec<u8>,
}

fn sample_files() -> DiscFiles {
    let mut t1 = Vec::new();
    let mut t2 = Vec::new();
    let mut t3 = Vec::new();
    for i in 0..4 {
        t1.extend(raw_sector(0xA0 + i));
        t2.extend(audio_le(0xB0 + i));
        t3.extend(cooked_sector(0xC0 + i));
    }
    DiscFiles { t1, t2, t3 }
}

fn gdi_list() -> Vec<u8> {
    b"3\n\
1 0 4 2352 track01.bin 0\n\
2 4 0 2352 \"track 02.raw\" 0\n\
3 45000 4 2048 track03.bin 0\n"
        .to_vec()
}

fn open_sample_gdi() -> CdMedia {
    let files = sample_files();
    open_gdi(&gdi_list(), |name| match name {
        "track01.bin" => Some(files.t1.clone()),
        "track 02.raw" => Some(files.t2.clone()),
        "track03.bin" => Some(files.t3.clone()),
        _ => None,
    })
    .expect("gdi")
}

fn push_be_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn push_be_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn chgd(track: u32, kind: &str, frames: u32, pad: u32, pregap: u32, pgtype: &str) -> Vec<u8> {
    alloc::format!(
        "TRACK:{track} TYPE:{kind} SUBTYPE:NONE FRAMES:{frames} PAD:{pad} PREGAP:{pregap} PGTYPE:{pgtype} PGSUB:NONE POSTGAP:0"
    )
    .into_bytes()
}

fn sample_units() -> Vec<Option<[u8; 2448]>> {
    let files = sample_files();
    let mut units = Vec::new();
    for chunk in files.t1.chunks_exact(2352) {
        let mut unit = [0u8; 2448];
        unit[..2352].copy_from_slice(chunk);
        units.push(Some(unit));
    }
    for chunk in files.t2.chunks_exact(2352) {
        let mut le = [0u8; 2352];
        le.copy_from_slice(chunk);
        for pair in le.chunks_exact_mut(2) {
            pair.swap(0, 1);
        }
        let mut unit = [0u8; 2448];
        unit[..2352].copy_from_slice(&le);
        units.push(Some(unit));
    }
    units.extend((0..44_992).map(|_| None));
    for chunk in files.t3.chunks_exact(2048) {
        let mut unit = [0u8; 2448];
        unit[..2048].copy_from_slice(chunk);
        units.push(Some(unit));
    }
    units
}

fn build_chd() -> Vec<u8> {
    write_chd(
        &sample_units(),
        &[
            chgd(1, "MODE1_RAW", 4, 0, 0, "MODE1"),
            chgd(2, "AUDIO", 44_996, 44_992, 0, "MODE1"),
            chgd(3, "MODE1", 4, 0, 0, "MODE1"),
        ],
        *b"CHGD",
    )
}

fn write_chd(units: &[Option<[u8; 2448]>], tracks: &[Vec<u8>], tag: [u8; 4]) -> Vec<u8> {
    let hunk_bytes = 2448u32;
    let logical = (units.len() as u64) * 2448;
    let header_len = 124u64;
    let map_end = 124 + units.len() * 4;
    let data_off = u64::try_from(map_end.div_ceil(2448) * 2448).unwrap();
    let stored = units.iter().filter(|unit| unit.is_some()).count() as u64;
    let meta_off = data_off + stored * 2448;

    let mut out = vec![0u8; 124];
    out[..8].copy_from_slice(b"MComprHD");
    out[8..12].copy_from_slice(&124u32.to_be_bytes());
    out[12..16].copy_from_slice(&5u32.to_be_bytes());
    out[32..40].copy_from_slice(&logical.to_be_bytes());
    out[40..48].copy_from_slice(&header_len.to_be_bytes());
    out[48..56].copy_from_slice(&meta_off.to_be_bytes());
    out[56..60].copy_from_slice(&hunk_bytes.to_be_bytes());
    out[60..64].copy_from_slice(&2448u32.to_be_bytes());

    let mut next_hunk = data_off / 2448;
    for unit in units {
        if unit.is_some() {
            push_be_u32(&mut out, u32::try_from(next_hunk).unwrap());
            next_hunk += 1;
        } else {
            push_be_u32(&mut out, 0);
        }
    }
    out.resize(usize::try_from(data_off).unwrap(), 0);
    for unit in units.iter().flatten() {
        out.extend_from_slice(unit);
    }
    for (i, payload) in tracks.iter().enumerate() {
        let mut at = meta_off;
        for prev in &tracks[..i] {
            at += 16 + prev.len() as u64;
        }
        let following = if i + 1 == tracks.len() {
            0
        } else {
            at + 16 + payload.len() as u64
        };
        out.extend_from_slice(&tag);
        out.push(0);
        let len = u32::try_from(payload.len()).unwrap();
        out.push(u8::try_from((len >> 16) & 0xff).unwrap());
        out.push(u8::try_from((len >> 8) & 0xff).unwrap());
        out.push(u8::try_from(len & 0xff).unwrap());
        push_be_u64(&mut out, following);
        out.extend_from_slice(payload);
    }
    out
}

fn read_raw(media: &CdMedia, frame: u32) -> [u8; 2352] {
    let mut out = Frame::default();
    media.read_normalized(frame, &mut out).expect("frame");
    out.raw
}

#[test]
fn gdi_and_chd_agree_on_layout_and_sectors() {
    let gdi = open_sample_gdi();
    let chd = open_chd(&build_chd()).expect("chd");
    let gdi_layout = gdi.layout().expect("gdi layout");
    let chd_layout = chd.layout().expect("chd layout");
    assert_eq!(gdi_layout.as_ref(), chd_layout.as_ref());
    assert_eq!(gdi.media_kind(), MediaKind::GdRom);
    assert_eq!(gdi_layout.high_density_start_track(), Some(3));
    let low = gdi_layout.area_toc(Density::Single).expect("low");
    let high = gdi_layout.area_toc(Density::High).expect("high");
    assert_eq!((low.first_track, low.last_track), (1, 2));
    assert_eq!((high.first_track, high.last_track), (3, 3));
    assert_eq!(high.lead_out, gdi.lead_out());

    for frame in [0, 150, 153, 154, 157, HIGH_DENSITY_START_FAD, 45_153] {
        assert_eq!(
            read_raw(&gdi, frame),
            read_raw(&chd, frame),
            "frame {frame}"
        );
    }
    assert_eq!(read_raw(&gdi, 150), [0xA0; 2352]);
    let cooked = read_raw(&gdi, HIGH_DENSITY_START_FAD);
    assert_eq!(
        &cooked[..12],
        &[
            0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00,
        ]
    );
    assert_eq!(cooked[15], 1);
    assert_eq!(cooked[16], 0xC0);

    let mut gap = Frame::default();
    assert!(gdi.read_normalized(1_000, &mut gap).is_err());
    assert!(gdi.sector(1_000).is_none());
}

#[test]
fn compressed_chd_is_refused() {
    let mut bytes = build_chd();
    bytes[16] = 1;
    assert_eq!(open_chd(&bytes).err(), Some(crate::ImportError::Compressed));
}

#[test]
fn chd_pad_is_part_of_frames() {
    let chd = open_chd(&build_chd()).expect("chd");
    let layout = chd.layout().expect("layout");
    assert_eq!(layout.high_density_start_track(), Some(3));
    assert_eq!(
        layout.track(3).expect("track 3").index_one,
        HIGH_DENSITY_START_FAD
    );
}

#[test]
fn chd_virtual_pregap_moves_index_one() {
    let mut units = sample_units();
    units.extend((0..4).map(|_| {
        let mut unit = [0u8; 2448];
        unit[..2048].copy_from_slice(&[0xD0; 2048]);
        Some(unit)
    }));
    let bytes = write_chd(
        &units,
        &[
            chgd(1, "MODE1_RAW", 4, 0, 0, "MODE1"),
            chgd(2, "AUDIO", 44_996, 44_992, 0, "MODE1"),
            chgd(3, "MODE1", 4, 0, 150, "MODE1"),
            chgd(4, "MODE1", 4, 0, 0, "MODE1"),
        ],
        *b"CHGD",
    );
    let chd = open_chd(&bytes).expect("chd");
    let track = chd.layout().expect("layout").track(3).expect("track 3");
    assert_eq!(track.index_one, HIGH_DENSITY_START_FAD + 150);
}

#[test]
fn gdi_same_area_gap_over_150_is_kept() {
    let files = sample_files();
    let mut t4 = Vec::new();
    for _ in 0..4 {
        t4.extend(cooked_sector(0xD1));
    }
    let list = b"4\n\
1 0 4 2352 track01.bin 0\n\
2 4 0 2352 track02.raw 0\n\
3 45000 4 2048 track03.bin 0\n\
4 45204 4 2048 track04.bin 0\n";
    let gdi = open_gdi(list, |name| match name {
        "track01.bin" => Some(files.t1.clone()),
        "track02.raw" => Some(files.t2.clone()),
        "track03.bin" => Some(files.t3.clone()),
        "track04.bin" => Some(t4.clone()),
        _ => None,
    })
    .expect("gdi");
    let track = gdi.layout().expect("layout").track(4).expect("track 4");
    assert_eq!(track.start, 45_154);
    assert_eq!(track.index_one, 45_354);
}

#[test]
fn legacy_chgt_is_refused() {
    let bytes = write_chd(
        &sample_units(),
        &[
            chgd(1, "MODE1_RAW", 4, 0, 0, "MODE1"),
            chgd(2, "AUDIO", 44_996, 44_992, 0, "MODE1"),
            chgd(3, "MODE1", 4, 0, 0, "MODE1"),
        ],
        *b"CHGT",
    );
    assert_eq!(open_chd(&bytes).err(), Some(crate::ImportError::Format));
}
