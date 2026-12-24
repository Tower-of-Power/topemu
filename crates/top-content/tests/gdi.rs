// SPDX-License-Identifier: MPL-2.0
//! Host import and family resolution for synthetic GD-ROM images.

use std::fs;
use std::path::Path;

use top_content::{
    DiscCandidates, DiscFamily, DiscIdentification, ErrorKind, ImportOptions, StreamOptions,
    identify_disc, probe_disc_file, stream_disc,
};
use top_disc::{Density, Frame, MediaKind, open_gdi};

const LIST: &[u8] =
    b"3\n1 0 4 2048 \"Low track.bin\" 4\n2 1 0 2352 audio.raw 0\n3 45000 4 2048 high.bin 0\n";

fn write_tracks(dir: &Path) {
    let mut low = [0; 2052];
    low[..4].copy_from_slice(b"skip");
    let mut high = [0; 2048];
    high[..16].copy_from_slice(b"SEGA SEGAKATANA ");
    fs::write(dir.join("LOW TRACK.BIN"), low).unwrap();
    fs::write(dir.join("audio.raw"), [71; 2352]).unwrap();
    fs::write(dir.join("high.bin"), high).unwrap();
}

#[test]
fn disk_gdi_matches_in_memory_layout_and_resolves_dreamcast() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disc.GDI");
    fs::write(&path, LIST).unwrap();
    write_tracks(dir.path());

    let options = ImportOptions::new();
    let stream = stream_disc(&path, &options, &StreamOptions::default()).unwrap();
    let scan = probe_disc_file(&path, &options).unwrap();
    assert_eq!(
        scan.evidence.identification,
        DiscIdentification::Identified(DiscFamily::Dreamcast)
    );
    assert_eq!(scan.evidence, identify_disc(Some(&stream)).unwrap());
    assert_eq!(scan.fingerprint, Some(stream.fingerprint()));
    assert_eq!(scan.disc.unwrap().fingerprint(), stream.fingerprint());
    assert_eq!(scan.members.len(), 3);
    assert!(scan.members[0].ends_with("LOW TRACK.BIN"));
    assert_eq!(stream.toc().media_kind(), MediaKind::GdRom);
    assert!(stream.toc().sectors().is_empty());

    let resident = open_gdi(LIST, |name| {
        let name = if name == "Low track.bin" {
            "LOW TRACK.BIN"
        } else {
            name
        };
        fs::read(dir.path().join(name)).ok()
    })
    .unwrap();
    assert_eq!(stream.toc().layout(), resident.layout());
    assert_eq!(stream.toc().media_digest(), resident.media_digest());
    let layout = stream.toc().layout().unwrap();
    assert_eq!(layout.area_toc(Density::High).unwrap().first_track, 3);
    let mut frame = Frame::default();
    assert!(stream.toc().read_normalized(152, &mut frame).is_err());
    for at in [0, 150, 151, 45_000, 45_150] {
        stream.toc().read_normalized(at, &mut frame).unwrap();
        let expected = resident.sector(at).unwrap();
        assert_eq!(frame.raw, expected.raw);
        assert_eq!(frame.subcode, expected.subcode);
    }

    let mut low = [0; 2052];
    low[4..20].copy_from_slice(b"SEGA SEGASATURN ");
    fs::write(dir.path().join("LOW TRACK.BIN"), low).unwrap();
    let collision = probe_disc_file(&path, &options).unwrap();
    assert_eq!(
        collision.evidence.identification,
        DiscIdentification::Ambiguous {
            candidates: DiscCandidates::pair(DiscFamily::Saturn, DiscFamily::Dreamcast),
        }
    );
    assert_ne!(collision.fingerprint, scan.fingerprint);
}

#[test]
fn gdi_requires_an_admitted_member_and_boot_sector() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disc.gdi");
    fs::write(&path, LIST).unwrap();
    let options = ImportOptions::new();
    assert_eq!(
        probe_disc_file(&path, &options).err().unwrap().kind(),
        ErrorKind::MissingMember
    );
    fs::write(&path, b"1\n1 0 4 2048 ../track.bin 0\n").unwrap();
    assert_eq!(
        probe_disc_file(&path, &options).err().unwrap().kind(),
        ErrorKind::UnsafePath
    );

    fs::write(&path, LIST).unwrap();
    write_tracks(dir.path());
    let mut low = [0; 2052];
    low[4..20].copy_from_slice(b"SEGA SEGAKATANA ");
    fs::write(dir.path().join("LOW TRACK.BIN"), low).unwrap();
    fs::write(dir.path().join("high.bin"), [0; 2048]).unwrap();
    assert_eq!(
        probe_disc_file(&path, &options)
            .unwrap()
            .evidence
            .identification,
        DiscIdentification::Unidentified
    );
}
