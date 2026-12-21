// SPDX-License-Identifier: MPL-2.0
#[path = "../../../testroms/ngcd/boot_volume.rs"]
mod boot_volume;

use boot_volume::{BLOCK, IPL, PVD, boot_volume};
use top_content::{
    DiscCandidates, DiscFamily, DiscIdentification, ImportOptions, IsoDiagnostic, OperaDiagnostic,
    OperaIndex, OperaLabelProvenance, OperaSectorRole, StreamOptions, identify_disc, operafs,
    probe_disc_file, stream_disc,
};

fn write_be_u32(buf: &mut [u8], offset: usize, value: u32) {
    buf[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}

fn write_be_i32(buf: &mut [u8], offset: usize, value: i32) {
    buf[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}

fn write_opera_label(
    sector: &mut [u8; BLOCK],
    volume_blocks: u32,
    root_block_count: u32,
    root_avatars: &[u32],
) {
    sector.fill(0);
    sector[0x00] = operafs::LABEL_RECORD_TYPE;
    sector[0x01..0x06].copy_from_slice(&operafs::LABEL_SYNC);
    sector[0x06] = operafs::LABEL_VERSION;
    sector[0x07] = 0x01;
    sector[0x08..0x18].copy_from_slice(b"Synthetic 3DO   ");
    sector[0x28..0x32].copy_from_slice(b"TEST_3DO\0\0");
    write_be_u32(sector, 0x48, 0x003D_0001);
    write_be_u32(sector, 0x4C, operafs::VOLUME_BLOCK_BYTES);
    write_be_u32(sector, 0x50, volume_blocks);
    write_be_u32(sector, 0x54, 1);
    write_be_u32(sector, 0x58, root_block_count);
    write_be_u32(sector, 0x5C, operafs::VOLUME_BLOCK_BYTES);
    write_be_u32(
        sector,
        0x60,
        u32::try_from(root_avatars.len().saturating_sub(1)).unwrap(),
    );
    for (index, &avatar) in root_avatars.iter().enumerate() {
        write_be_u32(sector, 0x64 + index * 4, avatar);
    }
}

fn write_opera_root_with_file(
    sector: &mut [u8; BLOCK],
    file_block: u32,
    byte_length: u32,
    block_count: u32,
) {
    sector.fill(0);
    let offset = operafs::DIR_HEADER_BYTES;
    write_be_u32(
        sector,
        offset,
        operafs::FLAG_READ_ONLY | operafs::FLAG_LAST_IN_BLOCK | operafs::FLAG_LAST_IN_DIR,
    );
    write_be_u32(sector, offset + 0x04, 2);
    sector[offset + 0x08..offset + 0x0C].copy_from_slice(b"BOOT");
    write_be_u32(sector, offset + 0x0C, operafs::VOLUME_BLOCK_BYTES);
    write_be_u32(sector, offset + 0x10, byte_length);
    write_be_u32(sector, offset + 0x14, block_count);
    write_be_u32(sector, offset + 0x18, 1);
    write_be_u32(sector, offset + 0x1C, 0);
    sector[offset + 0x20..offset + 0x28].copy_from_slice(b"LaunchMe");
    write_be_u32(sector, offset + 0x40, 0);
    write_be_u32(sector, offset + 0x44, file_block);
    let first_unused =
        u32::try_from(offset + operafs::DIR_ENTRY_FIXED_BYTES + operafs::AVATAR_WORD_BYTES)
            .unwrap();
    write_be_i32(sector, 0x00, -1);
    write_be_i32(sector, 0x04, -1);
    write_be_u32(sector, 0x08, 0);
    write_be_u32(sector, 0x0C, first_unused);
    write_be_u32(
        sector,
        0x10,
        u32::try_from(operafs::DIR_HEADER_BYTES).unwrap(),
    );
}

fn synthetic_opera_volume(total_blocks: usize) -> Vec<[u8; BLOCK]> {
    let mut sectors = vec![[0u8; BLOCK]; total_blocks];
    write_opera_label(
        &mut sectors[0],
        u32::try_from(total_blocks).unwrap(),
        1,
        &[1],
    );
    write_opera_root_with_file(&mut sectors[1], 2, 1024, 1);
    sectors
}

#[test]
fn resolves_ipl_and_sega_evidence_from_admitted_track_one() {
    use DiscFamily::{NeoGeoCd, Sega, Tdo};
    use DiscIdentification::{Ambiguous, Identified, Unidentified};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.iso");
    let mut sectors = boot_volume();
    let probe = |sectors: &[[u8; BLOCK]]| {
        std::fs::write(&path, sectors.as_flattened()).unwrap();
        let disc = stream_disc(&path, &ImportOptions::new(), &StreamOptions::default()).unwrap();
        let admitted = identify_disc(Some(&disc)).unwrap();
        let listed = probe_disc_file(&path, &ImportOptions::new()).unwrap();
        assert_eq!(listed.evidence, admitted);
        admitted
    };
    let ngcd = probe(&sectors);
    assert_eq!(ngcd.identification, Identified(NeoGeoCd));
    assert!(ngcd.diagnostics.is_empty());
    assert!(!ngcd.opera.is_valid());
    assert!(ngcd.opera.diagnostics.is_empty());

    sectors[PVD][702..739].fill(b' ');
    let without_reference = probe(&sectors);
    assert_eq!(without_reference.identification, Identified(NeoGeoCd));
    assert_eq!(
        without_reference.diagnostics,
        [IsoDiagnostic::MissingVolumeReference("CPY.TXT")]
    );

    sectors[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    let dual = probe(&sectors);
    assert_eq!(
        dual.identification,
        Ambiguous {
            candidates: DiscCandidates::pair(Sega, NeoGeoCd),
        }
    );
    assert_eq!(dual.identification.select(None), None);
    for family in [Sega, NeoGeoCd, Tdo] {
        assert_eq!(dual.identification.select(Some(family)), Some(family));
    }

    sectors[IPL][..4].fill(b' ');
    let sega = probe(&sectors);
    assert_eq!(sega.identification, Identified(Sega));
    assert!(sega.diagnostics.contains(&IsoDiagnostic::InvalidIpl));
    assert_eq!(probe(&sectors[..3]).identification, Identified(Sega));

    sectors[0].fill(0);
    let short = probe(&sectors[..22]);
    assert_eq!(short.identification, Unidentified);
    assert_eq!(short.diagnostics, [IsoDiagnostic::InvalidVolume]);
    assert_eq!(probe(&sectors[..1]).identification, Unidentified);
}

#[test]
fn empty_and_audio_only_need_an_explicit_family() {
    let empty = identify_disc(None).unwrap();
    assert_eq!(empty.identification, DiscIdentification::Empty);
    assert_eq!(empty.identification.select(None), None);
    for family in [DiscFamily::Sega, DiscFamily::NeoGeoCd, DiscFamily::Tdo] {
        assert_eq!(empty.identification.select(Some(family)), Some(family));
    }

    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("audio.cue");
    std::fs::write(dir.path().join("audio.bin"), [0; 2352]).unwrap();
    std::fs::write(
        &cue,
        "FILE \"audio.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let disc = stream_disc(&cue, &ImportOptions::new(), &StreamOptions::default()).unwrap();
    let admitted = identify_disc(Some(&disc)).unwrap();
    let probe = probe_disc_file(&cue, &ImportOptions::new()).unwrap();
    assert_eq!(admitted.identification, DiscIdentification::AudioOnly);
    assert!(!admitted.opera.is_valid());
    assert!(admitted.opera.diagnostics.is_empty());
    assert_eq!(
        admitted.identification.select(Some(DiscFamily::Tdo)),
        Some(DiscFamily::Tdo)
    );
    assert_eq!(probe.evidence, admitted);
    assert_eq!(
        probe.members,
        [std::fs::canonicalize(dir.path().join("audio.bin")).unwrap()]
    );
}

#[test]
fn ipl_records_accept_retail_two_digit_banks_and_reject_malformed_ones() {
    use DiscIdentification::{Ambiguous, Identified, Unidentified};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.iso");
    let probe = |record: &[u8], sega: bool| {
        let mut sectors = boot_volume();
        if sega {
            sectors[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
        }
        sectors[IPL].fill(0);
        sectors[IPL][..record.len()].copy_from_slice(record);
        std::fs::write(&path, sectors.as_flattened()).unwrap();
        let disc = stream_disc(&path, &ImportOptions::new(), &StreamOptions::default()).unwrap();
        let admitted = identify_disc(Some(&disc)).unwrap();
        let listed = probe_disc_file(&path, &ImportOptions::new()).unwrap();
        assert_eq!(listed.evidence, admitted);
        admitted
    };
    // Retail discs write banks with one or two digits ("0" or "00"), up to bank 3.
    for record in [
        &b"MAIN.PRG,00,1C8000\r\nMAIN.PCM,1,080000\r\n\x1a"[..],
        b"MAIN.PRG,03,000000\r\n\x1a",
    ] {
        let evidence = probe(record, false);
        assert_eq!(evidence.identification, Identified(DiscFamily::NeoGeoCd));
        assert!(!evidence.diagnostics.contains(&IsoDiagnostic::InvalidIpl));
        // A valid two-digit IPL next to a Sega header is a real second signature.
        assert_eq!(
            probe(record, true).identification,
            Ambiguous {
                candidates: DiscCandidates::pair(DiscFamily::Sega, DiscFamily::NeoGeoCd),
            }
        );
    }
    for record in [
        &b"MAIN.PRG,4,000000\r\n\x1a"[..],
        b"MAIN.PRG,04,000000\r\n\x1a",
        b"MAIN.PRG,,000000\r\n\x1a",
        b"MAIN.PRG,0A,000000\r\n\x1a",
        b"MAIN.PRG,000,000000\r\n\x1a",
        b"MAIN.PRG,0,00000g\r\n\x1a",
        b"MAIN.PRG,0,000000\r\n ",
        b"LONGSTEM9.PRG,0,000000\r\n\x1a",
    ] {
        let evidence = probe(record, false);
        assert_eq!(evidence.identification, Unidentified);
        assert!(evidence.diagnostics.contains(&IsoDiagnostic::InvalidIpl));
    }
}

#[test]
fn raw_cue_with_a_virtual_pregap_uses_track_ones_program() {
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("fixture.cue");
    let bin = dir.path().join("fixture.bin");
    let mut sectors = boot_volume();
    sectors[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    let mut raw = vec![0; 2352 * sectors.len()];
    for (frame, user) in raw.chunks_mut(2352).zip(sectors) {
        frame[16..2064].copy_from_slice(&user);
    }
    std::fs::write(&bin, raw).unwrap();
    std::fs::write(
        &cue,
        "FILE \"fixture.bin\" BINARY\nTRACK 01 MODE1/2352\nPREGAP 00:02:00\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let disc = stream_disc(&cue, &ImportOptions::new(), &StreamOptions::default()).unwrap();
    let evidence = probe_disc_file(&cue, &ImportOptions::new())
        .unwrap()
        .evidence;
    assert_eq!(
        evidence.identification,
        DiscIdentification::Ambiguous {
            candidates: DiscCandidates::pair(DiscFamily::Sega, DiscFamily::NeoGeoCd),
        }
    );
    assert_eq!(evidence, identify_disc(Some(&disc)).unwrap());
}

#[test]
fn identifies_valid_3do_opera_volume_with_scan_open_and_raw_cue_parity() {
    let dir = tempfile::tempdir().unwrap();
    let iso = dir.path().join("opera.iso");
    let sectors = synthetic_opera_volume(16);
    std::fs::write(&iso, sectors.as_flattened()).unwrap();

    let disc = stream_disc(&iso, &ImportOptions::new(), &StreamOptions::default()).unwrap();
    let admitted = identify_disc(Some(&disc)).unwrap();
    let listed = probe_disc_file(&iso, &ImportOptions::new()).unwrap();
    assert_eq!(listed.evidence, admitted);
    assert_eq!(
        admitted.identification,
        DiscIdentification::Identified(DiscFamily::Tdo)
    );
    assert!(admitted.diagnostics.is_empty());
    assert!(admitted.opera.is_valid());
    assert!(admitted.opera.diagnostics.is_empty());
    let summary = admitted.opera.volume.as_ref().unwrap();
    assert_eq!(summary.provenance, OperaLabelProvenance::Primary);
    assert_eq!(summary.display_name(), "TEST_3DO");
    assert_eq!(summary.root_entry_count, 1);

    // Raw MODE1/2352 CUE with virtual pregap must match cooked ISO evidence identically.
    let cue = dir.path().join("opera.cue");
    let bin = dir.path().join("opera.bin");
    let mut raw = vec![0u8; 2352 * sectors.len()];
    for (frame, user) in raw.chunks_mut(2352).zip(&sectors) {
        frame[16..2064].copy_from_slice(user);
    }
    std::fs::write(&bin, raw).unwrap();
    std::fs::write(
        &cue,
        "FILE \"opera.bin\" BINARY\nTRACK 01 MODE1/2352\nPREGAP 00:02:00\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let cue_disc = stream_disc(&cue, &ImportOptions::new(), &StreamOptions::default()).unwrap();
    let cue_admitted = identify_disc(Some(&cue_disc)).unwrap();
    let cue_listed = probe_disc_file(&cue, &ImportOptions::new()).unwrap();
    assert_eq!(cue_admitted, admitted);
    assert_eq!(cue_listed.evidence, admitted);

    // Bounded read-only sector index agrees on label, directory, file data, and free blocks.
    let index = OperaIndex::build(summary, |lba| {
        Ok::<_, ()>(sectors[usize::try_from(lba).unwrap()])
    })
    .unwrap();
    assert_eq!(index.query_sector(0)[0].role, OperaSectorRole::VolumeLabel);
    assert_eq!(index.query_sector(1)[0].role, OperaSectorRole::Directory);
    assert_eq!(index.query_sector(2)[0].path, "/LaunchMe");
    assert_eq!(index.query_sector(2)[0].role, OperaSectorRole::FileData);
    assert!(index.query_sector(10).is_empty());
}

fn assert_malformed_opera(
    path: &std::path::Path,
    sectors: &[[u8; BLOCK]],
) -> top_content::DiscEvidence {
    std::fs::write(path, sectors.as_flattened()).unwrap();
    let disc = stream_disc(path, &ImportOptions::new(), &StreamOptions::default()).unwrap();
    let admitted = identify_disc(Some(&disc)).unwrap();
    let listed = probe_disc_file(path, &ImportOptions::new()).unwrap();
    assert_eq!(listed.evidence, admitted);
    assert_eq!(admitted.identification, DiscIdentification::Unidentified);
    assert!(!admitted.opera.is_valid());
    admitted
}

#[test]
fn rejects_malformed_opera_labels_with_structured_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("malformed-label.iso");

    // Bad sync byte.
    let mut bad_sync = synthetic_opera_volume(16);
    bad_sync[0][0x03] = 0x00;
    assert!(
        assert_malformed_opera(&path, &bad_sync)
            .opera
            .diagnostics
            .contains(&OperaDiagnostic::InvalidSync { lba: 0 })
    );

    // Wrong record type.
    let mut bad_type = synthetic_opera_volume(16);
    bad_type[0][0x00] = 0x02;
    assert!(
        assert_malformed_opera(&path, &bad_type)
            .opera
            .diagnostics
            .contains(&OperaDiagnostic::InvalidRecordType { lba: 0, found: 2 })
    );

    // Wrong structure version.
    let mut bad_version = synthetic_opera_volume(16);
    bad_version[0][0x06] = 0x02;
    assert!(
        assert_malformed_opera(&path, &bad_version)
            .opera
            .diagnostics
            .contains(&OperaDiagnostic::UnsupportedVersion { lba: 0, found: 2 })
    );

    // Bad volume block size.
    let mut bad_block_size = synthetic_opera_volume(16);
    write_be_u32(&mut bad_block_size[0], 0x4C, 512);
    assert!(
        assert_malformed_opera(&path, &bad_block_size)
            .opera
            .diagnostics
            .contains(&OperaDiagnostic::InvalidVolumeBlockSize {
                lba: 0,
                block_size: 512,
            })
    );

    // Volume block count exceeding track length.
    let mut exceeds_track = synthetic_opera_volume(16);
    write_be_u32(&mut exceeds_track[0], 0x50, 32);
    assert!(
        assert_malformed_opera(&path, &exceeds_track)
            .opera
            .diagnostics
            .contains(&OperaDiagnostic::VolumeOutOfBounds {
                lba: 0,
                volume_blocks: 32,
                track_blocks: 16,
            })
    );

    // Out-of-bounds root avatar.
    let mut bad_avatar = synthetic_opera_volume(16);
    write_be_u32(&mut bad_avatar[0], 0x64, 16);
    assert!(
        assert_malformed_opera(&path, &bad_avatar)
            .opera
            .diagnostics
            .contains(&OperaDiagnostic::RootAvatarOutOfBounds {
                lba: 0,
                avatar_index: 0,
                block: 16,
            })
    );

    // Zero root avatar (overlaps primary label).
    let mut zero_avatar = synthetic_opera_volume(16);
    write_be_u32(&mut zero_avatar[0], 0x64, 0);
    assert!(
        assert_malformed_opera(&path, &zero_avatar)
            .opera
            .diagnostics
            .contains(&OperaDiagnostic::RootAvatarOutOfBounds {
                lba: 0,
                avatar_index: 0,
                block: 0,
            })
    );
}

#[test]
fn rejects_corrupt_and_cyclic_opera_root_directories() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("malformed-dir.iso");

    // Cyclic root directory (self-loop on block 0).
    let mut cyclic = synthetic_opera_volume(16);
    write_be_u32(&mut cyclic[0], 0x58, 2);
    write_be_i32(&mut cyclic[1], 0x00, 0);
    write_be_u32(
        &mut cyclic[1],
        operafs::DIR_HEADER_BYTES,
        operafs::FLAG_LAST_IN_BLOCK,
    );
    assert!(
        assert_malformed_opera(&path, &cyclic)
            .opera
            .diagnostics
            .contains(&OperaDiagnostic::DirectoryCycle { block: 0 })
    );

    // Corrupt root directory (unaligned first_entry).
    let mut corrupt_dir = synthetic_opera_volume(16);
    write_be_u32(&mut corrupt_dir[1], 0x10, 0x15);
    assert!(
        assert_malformed_opera(&path, &corrupt_dir)
            .opera
            .diagnostics
            .contains(&OperaDiagnostic::MalformedDirectoryBlock { block: 0 })
    );

    // Entry byte_length > block_count * block_size.
    let mut bad_entry_len = synthetic_opera_volume(16);
    write_be_u32(
        &mut bad_entry_len[1],
        operafs::DIR_HEADER_BYTES + 0x10,
        4096,
    );
    assert!(
        assert_malformed_opera(&path, &bad_entry_len)
            .opera
            .diagnostics
            .contains(&OperaDiagnostic::InvalidEntryGeometry {
                block: 0,
                offset: u32::try_from(operafs::DIR_HEADER_BYTES).unwrap(),
            })
    );

    // Entry avatar pointing past volume end.
    let mut bad_entry_avatar = synthetic_opera_volume(16);
    write_be_u32(
        &mut bad_entry_avatar[1],
        operafs::DIR_HEADER_BYTES + 0x44,
        16,
    );
    assert!(
        assert_malformed_opera(&path, &bad_entry_avatar)
            .opera
            .diagnostics
            .contains(&OperaDiagnostic::EntryAvatarOutOfBounds {
                block: 0,
                offset: u32::try_from(operafs::DIR_HEADER_BYTES).unwrap(),
                avatar_index: 0,
                avatar_block: 16,
            })
    );
}

#[test]
fn paired_sega_tray_refuses_3do_discs() {
    let dir = tempfile::tempdir().unwrap();
    let iso = dir.path().join("opera.iso");
    std::fs::write(&iso, synthetic_opera_volume(16).as_flattened()).unwrap();
    let err =
        top_content::open_paired_disc(&iso, None, &ImportOptions::new(), &StreamOptions::default())
            .err()
            .unwrap();
    assert_eq!(err.kind(), top_content::ErrorKind::IdentityMismatch);
}

#[test]
fn resolves_all_two_way_and_three_way_disc_family_collisions() {
    use DiscFamily::{NeoGeoCd, Sega, Tdo};
    use DiscIdentification::Ambiguous;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("collision.iso");
    let probe = |sectors: &[[u8; BLOCK]]| {
        std::fs::write(&path, sectors.as_flattened()).unwrap();
        let disc = stream_disc(&path, &ImportOptions::new(), &StreamOptions::default()).unwrap();
        let admitted = identify_disc(Some(&disc)).unwrap();
        let listed = probe_disc_file(&path, &ImportOptions::new()).unwrap();
        assert_eq!(listed.evidence, admitted);
        admitted
    };

    // 1. Neo Geo CD + 3DO (primary Opera label at LBA 0 + ISO 9660/IPL at LBA 16..29).
    let mut ngcd_tdo = boot_volume();
    let total = u32::try_from(ngcd_tdo.len()).unwrap();
    write_opera_label(&mut ngcd_tdo[0], total, 1, &[1]);
    write_opera_root_with_file(&mut ngcd_tdo[1], 2, 512, 1);
    let ev_ngcd_tdo = probe(&ngcd_tdo);
    assert_eq!(
        ev_ngcd_tdo.identification,
        Ambiguous {
            candidates: DiscCandidates::pair(NeoGeoCd, Tdo),
        }
    );
    assert_eq!(ev_ngcd_tdo.identification.select(None), None);
    assert_eq!(ev_ngcd_tdo.identification.select(Some(Tdo)), Some(Tdo));

    // 2. Sega + 3DO (SEGADISCSYSTEM at LBA 0 + Opera backup label at LBA 225).
    let mut sega_tdo = vec![[0u8; BLOCK]; 240];
    sega_tdo[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    write_opera_label(&mut sega_tdo[225], 240, 1, &[226]);
    write_opera_root_with_file(&mut sega_tdo[226], 227, 512, 1);
    let ev_sega_tdo = probe(&sega_tdo);
    assert_eq!(
        ev_sega_tdo.identification,
        Ambiguous {
            candidates: DiscCandidates::pair(Sega, Tdo),
        }
    );
    assert_eq!(
        ev_sega_tdo.opera.volume.as_ref().unwrap().provenance,
        OperaLabelProvenance::Backup { lba: 225 }
    );

    // 3. Three-way collision: Sega + Neo Geo CD + 3DO.
    let mut all_three = boot_volume();
    all_three.resize(240, [0u8; BLOCK]);
    // Keep ISO 9660 PVD volume block count valid within the 240-block track.
    all_three[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    write_opera_label(&mut all_three[225], 240, 1, &[226]);
    write_opera_root_with_file(&mut all_three[226], 227, 512, 1);
    let ev_three = probe(&all_three);
    let Ambiguous { candidates } = ev_three.identification else {
        panic!(
            "expected three-way ambiguity, got {:?}",
            ev_three.identification
        );
    };
    assert_eq!(
        candidates,
        DiscCandidates::from_slice(&[Sega, NeoGeoCd, Tdo])
    );
    assert_eq!(candidates.len(), 3);
    assert!(!candidates.is_empty());
    assert_eq!(candidates.as_slice(), &[Sega, NeoGeoCd, Tdo]);
    assert!(candidates.contains(Sega));
    assert!(candidates.contains(NeoGeoCd));
    assert!(candidates.contains(Tdo));
    assert_eq!(candidates.iter().collect::<Vec<_>>(), [Sega, NeoGeoCd, Tdo]);
    assert_eq!(ev_three.identification.select(None), None);
    for family in [Sega, NeoGeoCd, Tdo] {
        assert_eq!(ev_three.identification.select(Some(family)), Some(family));
    }

    // DiscCandidates canonicalizes any input order and deduplicates.
    assert_eq!(
        DiscCandidates::from_slice(&[Tdo, Sega, Tdo]),
        DiscCandidates::pair(Sega, Tdo)
    );
}

#[test]
fn games_express_needs_specific_marker_or_corroborating_sector() {
    use DiscFamily::PceCd;
    use DiscIdentification::{Ambiguous, Identified, Unidentified};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("games-express.iso");
    let probe = |sectors: &[[u8; BLOCK]]| {
        std::fs::write(&path, sectors.as_flattened()).unwrap();
        let options = ImportOptions::new();
        let disc = stream_disc(&path, &options, &StreamOptions::default()).unwrap();
        let evidence = identify_disc(Some(&disc)).unwrap();
        assert_eq!(probe_disc_file(&path, &options).unwrap().evidence, evidence);
        evidence.identification
    };
    let mut sectors = vec![[0u8; BLOCK]; 21];
    sectors[16][..8].copy_from_slice(b"\x01CD001\x01\x00");
    assert_eq!(probe(&sectors), Unidentified);

    sectors[16][8..28].copy_from_slice(b"HACKER CD ROM SYSTEM");
    assert_eq!(probe(&sectors[..17]), Identified(PceCd));
    sectors[16][8..].fill(0);

    // Authored zero payload with a four-byte tail matching one spec CRC.
    sectors[20][BLOCK - 4..].copy_from_slice(&[0x8a, 0xb3, 0xa5, 0x7a]);
    assert_eq!(probe(&sectors[..20]), Unidentified);
    assert_eq!(probe(&sectors), Identified(PceCd));
    sectors[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    assert_eq!(
        probe(&sectors),
        Ambiguous {
            candidates: DiscCandidates::pair(DiscFamily::Sega, PceCd)
        }
    );
    sectors[16][1] = b'X';
    sectors[0].fill(0);
    assert_eq!(probe(&sectors), Unidentified);
}
