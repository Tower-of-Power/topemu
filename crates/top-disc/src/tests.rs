// SPDX-License-Identifier: MPL-2.0
//! Tests of Mode 2 sectors, the Q channel, sidecars, lead-in and disc sets.
//! The sector vectors come from `tools/disc_mode2_vectors.py`.

use alloc::{boxed::Box, vec, vec::Vec};
use sha2::{Digest, Sha256};

use crate::mode2::{self, EdcCheck, Form, Repair, SECTOR_BYTES, SectorFormat, Subheader};
use crate::subchannel::{
    QContent, SYMBOLS, Sidecar, SidecarError, SidecarKind, SubQ, bcd_frames, check_code,
};
use crate::vectors;
use crate::{
    CdMedia, CdSector, CdTrack, Density, DensityArea, DensityMap, DiscSet, DiscType, LeadIn, Lid,
    LidAction, LidError,
};

type Raw = [u8; SECTOR_BYTES];

fn sector(header: [u8; 4], subheader: [u8; 4]) -> Raw {
    let mut raw = [0; SECTOR_BYTES];
    raw[..12].copy_from_slice(&mode2::SYNC);
    raw[12..16].copy_from_slice(&header);
    raw[16..20].copy_from_slice(&subheader);
    raw[20..24].copy_from_slice(&subheader);
    let mut x = 1u16;
    for byte in &mut raw[24..] {
        x = x.wrapping_mul(25173).wrapping_add(13849);
        *byte = x.to_be_bytes()[0];
    }
    raw
}

fn form1() -> Raw {
    let mut raw = sector([0x00, 0x02, 0x16, 2], [1, 5, 0x08, 0]);
    mode2::seal_form1(&mut raw);
    raw
}

fn sha256(raw: &Raw) -> [u8; 32] {
    Sha256::digest(raw).into()
}

#[test]
fn codes_and_scrambler_match_the_vectors() {
    let mut one = form1();
    assert_eq!(one[2072..2076], vectors::FORM1_EDC);
    assert_eq!(sha256(&one), vectors::FORM1_SHA256);
    mode2::scramble(&mut one);
    assert_eq!(sha256(&one), vectors::SCRAMBLED_SHA256);
    mode2::scramble(&mut one);
    assert_eq!(one, form1());
    // The start of the sequence as published by psx-spx.
    let mut zero = [0; SECTOR_BYTES];
    mode2::scramble(&mut zero);
    assert_eq!(zero[..12], [0; 12]);
    assert_eq!(
        zero[12..20],
        [0x01, 0x80, 0x00, 0x60, 0x00, 0x28, 0x00, 0x1e]
    );

    let mut two = sector([0x12, 0x34, 0x56, 2], [1, 5, 0x64, 1]);
    mode2::seal_form2(&mut two);
    assert_eq!(two[2348..], vectors::FORM2_EDC);
}

#[test]
fn data_recorded_as_audio_needs_both_sync_and_the_expected_address() {
    let original = form1();
    for scrambled in [false, true] {
        for swapped in [false, true] {
            let mut stored = original;
            if scrambled {
                mode2::scramble(&mut stored);
            }
            if swapped {
                stored.chunks_exact_mut(2).for_each(<[u8]>::reverse);
            }
            let mut copy = stored;
            assert!(!mode2::recover_data(&mut copy, [0, 2, 0x17]));
            assert_eq!(copy, stored);
            assert!(mode2::recover_data(&mut copy, [0, 2, 0x16]));
            assert_eq!(copy, original);
        }
    }
    let mut samples = original;
    samples[3] = 0;
    let mut copy = samples;
    assert!(!mode2::recover_data(&mut copy, [0, 2, 0x16]));
    assert_eq!(copy, samples);
}

#[test]
fn format_comes_from_the_bytes() {
    let mut raw = form1();
    assert_eq!(mode2::format(&raw), SectorFormat::Mode2Form1);
    raw[18] |= mode2::SUBMODE_FORM2;
    assert_eq!(mode2::format(&raw), SectorFormat::Mode2Formless);
    raw[22] |= mode2::SUBMODE_FORM2;
    assert_eq!(mode2::format(&raw), SectorFormat::Mode2Form2);
    raw[15] = 1;
    assert_eq!(mode2::format(&raw), SectorFormat::Mode1);
    raw[15] = 0;
    assert_eq!(mode2::format(&raw), SectorFormat::Other(0));
    raw[0] = 1;
    assert_eq!(mode2::format(&raw), SectorFormat::NoSync);
}

