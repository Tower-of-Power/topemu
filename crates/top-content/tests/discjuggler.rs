// SPDX-License-Identifier: MPL-2.0
//! `DiscJuggler` version and boot-layout samples assembled from synthetic sectors.

use std::fs;

use top_content::{
    DiscFamily, DiscIdentification, ErrorKind, ImportOptions, StreamOptions, identify_disc,
    probe_disc_file, stream_disc,
};
use top_disc::{CdRawStatus, Frame, MediaKind};

const V2: u32 = 0x8000_0004;
const V3: u32 = 0x8000_0005;
const V35: u32 = 0x8000_0006;

fn track(dir: &mut Vec<u8>, version: u32, start: u32, mode: u32, pregap: u32, size: u32) {
    let extensions = version == V35;
    dir.extend_from_slice(&u32::from(extensions).to_le_bytes());
    if extensions {
        dir.extend([0; 8]);
    }
    let marker = [0, 0, 1, 0, 0, 0, 255, 255, 255, 255];
    dir.extend(marker);
    dir.extend(marker);
    dir.extend([0, 0, 0, 0, 1, b'X']); // One byte in the embedded name.
    dir.extend([0; 19]);
    dir.extend_from_slice(&(if extensions { 0x8000_0000u32 } else { 0 }).to_le_bytes());
    if extensions {
        dir.extend([0; 8]);
    }
    dir.extend([0; 2]);
    dir.extend_from_slice(&pregap.to_le_bytes());
    dir.extend_from_slice(&1u32.to_le_bytes()); // Program frames.
    dir.extend([0; 6]);
    dir.extend_from_slice(&mode.to_le_bytes());
    dir.extend([0; 12]);
    dir.extend_from_slice(&start.to_le_bytes());
    dir.extend_from_slice(&(pregap + 1).to_le_bytes());
    dir.extend([0; 16]);
    dir.extend_from_slice(&size.to_le_bytes());
    dir.extend([0; 29]);
    if version != V2 {
        dir.extend([0; 5]);
        dir.extend_from_slice(&(if extensions { u32::MAX } else { 0 }).to_le_bytes());
        if extensions {
            dir.extend([0; 78]);
        }
    }
}

fn sample(version: u32, boot: bool) -> Vec<u8> {
    let mut image = vec![0; 151 * 2448];
    let audio = 150 * 2448;
    image[audio..audio + 4].copy_from_slice(&[0x34, 0x12, 0xcd, 0xab]);
    image[audio + 2352..audio + 2448].fill(0x20);
    let mut data = [0; 2336];
    if boot {
        data[8..24].copy_from_slice(b"SEGA SEGAKATANA ");
    }
    image.extend(data);
    image.extend(data);
    let directory = u32::try_from(image.len()).unwrap();

    image.extend_from_slice(&2u16.to_le_bytes());
    let trailer = if version == V2 { 12 } else { 13 };
    image.extend_from_slice(&1u16.to_le_bytes());
    track(&mut image, version, 0, 0, 150, 4);
    image.resize(image.len() + trailer, 0);
    image.extend_from_slice(&1u16.to_le_bytes());
    track(&mut image, version, 600, 2, 1, 1);
    image.resize(image.len() + trailer, 0);
    let offset = if version == V35 {
        u32::try_from(image.len()).unwrap() + 8 - directory
    } else {
        directory
    };
    image.extend_from_slice(&version.to_le_bytes());
    image.extend_from_slice(&offset.to_le_bytes());
    image
}

#[test]
fn cdi_versions_use_the_last_session_and_preserve_raw_subcode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disc.CDI");
    let options = ImportOptions::new();
    let mut previous = None;
    for version in [V2, V3, V35] {
        fs::write(&path, sample(version, true)).unwrap();
        let scan = probe_disc_file(&path, &options).unwrap();
        let disc = stream_disc(&path, &options, &StreamOptions::default()).unwrap();
        assert_eq!(scan.fingerprint, Some(disc.fingerprint()));
        assert_eq!(scan.evidence, identify_disc(Some(&disc)).unwrap());
        assert_eq!(
            scan.evidence.identification,
            DiscIdentification::Identified(DiscFamily::Dreamcast)
        );
        if let Some(previous) = previous {
            assert_eq!(disc.fingerprint(), previous);
        }
        previous = Some(disc.fingerprint());

        assert_eq!(disc.toc().media_kind(), MediaKind::Cd);
        let layout = disc.toc().layout().unwrap();
        let session = layout.session(2).unwrap();
        assert_eq!((session.start, session.lead_out), (600, 602));
        assert_eq!(layout.track(2).unwrap().index_one, 601);
        let mut frame = Frame::default();
        assert_eq!(
            disc.toc().read_raw(150, &mut frame).unwrap(),
            CdRawStatus::Stored
        );
        assert_eq!(frame.raw[..4], [0x34, 0x12, 0xcd, 0xab]);
        assert_eq!(frame.subcode, [0x20; 96]);
        disc.toc().read_normalized(601, &mut frame).unwrap();
        assert_eq!(frame.raw[15], 2);
        assert_eq!(&frame.raw[24..40], b"SEGA SEGAKATANA ");
    }
}

#[test]
fn cdi_requires_a_valid_directory_and_dreamcast_boot_id() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disc.cdi");
    let options = ImportOptions::new();
    let mut image = sample(V35, false);
    fs::write(&path, &image).unwrap();
    assert_eq!(
        probe_disc_file(&path, &options)
            .unwrap()
            .evidence
            .identification,
        DiscIdentification::Unidentified
    );
    let footer_offset = image.len() - 4;
    image[footer_offset..].copy_from_slice(&u32::MAX.to_le_bytes());
    fs::write(&path, image).unwrap();
    assert_eq!(
        probe_disc_file(&path, &options).err().unwrap().kind(),
        ErrorKind::UnsupportedFormat
    );
}