#[test]
fn fields_have_their_places() {
    let raw = form1();
    let [first, second] = mode2::subheaders(&raw);
    assert_eq!(first, second);
    assert_eq!(first, Subheader::from_bytes([1, 5, 0x08, 0]));
    assert_eq!((first.to_bytes(), first.form()), ([1, 5, 8, 0], Form::One));
    assert_eq!(mode2::data(&raw, Form::One), &raw[24..2072]);
    assert_eq!(mode2::data(&raw, Form::Two), &raw[24..2348]);
    assert_eq!(mode2::formless_data(&raw).len(), mode2::FORMLESS_DATA_BYTES);
    let header = mode2::Header::of(&raw);
    assert_eq!((header.seconds, header.frames, header.mode), (2, 0x16, 2));
}

#[test]
fn form_two_code_is_optional() {
    let mut raw = sector([0, 2, 0, 2], [1, 5, 0x64, 1]);
    assert_eq!(mode2::check_edc(&raw, Form::Two), EdcCheck::Mismatch);
    raw[2348..].fill(0);
    assert_eq!(mode2::check_edc(&raw, Form::Two), EdcCheck::NotRecorded);
    mode2::seal_form2(&mut raw);
    assert_eq!(mode2::check_edc(&raw, Form::Two), EdcCheck::Match);
    let mut one = form1();
    one[2072..2076].fill(0);
    assert_eq!(mode2::check_edc(&one, Form::One), EdcCheck::Mismatch);
}

/// Damage in the parity alone does not touch the data.
#[test]
fn damaged_parity_is_not_repaired() {
    let mut raw = form1();
    raw[2300] ^= 1;
    let damaged = raw;
    assert_eq!(mode2::correct_form1(&mut raw), Repair::Intact);
    assert_eq!(raw, damaged);
}

/// A burst crosses many code words and leaves one error in each.
#[test]
fn a_burst_is_corrected_and_the_header_kept() {
    let good = form1();
    let mut raw = good;
    assert_eq!(mode2::correct_form1(&mut raw), Repair::Intact);
    for byte in &mut raw[700..786] {
        *byte ^= 0x5a;
    }
    raw[13] = 0x59;
    assert_eq!(mode2::correct_form1(&mut raw), Repair::Corrected);
    assert_eq!(raw[13], 0x59);
    assert_eq!(raw[16..2076], good[16..2076]);
}

#[test]
fn every_single_byte_error_is_corrected() {
    let good = form1();
    for at in 16..2076 {
        let mut raw = good;
        raw[at] ^= 0x81;
        assert_eq!(mode2::correct_form1(&mut raw), Repair::Corrected, "{at}");
        assert_eq!(raw[16..2076], good[16..2076], "{at}");
    }
}

#[test]
fn a_hopeless_sector_is_left_alone() {
    let mut raw = form1();
    for (i, byte) in raw[24..2072].iter_mut().enumerate() {
        *byte ^= i.to_le_bytes()[0] | 1;
    }
    let damaged = raw;
    assert_eq!(mode2::correct_form1(&mut raw), Repair::Failed);
    assert_eq!(raw, damaged);
}

const POSITION: [u8; 10] = [0x41, 0x01, 0x01, 0x03, 0x06, 0x05, 0x00, 0x03, 0x08, 0x05];

#[test]
fn q_packs_beside_the_other_channels() {
    let q = SubQ::sealed(POSITION);
    assert!(q.is_valid());
    let mut symbols = [0xbf; SYMBOLS];
    q.pack(&mut symbols);
    assert_eq!(SubQ::unpack(&symbols), q);
    assert!(symbols.iter().all(|symbol| symbol | 0x40 == 0xff));
    assert_eq!((q.control(), q.mode()), (4, 1));
    assert_eq!(
        q.decode(),
        QContent::Position {
            track: 1,
            index: 1,
            relative: [3, 6, 5],
            absolute: [3, 8, 5],
        }
    );
    let toc = SubQ::sealed([0x41, 0, 0xa0, 0, 0, 0, 0, 1, 0x10, 0]);
    let QContent::Toc { point, value, .. } = toc.decode() else {
        panic!("not a table entry");
    };
    assert_eq!(
        (point, DiscType::from_byte(value[1])),
        (0xa0, DiscType::Cdi)
    );
    assert_eq!(SubQ([2; 12]).decode(), QContent::Other(2));
}

/// The published check value of this CRC for "123456789" is `$31C3`. With a
/// leading zero byte, which leaves a zero register alone, it fits in ten.
#[test]
fn check_code_matches_the_published_value() {
    assert_eq!(check_code(b"\x00123456789"), !0x31c3);
}

#[test]
fn bcd_addresses() {
    assert_eq!(bcd_frames([0x03, 0x08, 0x05]), Some((3 * 60 + 8) * 75 + 5));
    assert_eq!(bcd_frames([0x99, 0x59, 0x74]), Some(449_999));
    for bad in [[0x0a, 0, 0], [0, 0x60, 0], [0, 0, 0x75], [0xa0, 0, 0]] {
        assert_eq!(bcd_frames(bad), None);
    }
}

fn subcode() -> [u8; SYMBOLS] {
    let mut symbols = [0; SYMBOLS];
    SubQ::sealed(POSITION).pack(&mut symbols);
    symbols
}

#[test]
fn sbi_entries_change_q_and_break_its_code() {
    let mut file = Vec::from(*b"SBI\0");
    file.extend([0x09, 0x20, 0x45, 3, 0x07, 0x08, 0x25]);
    file.extend([0x03, 0x08, 0x05, 1]);
    file.extend([0x41, 0x01, 0x01, 0x07, 0x06, 0x05, 0x00, 0x23, 0x08, 0x05]);
    file.extend([0x09, 0x20, 0x44, 2, 0x01, 0x02, 0x03]);
    let sidecar = Sidecar::parse_sbi(&file).expect("valid file");
    let frames: Vec<u32> = sidecar.frames().collect();
    assert_eq!(frames, [14_105, 42_044, 42_045]);
    assert!(!sidecar.kind().has_check_code());

    let changed = |frame| {
        let mut symbols = subcode();
        let mark = sidecar.apply(frame, &mut symbols);
        assert_eq!(mark, Some(SidecarKind::Sbi));
        let q = SubQ::unpack(&symbols);
        assert!(!q.is_valid());
        q.content()
    };
    assert_eq!(changed(14_105), [0x41, 1, 1, 7, 6, 5, 0, 0x23, 8, 5]);
    assert_eq!(changed(42_044), [0x41, 1, 1, 1, 2, 3, 0, 3, 8, 5]);
    assert_eq!(changed(42_045), [0x41, 1, 1, 3, 6, 5, 0, 7, 8, 0x25]);

    let mut symbols = subcode();
    assert_eq!(sidecar.apply(14_106, &mut symbols), None);
    assert_eq!(symbols, subcode());
}

#[test]
fn lsd_entries_are_used_unchanged() {
    let q = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let mut file = vec![0x03, 0x08, 0x05];
    file.extend(q);
    let sidecar = Sidecar::parse_lsd(&file).expect("valid file");
    let mut symbols = [0x80; SYMBOLS];
    assert_eq!(sidecar.apply(14_105, &mut symbols), Some(SidecarKind::Lsd));
    assert_eq!(SubQ::unpack(&symbols), SubQ(q));
    assert!(symbols.iter().all(|symbol| symbol & 0xbf == 0x80));
    assert!(sidecar.kind().has_check_code());
}

#[test]
fn damaged_sidecars_are_refused() {
    let sbi = |entry: &[u8]| {
        let mut file = Vec::from(*b"SBI\0");
        file.extend([0x00, 0x02, 0x00, 2, 0, 0, 0]);
        file.extend(entry);
        Sidecar::parse_sbi(&file).err()
    };
    assert_eq!(sbi(&[]), None);
    assert_eq!(sbi(&[0]), Some(SidecarError::Truncated { entry: 1 }));
    assert_eq!(
        sbi(&[0, 2, 1, 1, 0]),
        Some(SidecarError::Truncated { entry: 1 })
    );
    assert_eq!(
        sbi(&[0, 0x6a, 0, 2, 0, 0, 0]),
        Some(SidecarError::Address { entry: 1 })
    );
    assert_eq!(
        sbi(&[0, 2, 1, 4]),
        Some(SidecarError::Format {
            entry: 1,
            format: 4
        })
    );
    assert_eq!(
        sbi(&[0, 2, 0, 3, 0, 0, 0]),
        Some(SidecarError::Duplicate { frame: 150 })
    );
    assert_eq!(Sidecar::parse_sbi(b"SBI"), Err(SidecarError::Header));
    assert_eq!(
        Sidecar::parse_lsd(&[0; 14]),
        Err(SidecarError::Truncated { entry: 0 })
    );
}

fn media() -> CdMedia {
    let track = CdTrack {
        start: 0,
        index_one: 150,
        data: true,
    };
    CdMedia::new(Box::new([track]), 151).expect("valid timeline")
}

#[test]
fn lead_in_is_kept_and_outside_the_digest() {
    let plain = media();
    assert_eq!(plain.lead_in(), LeadIn::default());
    let lead_in = LeadIn {
        disc_type: Some(DiscType::Xa),
        wobble: Some(*b"TEST"),
    };
    let marked = media().with_lead_in(lead_in);
    assert_eq!(marked.lead_in(), lead_in);
    assert_eq!(marked.media_digest(), plain.media_digest());
    for value in 0..=u8::MAX {
        assert_eq!(DiscType::from_byte(value).to_byte(), value);
    }
}

#[test]
fn control_bits_fit_the_tracks_and_stay_outside_the_digest() {
    let disc = || {
        let tracks = [(0, 150, true), (152, 152, false)];
        let tracks = tracks.map(|(start, index_one, data)| CdTrack {
            start,
            index_one,
            data,
        });
        let sector = CdSector {
            raw: [0x5a; SECTOR_BYTES],
            subcode: [0; SYMBOLS],
        };
        let disc = CdMedia::new(Box::new(tracks), 154).expect("valid timeline");
        disc.with_sectors(vec![sector; 154].into_boxed_slice())
            .expect("a sector for each frame")
    };
    let plain = disc();
    let controls = |disc: &CdMedia| [0, 1, 2].map(|index| disc.control(index));
    assert_eq!(controls(&plain), [Some(4), Some(0), None]);
    let marked = disc().with_controls(Box::new([6, 11])).expect("they fit");
    assert_eq!(controls(&marked), [Some(6), Some(11), None]);
    assert_eq!(marked.media_digest(), plain.media_digest());
    assert_eq!(marked.fingerprint(), plain.fingerprint());
    // The wrong number of tracks, the wrong kind, and more than four bits.
    let wrong: [&[u8]; 6] = [&[], &[4], &[4, 0, 0], &[0, 0], &[4, 4], &[4, 16]];
    for bits in wrong {
        assert!(disc().with_controls(bits.into()).is_none(), "{bits:?}");
    }
}

#[test]
fn density_areas_are_ordered() {
    let area = |start, end, density| DensityArea {
        start,
        end,
        density,
    };
    let (inner, outer) = (area(0, 100, Density::Single), area(200, 900, Density::High));
    let map = DensityMap::new(Box::new([inner, outer])).expect("ordered");
    assert_eq!(map.areas().len(), 2);
    assert_eq!(map.area_at(99), Some(inner));
    assert_eq!((map.area_at(100), map.area_at(199)), (None, None));
    assert_eq!(map.area_at(200), Some(outer));
    assert_eq!(map.area_at(900), None);
    let next = area(100, 200, Density::High);
    let touching = DensityMap::new(Box::new([inner, next])).expect("no overlap");
    assert_eq!(touching.area_at(100), Some(next));
    for bad in [
        vec![],
        vec![outer, inner],
        vec![area(5, 5, Density::High)],
        vec![inner, area(99, 200, Density::High)],
    ] {
        assert_eq!(DensityMap::new(bad.into_boxed_slice()), None);
    }
}

#[test]
fn the_default_set_has_no_disc() {
    let set = DiscSet::default();
    assert!(set.discs().is_empty());
    assert!(set.disc(0).is_none());
}

#[test]
fn discs_change_only_under_an_open_lid() {
    assert!(DiscSet::new(Box::new([])).is_none());
    assert!(DiscSet::new(vec![media(); 256].into_boxed_slice()).is_none());
    let set = DiscSet::new(vec![media(); 2].into_boxed_slice()).expect("two discs");
    let mut lid = Lid::from_parts(&set, false, Some(0)).expect("saved state");
    assert!(Lid::from_parts(&set, false, Some(2)).is_none());

    let insert = LidAction::Insert(1);
    assert_eq!(lid.apply(&set, insert), Err(LidError::Closed));
    assert_eq!(lid.apply(&set, LidAction::Remove), Err(LidError::Closed));
    assert_eq!(lid.disc(), Some(0));
    assert_eq!(lid.apply(&set, LidAction::Open), Ok(()));
    let none = lid.apply(&set, LidAction::Insert(2));
    assert_eq!((none, lid.disc()), (Err(LidError::NoSuchDisc), Some(0)));
    assert_eq!(lid.apply(&set, insert), Ok(()));
    assert_eq!(lid.apply(&set, LidAction::Close), Ok(()));
    assert_eq!((lid.is_open(), lid.disc()), (false, Some(1)));
    assert_eq!((set.discs().len(), set.disc(2).is_none()), (2, true));
}
