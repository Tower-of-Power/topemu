// SPDX-License-Identifier: MPL-2.0
#[path = "../../../testroms/ngcd/boot_volume.rs"]
mod boot_volume;

use boot_volume::{BLOCK, IPL, PVD, boot_volume};
use top_content::{
    DiscCandidates, DiscFamily, DiscIdentification, ImportOptions, IsoDiagnostic, OperaDiagnostic,
    OperaIndex, OperaLabelProvenance, OperaSectorRole, PcfxBoard, PcfxBootVerdict, StreamOptions,
    identify_disc, operafs, probe_disc_file, stream_disc,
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
    // Cut before the root directory.
    let short = probe(&sectors[..boot_volume::ROOT]);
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
    use top_content::GamesExpressEvidence::{HackerMarker, IsoAndSectorCrc};
    use top_content::pce::{GamesExpressBootError, resolve_games_express};
    use top_core::pce::{PceProfile, cd::CdUnit};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("games-express.iso");
    let probe = |sectors: &[[u8; BLOCK]]| {
        std::fs::write(&path, sectors.as_flattened()).unwrap();
        let options = ImportOptions::new();
        let disc = stream_disc(&path, &options, &StreamOptions::default()).unwrap();
        let evidence = identify_disc(Some(&disc)).unwrap();
        assert_eq!(probe_disc_file(&path, &options).unwrap().evidence, evidence);
        evidence
    };
    let mut sectors = vec![[0u8; BLOCK]; 21];
    sectors[16][..8].copy_from_slice(b"\x01CD001\x01\x00");
    let evidence = probe(&sectors);
    assert_eq!(evidence.identification, Unidentified);
    let resolve = |evidence| {
        resolve_games_express(evidence, PceProfile::default(), Some(CdUnit::Ifu30), None)
    };
    assert_eq!(
        resolve(evidence.pce_cd),
        Err(GamesExpressBootError::MissingDiscEvidence)
    );

    sectors[16][8..28].copy_from_slice(b"HACKER CD ROM SYSTEM");
    let evidence = probe(&sectors[..17]);
    assert_eq!(evidence.identification, Identified(PceCd));
    assert_eq!(evidence.pce_cd.games_express, Some(HackerMarker));
    assert_eq!(
        resolve(evidence.pce_cd),
        Err(GamesExpressBootError::MissingFirmware)
    );
    sectors[1][32..55].copy_from_slice(b"PC Engine CD-ROM SYSTEM");
    let evidence = probe(&sectors[..17]);
    assert_eq!(evidence.identification, Identified(PceCd));
    assert!(evidence.pce_cd.licensed);
    assert_eq!(evidence.pce_cd.games_express, Some(HackerMarker));
    assert_eq!(
        resolve(evidence.pce_cd),
        Err(GamesExpressBootError::ConflictingDiscEvidence)
    );
    sectors[1].fill(0);
    sectors[16][8..].fill(0);

    // Authored zero payload with a four-byte tail matching one spec CRC.
    sectors[20][BLOCK - 4..].copy_from_slice(&[0x8a, 0xb3, 0xa5, 0x7a]);
    assert_eq!(probe(&sectors[..20]).identification, Unidentified);
    let evidence = probe(&sectors);
    assert_eq!(evidence.identification, Identified(PceCd));
    assert_eq!(evidence.pce_cd.games_express, Some(IsoAndSectorCrc));
    sectors[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    let evidence = probe(&sectors);
    assert_eq!(
        evidence.identification,
        Ambiguous {
            candidates: DiscCandidates::pair(DiscFamily::Sega, PceCd)
        }
    );
    assert_eq!(evidence.pce_cd.games_express, Some(IsoAndSectorCrc));
    sectors[16][1] = b'X';
    sectors[0].fill(0);
    assert_eq!(probe(&sectors).identification, Unidentified);
}

#[path = "../../../testroms/disc/chd_fixture.rs"]
mod chd_fixture;

use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::path::Path;
use top_content::{ResidentDisc, SessionCatalogue, SessionDiagnostic, import_cue};
use top_core::{CdRawStatus, Frame};

const BIN: usize = 2352;
const MARKER: &[u8; 32] = b"ATARI APPROVED DATA HEADER ATRI ";
const AUDIO_1: &str =
    "TRACK:1 TYPE:AUDIO SUBTYPE:NONE FRAMES:3 PREGAP:0 PGTYPE:AUDIO PGSUB:NONE POSTGAP:0";
const AUDIO_2: &str =
    "TRACK:2 TYPE:AUDIO SUBTYPE:NONE FRAMES:3 PREGAP:1 PGTYPE:VAUDIO PGSUB:NONE POSTGAP:0";
const CUE: &str = concat!(
    "REM SESSION 1\nFILE \"one.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    "REM SESSION 2\nFILE \"two.bin\" BINARY\nTRACK 02 AUDIO\n",
    "INDEX 00 00:00:00\nINDEX 01 00:00:01\nINDEX 02 00:00:02\n"
);

fn track_record(raw: &[u8], indices: &[(u8, u32)], pregap: u32) -> Value {
    json!({
        "bytes": raw.len(), "sha1": format!("{:x}", Sha1::digest(raw)),
        "indices": indices, "virtual_pregap": pregap, "postgap": 0
    })
}

fn layout_row(one: &[u8], two: &[u8], indices: &[(u8, u32)], gap_end: i32) -> Value {
    let count = i32::try_from(two.len() / BIN).unwrap();
    json!({
        "pressing": "synthetic",
        "source": {
            "dat_revision": "synthetic-v1", "cue_revision": "synthetic-v1",
            "disc_id": "synthetic-1", "disc_page": "synthetic", "captured": "2026-12-21", "confidence": "authored"
        },
        "tracks": [track_record(one, &[(1, 0)], 150), track_record(two, indices, 0)],
        "sessions": [
            {"first_track": 1, "start_lba": -150, "lead_out_lba": one.len() / BIN},
            {"first_track": 2, "start_lba": gap_end, "lead_out_lba": gap_end + count}
        ]
    })
}

fn catalogue(rows: &[Value]) -> SessionCatalogue {
    let json = json!({"version": 1, "layouts": rows}).to_string();
    SessionCatalogue::load(json.as_bytes()).unwrap()
}

fn marker_at(raw: &mut [u8], offset: usize) {
    for (out, input) in raw[offset..offset + MARKER.len()]
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(MARKER.as_chunks::<2>().0)
    {
        out.copy_from_slice(&[input[1], input[0]]);
    }
}

fn write_chd(path: &Path, one: &[u8], two: &[u8], tags: &[&str]) {
    const UNIT: usize = BIN + 96;
    let mut units = vec![0x99; UNIT * 8];
    for (start, raw) in [(0, one), (4, two)] {
        for (index, sector) in raw.as_chunks::<BIN>().0.iter().enumerate() {
            let at = (start + index) * UNIT;
            for (dest, source) in units[at..at + BIN]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(sector.as_chunks::<2>().0)
            {
                dest.copy_from_slice(&[source[1], source[0]]);
            }
        }
    }
    chd_fixture::synthetic_with_data(path, tags, &units);
}

fn open_and_scan(
    path: &Path,
    options: &ImportOptions<'_>,
) -> (ResidentDisc, top_content::DiscEvidence) {
    let disc = stream_disc(path, options, &StreamOptions::default()).unwrap();
    let scanned = probe_disc_file(path, options).unwrap();
    assert_eq!(scanned.fingerprint, Some(disc.fingerprint()));
    assert_eq!(scanned.evidence, identify_disc(Some(&disc)).unwrap());
    (disc, scanned.evidence)
}

#[test]
fn restores_hash_bound_sessions_and_preserves_a_split_raw_marker() {
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("two.cue");
    let tagged = dir.path().join("tagged.chd");
    let flat = dir.path().join("flat.chd");
    let one = [0x2a; 3 * BIN];
    let mut two = [0x31; 3 * BIN];
    marker_at(&mut two, BIN - 16);
    std::fs::write(&cue, CUE).unwrap();
    std::fs::write(dir.path().join("one.bin"), one).unwrap();
    std::fs::write(dir.path().join("two.bin"), two).unwrap();
    write_chd(
        &tagged,
        &one,
        &two,
        &["SESSION:1", AUDIO_1, "SESSION:2", AUDIO_2],
    );
    write_chd(&flat, &one, &two, &[AUDIO_1, AUDIO_2]);

    let row = layout_row(&one, &two, &[(0, 0), (1, 1), (2, 2)], 12);
    let records = catalogue(&[row]);
    let options = ImportOptions::new().with_session_catalogue(&records);
    let (streamed, evidence) = open_and_scan(&cue, &options);
    let (tagged_disc, tagged_evidence) = open_and_scan(&tagged, &options);
    let (flat_disc, flat_evidence) = open_and_scan(&flat, &options);
    let resident = import_cue(&cue, &options).unwrap();
    assert_eq!(
        evidence.identification,
        DiscIdentification::Identified(DiscFamily::JaguarCd)
    );
    assert_eq!(tagged_evidence, evidence);
    assert_eq!(flat_evidence, evidence);
    for disc in [&tagged_disc, &flat_disc, &resident] {
        assert_eq!(disc.fingerprint(), streamed.fingerprint());
        assert_eq!(disc.manifest().layout, streamed.manifest().layout);
    }
    assert_eq!(
        streamed.manifest().provenance.schema,
        top_content::SESSION_SCHEMA
    );
    let layout = streamed.toc().layout().unwrap();
    assert_eq!(layout.session(1).unwrap().lead_out, 153);
    let session = layout.session(2).unwrap();
    assert_eq!(
        (session.start, session.first_track, session.lead_out),
        (162, 2, 165)
    );
    let track = layout.track(2).unwrap();
    assert_eq!(track.index_extent(0), Some(162..163));
    assert_eq!(track.index_extent(1), Some(163..164));
    assert_eq!(track.index_extent(2), Some(164..165));
    let mut frame = Frame::default();
    for disc in [&streamed, &tagged_disc, &flat_disc, &resident] {
        let media = disc.toc();
        assert_eq!(
            media.read_raw(162, &mut frame).unwrap(),
            CdRawStatus::Stored
        );
        assert_eq!(frame.raw, two[..BIN]);
        assert!(layout.track_at(153).is_none());
        assert_eq!(
            media.read_raw(153, &mut frame).unwrap(),
            CdRawStatus::Synthesized
        );
        assert_eq!(frame.raw, [0; BIN]);
        assert_eq!(frame.subcode, [0; 96]);
        assert!(media.read_raw(165, &mut frame).is_err());
    }
}

#[test]
fn refuses_missing_ambiguous_and_contradictory_session_proof() {
    let dir = tempfile::tempdir().unwrap();
    let tagged = dir.path().join("tagged.chd");
    let flat = dir.path().join("flat.chd");
    let cue = dir.path().join("two.cue");
    let one = [0; 3 * BIN];
    let two = [1; 3 * BIN];
    std::fs::write(dir.path().join("one.bin"), one).unwrap();
    std::fs::write(dir.path().join("two.bin"), two).unwrap();
    std::fs::write(&cue, CUE).unwrap();
    write_chd(
        &tagged,
        &one,
        &two,
        &["SESSION:1", AUDIO_1, "SESSION:2", AUDIO_2],
    );
    write_chd(&flat, &one, &two, &[AUDIO_1, AUDIO_2]);
    let row = layout_row(&one, &two, &[(0, 0), (1, 1), (2, 2)], 12);

    let refusal = |path, options: &ImportOptions<'_>, expected| {
        let err = stream_disc(path, options, &StreamOptions::default())
            .err()
            .unwrap();
        assert!(err.detail().contains(expected), "{err}");
        assert!(probe_disc_file(path, options).is_err());
    };
    refusal(&cue, &ImportOptions::new(), "unresolved session geometry");
    refusal(
        &tagged,
        &ImportOptions::new(),
        "unresolved session geometry",
    );

    let records = catalogue(&[row.clone(), row.clone()]);
    let options = ImportOptions::new().with_session_catalogue(&records);
    refusal(&tagged, &options, "ambiguous");
    let result = probe_disc_file(&flat, &options).unwrap();
    assert_eq!(
        result.evidence.session_diagnostic,
        SessionDiagnostic::AmbiguousLayout
    );
    assert_eq!(result.fingerprint, None);

    let mut conflict = row.clone();
    conflict["sessions"][1]["start_lba"] = json!(2);
    let records = catalogue(&[conflict]);
    let options = ImportOptions::new().with_session_catalogue(&records);
    refusal(&cue, &options, "contradictory");
    assert_eq!(
        probe_disc_file(&flat, &options)
            .unwrap()
            .evidence
            .session_diagnostic,
        SessionDiagnostic::ContradictoryLayout
    );

    let mut altered = two;
    altered[0] ^= 1;
    write_chd(&flat, &one, &altered, &[AUDIO_1, AUDIO_2]);
    let records = catalogue(&[row]);
    let options = ImportOptions::new().with_session_catalogue(&records);
    assert_eq!(
        probe_disc_file(&flat, &options)
            .unwrap()
            .evidence
            .session_diagnostic,
        SessionDiagnostic::MissingLayout
    );

    for tags in [
        vec!["SESSION:1", AUDIO_1, "SESSION:3", AUDIO_2],
        vec!["SESSION:1", AUDIO_1, "SESSION:2", "SESSION:2", AUDIO_2],
        vec![AUDIO_1, AUDIO_2, "SESSION:2"],
    ] {
        write_chd(&tagged, &one, &two, &tags);
        refusal(&tagged, &options, "session declaration");
    }
    for text in [
        CUE.replace("SESSION 2", "SESSION 4"),
        CUE.replace("SESSION 2", "SESSION 2\nREM SESSION 2"),
        format!("{CUE}REM SESSION 3\n"),
    ] {
        std::fs::write(&cue, text).unwrap();
        refusal(&cue, &options, "session declaration");
    }
}

#[test]
fn jaguar_probe_preserves_all_candidates_and_is_bounded_and_word_aligned() {
    use DiscFamily::{JaguarCd, NeoGeoCd, Sega, Tdo};
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("overlap.cue");
    let mut sectors = boot_volume();
    sectors.resize(240, [0; BLOCK]);
    sectors[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    write_opera_label(&mut sectors[225], 240, 1, &[226]);
    write_opera_root_with_file(&mut sectors[226], 227, 512, 1);
    let mut raw = vec![0; BIN * sectors.len()];
    for (frame, user) in raw.as_chunks_mut::<BIN>().0.iter_mut().zip(sectors) {
        frame[16..2064].copy_from_slice(&user);
    }
    let text = CUE.replace("TRACK 01 AUDIO", "TRACK 01 MODE1/2352");
    std::fs::write(&cue, text).unwrap();
    std::fs::write(dir.path().join("one.bin"), &raw).unwrap();
    for (offset, marker) in [(BIN + 4, true), (BIN + 1, false), (33 * BIN, false)] {
        let mut two = vec![0; 36 * BIN];
        marker_at(&mut two, offset);
        std::fs::write(dir.path().join("two.bin"), &two).unwrap();
        let records = catalogue(&[layout_row(&raw, &two, &[(0, 0), (1, 1), (2, 2)], 250)]);
        let (_, evidence) =
            open_and_scan(&cue, &ImportOptions::new().with_session_catalogue(&records));
        let expected = if marker {
            &[Sega, NeoGeoCd, Tdo, JaguarCd][..]
        } else {
            &[Sega, NeoGeoCd, Tdo][..]
        };
        assert_eq!(
            evidence.identification,
            DiscIdentification::Ambiguous {
                candidates: DiscCandidates::from_slice(expected),
            }
        );
        assert_eq!(
            evidence.identification.select(Some(JaguarCd)),
            Some(JaguarCd)
        );
    }
    assert_eq!(
        identify_disc(None)
            .unwrap()
            .identification
            .select(Some(JaguarCd)),
        Some(JaguarCd)
    );
    let audio = cue.with_file_name("single.cue");
    std::fs::write(
        &audio,
        "FILE \"two.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let audio = import_cue(&audio, &ImportOptions::new()).unwrap();
    let evidence = identify_disc(Some(&audio)).unwrap();
    assert_eq!(evidence.identification, DiscIdentification::AudioOnly);
    assert_eq!(
        evidence.identification.select(Some(JaguarCd)),
        Some(JaguarCd)
    );
}

#[test]
fn legacy_families_keep_the_v1_toc_fingerprint_and_scan_results() {
    use DiscFamily::{NeoGeoCd, PceCd, Sega, Tdo};
    use sha2::Sha256;

    let dir = tempfile::tempdir().unwrap();
    let mut sega = vec![[0; BLOCK]; 2];
    sega[0][..14].copy_from_slice(b"SEGADISCSYSTEM");
    let mut pce = vec![[0; BLOCK]; 17];
    pce[16][8..28].copy_from_slice(b"HACKER CD ROM SYSTEM");

    for (family, sectors) in [
        (Sega, sega),
        (NeoGeoCd, boot_volume()),
        (Tdo, synthetic_opera_volume(16)),
        (PceCd, pce),
    ] {
        let options = ImportOptions::new();
        let image = dir.path().join("legacy.iso");
        let cue = dir.path().join("legacy.cue");
        std::fs::write(&image, sectors.as_flattened()).unwrap();
        std::fs::write(
            &cue,
            "FILE \"legacy.iso\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n",
        )
        .unwrap();
        let resident = import_cue(&cue, &options).unwrap();
        let streamed = stream_disc(&image, &options, &StreamOptions::default()).unwrap();
        let expected = DiscIdentification::Identified(family);
        assert_eq!(
            identify_disc(Some(&resident)).unwrap().identification,
            expected
        );
        let scan = probe_disc_file(&image, &options).unwrap();
        assert_eq!(scan.evidence.identification, expected);
        assert_eq!(scan.evidence, identify_disc(Some(&streamed)).unwrap());
        assert_eq!(scan.fingerprint, None);

        let lead_out = 150 + u32::try_from(sectors.len()).unwrap();
        let mut v1 = Sha256::new();
        v1.update(b"TOP-CD-CANON\0");
        for value in [1u32, 0, lead_out, 1] {
            v1.update(value.to_le_bytes());
        }
        v1.update([1, 4]);
        for value in [0u32, 150, 2] {
            v1.update(value.to_le_bytes());
        }
        v1.update([0]);
        v1.update(0u32.to_le_bytes());
        v1.update([1]);
        v1.update(150u32.to_le_bytes());
        v1.update(lead_out.to_le_bytes());
        let mut frame = Frame::default();
        for (absolute, sector) in (0..lead_out).zip(resident.toc().sectors()) {
            streamed
                .toc()
                .read_normalized(absolute, &mut frame)
                .unwrap();
            assert_eq!(frame.raw, sector.raw);
            assert_eq!(frame.subcode, sector.subcode);
            v1.update([1]);
            v1.update(sector.raw);
            v1.update(sector.subcode);
        }
        let v1: [u8; 32] = v1.finalize().into();
        if family == Sega {
            assert_eq!(
                format!("{:x}", sha2::digest::Output::<Sha256>::from(v1)),
                "a1f6a06c4261fd317712b401a3eddabf2d8d6443ea84eaacf3baef177469cb23"
            );
        }
        for disc in [&resident, &streamed] {
            assert_eq!(disc.fingerprint(), v1);
            assert_eq!(disc.manifest().provenance.schema, top_content::CANON_SCHEMA);
            assert_eq!(disc.toc().lead_out(), lead_out);
            let [track] = disc.toc().tracks() else {
                panic!("expected one track")
            };
            assert_eq!((track.start, track.index_one, track.data), (0, 150, true));
            assert_eq!(
                disc.toc().layout().unwrap().session(1).unwrap().lead_out,
                lead_out
            );
            assert_eq!(
                disc.toc().read_raw(150, &mut frame).unwrap(),
                CdRawStatus::Unavailable
            );
            assert_eq!(frame.raw, [0; BIN]);
        }
    }
}

#[test]
fn restoration_handles_negative_lba_and_binds_geometry_to_identity() {
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("offset.cue");
    let one = [0x12; 3 * BIN];
    let two = [0x43; 3 * BIN];
    std::fs::write(&cue, CUE).unwrap();
    std::fs::write(dir.path().join("one.bin"), one).unwrap();
    std::fs::write(dir.path().join("two.bin"), two).unwrap();

    let mut row = layout_row(&one, &two, &[(0, 0), (1, 1), (2, 2)], 12);
    row["sessions"][0] = json!({"first_track": 1, "start_lba": -1, "lead_out_lba": 2});
    row["tracks"][0]["virtual_pregap"] = json!(0);
    row["tracks"][1]["virtual_pregap"] = json!(2);
    row["tracks"][1]["missing_pregap"] = json!(true);
    row["sessions"][1]["lead_out_lba"] = json!(17);
    let records = catalogue(&[row.clone()]);
    let (a, _) = open_and_scan(&cue, &ImportOptions::new().with_session_catalogue(&records));
    assert_eq!(a.toc().layout().unwrap().session(1).unwrap().start, 149);
    assert_eq!(a.toc().tracks()[0].index_one, 149);
    let mut frame = Frame::default();
    assert_eq!(
        a.toc().read_raw(162, &mut frame).unwrap(),
        CdRawStatus::Unavailable
    );
    assert_eq!(
        a.toc().read_raw(164, &mut frame).unwrap(),
        CdRawStatus::Stored
    );
    assert_eq!(
        a.toc().read_raw(148, &mut frame).unwrap(),
        CdRawStatus::Synthesized
    );
    assert_eq!(
        a.toc().read_raw(149, &mut frame).unwrap(),
        CdRawStatus::Stored
    );

    row["sessions"][1]["start_lba"] = json!(13);
    row["sessions"][1]["lead_out_lba"] = json!(18);
    let records = catalogue(&[row]);
    let (b, _) = open_and_scan(&cue, &ImportOptions::new().with_session_catalogue(&records));
    assert_ne!(a.fingerprint(), b.fingerprint());
}

const PCFX_MARKER: &[u8] = b"PC-FX:Hu_CD-ROM ";
const PCE_MARKER: &[u8] = b"PC Engine CD-ROM SYSTEM";

fn pcfx_program(sectors: &mut [[u8; BLOCK]]) {
    sectors[0][..PCFX_MARKER.len()].copy_from_slice(PCFX_MARKER);
    for (i, word) in [2_u32, 1, 0x8000, 0x8000].into_iter().enumerate() {
        sectors[1][0x20 + 4 * i..][..4].copy_from_slice(&word.to_le_bytes());
    }
}

/// Audio track 1, then one `MODE1/2352` track per program.
fn mode1_cue(dir: &std::path::Path, programs: &[Vec<[u8; BLOCK]>]) -> std::path::PathBuf {
    use std::fmt::Write as _;

    std::fs::write(dir.join("audio.bin"), [0; 2352]).unwrap();
    let mut text = "FILE \"audio.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n".to_owned();
    for (i, sectors) in programs.iter().enumerate() {
        let mut raw = vec![0; 2352 * sectors.len()];
        for (frame, user) in raw.chunks_mut(2352).zip(sectors) {
            frame[16..2064].copy_from_slice(user);
        }
        std::fs::write(dir.join(format!("{i}.bin")), raw).unwrap();
        write!(
            text,
            "FILE \"{i}.bin\" BINARY\nTRACK {:02} MODE1/2352\nINDEX 01 00:00:00\n",
            i + 2
        )
        .unwrap();
    }
    let cue = dir.join("disc.cue");
    std::fs::write(&cue, text).unwrap();
    cue
}

#[test]
fn pcfx_marker_selects_its_data_track_on_cue_scan_and_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut program = vec![[0; BLOCK]; 4];
    pcfx_program(&mut program);
    let cue = mode1_cue(dir.path(), &[vec![[0; BLOCK]; 4], program]);

    let disc = stream_disc(&cue, &ImportOptions::new(), &StreamOptions::default()).unwrap();
    let admitted = identify_disc(Some(&disc)).unwrap();
    let listed = probe_disc_file(&cue, &ImportOptions::new()).unwrap();
    assert_eq!(listed.evidence, admitted);
    assert_eq!(
        admitted.identification,
        DiscIdentification::Identified(DiscFamily::PcFx)
    );
    let pcfx = admitted.pcfx.unwrap();
    assert_eq!((pcfx.track, pcfx.board), (3, PcfxBoard::Console));
    assert_eq!(pcfx.verdict, PcfxBootVerdict::Bootable);
}

#[test]
fn pcfx_and_pc_engine_evidence_stay_ambiguous() {
    let dir = tempfile::tempdir().unwrap();
    let mut pcfx = vec![[0; BLOCK]; 4];
    pcfx_program(&mut pcfx);
    let mut pce = vec![[0; BLOCK]; 4];
    pce[1][32..32 + PCE_MARKER.len()].copy_from_slice(PCE_MARKER);
    let cue = mode1_cue(dir.path(), &[pce, pcfx]);

    let listed = probe_disc_file(&cue, &ImportOptions::new()).unwrap();
    assert_eq!(
        listed.evidence.identification,
        DiscIdentification::Ambiguous {
            candidates: DiscCandidates::pair(DiscFamily::PceCd, DiscFamily::PcFx),
        }
    );
}

/// A volume whose root has only a `SYSTEM.CNF`.
fn playstation_volume() -> Vec<[u8; BLOCK]> {
    let mut sectors = boot_volume();
    let name = b"SYSTEM.CNF;1";
    let config = b"BOOT = cdrom:\\TEST.EXE;1\r\n";
    let record = &mut sectors[boot_volume::ROOT][..46];
    record.fill(0);
    record[0] = 46;
    record[2..6].copy_from_slice(&21u32.to_le_bytes());
    record[6..10].copy_from_slice(&21u32.to_be_bytes());
    let size = u32::try_from(config.len()).unwrap();
    record[10..14].copy_from_slice(&size.to_le_bytes());
    record[14..18].copy_from_slice(&size.to_be_bytes());
    record[28..32].copy_from_slice(&[1, 0, 0, 1]);
    record[32] = u8::try_from(name.len()).unwrap();
    record[33..33 + name.len()].copy_from_slice(name);
    sectors[boot_volume::ROOT][46..].fill(0);
    sectors[IPL][..config.len()].copy_from_slice(config);
    sectors
}

/// The retail layout: a Mode 2 data track, then audio, and a volume that
/// declares all of it.
#[test]
fn playstation_volume_may_reach_past_the_data_track() {
    use top_disc::mode2;

    let mut sectors = playstation_volume();
    let audio = 300;
    let size = u32::try_from(sectors.len() + audio).unwrap();
    sectors[PVD][80..84].copy_from_slice(&size.to_le_bytes());
    sectors[PVD][84..88].copy_from_slice(&size.to_be_bytes());
    let raw: Vec<[u8; BIN]> = sectors
        .iter()
        .map(|user| {
            let mut raw = [0; BIN];
            raw[..12].copy_from_slice(&mode2::SYNC);
            raw[15] = mode2::MODE;
            raw[16..24].copy_from_slice(&[0, 0, 8, 0, 0, 0, 8, 0]);
            raw[24..24 + BLOCK].copy_from_slice(user);
            mode2::seal_form1(&mut raw);
            raw
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("1.bin"), raw.as_flattened()).unwrap();
    std::fs::write(dir.path().join("2.bin"), vec![0; audio * BIN]).unwrap();
    let cue = dir.path().join("disc.cue");
    std::fs::write(
        &cue,
        "FILE \"1.bin\" BINARY\nTRACK 01 MODE2/2352\nINDEX 01 00:00:00\n\
         FILE \"2.bin\" BINARY\nTRACK 02 AUDIO\nINDEX 00 00:00:00\nINDEX 01 00:02:00\n",
    )
    .unwrap();
    let (_, evidence) = open_and_scan_legacy(&cue);
    assert_eq!(
        evidence.identification,
        DiscIdentification::Identified(DiscFamily::PlayStation)
    );
    assert!(!evidence.diagnostics.contains(&IsoDiagnostic::InvalidVolume));
}

#[test]
fn saturn_playstation_and_bridge_evidence_keep_every_matching_family() {
    use DiscFamily::{Cdi, PlayStation, Saturn};
    use DiscIdentification::{Ambiguous, Identified, Unidentified};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("boot.iso");
    let mut sectors = playstation_volume();

    let check = |sectors: &[[u8; BLOCK]], expected, bridge| {
        std::fs::write(&path, sectors.as_flattened()).unwrap();
        let (_, evidence) = open_and_scan_legacy(&path);
        assert_eq!(evidence.identification, expected);
        assert_eq!(evidence.cdi.bridge, bridge);
        assert!(!evidence.cdi.plain && !evidence.cdi.ready);
    };
    check(&sectors, Identified(PlayStation), false);
    sectors[0][..16].copy_from_slice(b"SEGA SEGASATURN ");
    check(
        &sectors,
        Ambiguous {
            candidates: DiscCandidates::pair(PlayStation, Saturn),
        },
        false,
    );
    sectors[PVD][8..25].copy_from_slice(b"CD-RTOS CD-BRIDGE");
    check(
        &sectors,
        Ambiguous {
            candidates: DiscCandidates::from_slice(&[Cdi, PlayStation, Saturn]),
        },
        true,
    );
    sectors[PVD][8..25].fill(b' ');
    sectors[IPL][..5].copy_from_slice(b"BOOT2");
    check(&sectors, Identified(Saturn), false);
    sectors[0][..16].fill(0);
    check(&sectors, Unidentified, false);
}

fn cdi_label_sector() -> [u8; BIN] {
    use top_disc::mode2;

    let mut raw = [0; BIN];
    raw[..12].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0]);
    raw[12..16].copy_from_slice(&[0, 2, 0x16, 2]);
    raw[18] = 8;
    raw[22] = 8;
    raw[24..31].copy_from_slice(b"\x01CD-I \x01");
    mode2::seal_form1(&mut raw);
    raw
}

fn open_and_scan_legacy(path: &std::path::Path) -> (ResidentDisc, top_content::DiscEvidence) {
    let options = ImportOptions::new();
    let disc = stream_disc(path, &options, &StreamOptions::default()).unwrap();
    let scanned = probe_disc_file(path, &options).unwrap();
    assert_eq!(scanned.evidence, identify_disc(Some(&disc)).unwrap());
    (disc, scanned.evidence)
}

#[test]
fn cdi_bridge_needs_the_primary_system_id_and_a_valid_volume() {
    use top_disc::DiscType;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bridge.iso");
    let check = |sectors: &[[u8; BLOCK]], bridge: bool| {
        std::fs::write(&path, sectors.as_flattened()).unwrap();
        let (disc, evidence) = open_and_scan_legacy(&path);
        assert_eq!(evidence.cdi.bridge, bridge);
        assert_eq!(
            disc.cdi_media().unwrap().lead_in().disc_type,
            bridge.then_some(DiscType::Xa)
        );
    };
    let mut sectors = playstation_volume();
    // A boot record at block 16 precedes the primary descriptor.
    sectors.copy_within(PVD..=PVD + 1, PVD + 1);
    sectors[PVD][0] = 0;
    sectors[PVD][8..25].copy_from_slice(b"CD-RTOS CD-BRIDGE");
    check(&sectors, false);
    sectors[PVD + 1][8..25].copy_from_slice(b"CD-RTOS CD-BRIDGE");
    check(&sectors, true);
    for bad in [b'X', 0, b'\t'] {
        sectors[PVD + 1][39] = bad;
        check(&sectors, false);
    }
    sectors[PVD + 1][39] = b' ';
    sectors[PVD + 1][156] = 0; // Missing root record.
    check(&sectors, false);
}

#[test]
fn cdi_later_label_is_evidence_but_does_not_set_the_lead_in() {
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("later.cue");
    let mut sectors = vec![[0; BIN]; 18];
    sectors[17] = cdi_label_sector();
    std::fs::write(dir.path().join("later.bin"), sectors.as_flattened()).unwrap();
    std::fs::write(
        &cue,
        "FILE \"later.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n\
         TRACK 02 MODE2/2352\nINDEX 01 00:00:01\n",
    )
    .unwrap();
    let (disc, evidence) = open_and_scan_legacy(&cue);
    assert!(evidence.cdi.plain);
    assert_eq!(disc.cdi_media().unwrap().lead_in().disc_type, None);
}

#[test]
fn cdi_program_and_ready_pregap_are_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("format.cue");
    let bin = dir.path().join("format.bin");
    let mut sectors = vec![[0; BIN]; 17];
    sectors[16] = cdi_label_sector();
    std::fs::write(&bin, sectors.as_flattened()).unwrap();
    std::fs::write(
        &cue,
        "FILE \"format.bin\" BINARY\nTRACK 01 MODE2/2352\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let (disc, plain) = open_and_scan_legacy(&cue);
    assert_eq!(
        disc.cdi_media().unwrap().lead_in().disc_type,
        Some(top_disc::DiscType::Cdi)
    );
    assert_eq!(
        plain.identification,
        DiscIdentification::Identified(DiscFamily::Cdi)
    );
    assert!(plain.cdi.plain && !plain.cdi.ready && !plain.cdi.bridge);
    drop(disc);

    for (prefix, index) in [(0, "00:30:00"), (150, "00:28:00")] {
        let mut sectors = vec![[0; BIN]; 2251 - prefix];
        let mut label = cdi_label_sector();
        if prefix == 150 {
            top_disc::mode2::scramble(&mut label);
            for word in label.as_chunks_mut::<2>().0 {
                word.swap(0, 1);
            }
        }
        sectors[166 - prefix] = label;
        std::fs::write(&bin, sectors.as_flattened()).unwrap();
        std::fs::write(
            &cue,
            format!(
                "FILE \"format.bin\" BINARY\nTRACK 01 AUDIO\nINDEX 00 00:00:00\nINDEX 01 {index}\n"
            ),
        )
        .unwrap();
        let (streamed, ready) = open_and_scan_legacy(&cue);
        let resident = import_cue(&cue, &ImportOptions::new()).unwrap();
        assert_eq!(identify_disc(Some(&resident)).unwrap(), ready);
        assert_eq!(streamed.fingerprint(), resident.fingerprint());
        for disc in [&streamed, &resident] {
            let mounted = disc.cdi_media().unwrap();
            assert_eq!(
                mounted.lead_in().disc_type,
                Some(top_disc::DiscType::Standard)
            );
            assert_eq!(mounted.fingerprint(), Some(disc.fingerprint()));
        }
        assert_eq!(
            ready.identification,
            DiscIdentification::Identified(DiscFamily::Cdi)
        );
        assert!(!ready.cdi.plain && ready.cdi.ready && !ready.cdi.bridge);
        let toc = resident.toc();
        let track = toc.layout().unwrap().track(1).unwrap();
        assert_eq!(track.stored_start, u32::try_from(prefix).unwrap());
        assert_eq!(track.index_one, 2250);
        let mut frame = Frame::default();
        assert_eq!(toc.read_raw(166, &mut frame).unwrap(), CdRawStatus::Stored);
        assert_eq!(frame.raw, label);
    }
}

#[test]
fn chd_cdi_ready_can_omit_the_initial_150_frames() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ready.chd");
    let mut units = vec![[0; BIN + 96]; 2104];
    let mut label = cdi_label_sector();
    top_disc::mode2::scramble(&mut label);
    units[16][..BIN].copy_from_slice(&label);
    chd_fixture::synthetic_with_data(
        &path,
        &[
            "TRACK:1 TYPE:AUDIO SUBTYPE:NONE FRAMES:2101 PREGAP:2100 PGTYPE:VMODE2_RAW PGSUB:NONE POSTGAP:0",
        ],
        units.as_flattened(),
    );
    let (disc, evidence) = open_and_scan_legacy(&path);
    assert_eq!(
        evidence.identification,
        DiscIdentification::Identified(DiscFamily::Cdi)
    );
    assert!(evidence.cdi.ready);
    assert_eq!(
        disc.cdi_media().unwrap().lead_in().disc_type,
        Some(top_disc::DiscType::Standard)
    );
    let toc = disc.toc();
    let track = toc.layout().unwrap().track(1).unwrap();
    assert_eq!((track.stored_start, track.index_one), (150, 2250));
    let mut frame = Frame::default();
    assert_eq!(
        toc.read_raw(0, &mut frame).unwrap(),
        CdRawStatus::Unavailable
    );
    assert_eq!(toc.read_raw(166, &mut frame).unwrap(), CdRawStatus::Stored);
    assert_eq!(frame.raw, label);
}

#[test]
fn chd_import_resolves_mode2_and_applies_sbi_after_subcode_normalization() {
    use top_disc::subchannel::SubQ;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mode2.chd");
    let mut units = vec![[0; BIN + 96]; 20];
    units[16][..BIN].copy_from_slice(&cdi_label_sector());
    chd_fixture::synthetic_with_data(
        &path,
        &[
            "TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:20 PREGAP:0 PGTYPE:MODE2_RAW PGSUB:NONE POSTGAP:0",
        ],
        units.as_flattened(),
    );
    let (base, evidence) = open_and_scan_legacy(&path);
    assert_eq!(
        evidence.identification,
        DiscIdentification::Identified(DiscFamily::Cdi)
    );

    std::fs::write(
        path.with_extension("sbi"),
        b"SBI\0\x00\x02\x01\x02\x00\x00\x07",
    )
    .unwrap();
    let (patched, evidence_with_sidecar) = open_and_scan_legacy(&path);
    assert_eq!(evidence, evidence_with_sidecar);
    assert_ne!(base.fingerprint(), patched.fingerprint());
    let mut frame = Frame::default();
    patched.toc().read_normalized(151, &mut frame).unwrap();
    assert_eq!(&SubQ::unpack(&frame.subcode).0[3..6], &[0, 0, 7]);
    assert_eq!(
        patched
            .manifest()
            .sidecar
            .as_ref()
            .unwrap()
            .frames()
            .collect::<Vec<_>>(),
        [151]
    );
}

#[test]
fn sidecar_changes_only_listed_q_and_binds_import_identity() {
    use top_disc::subchannel::{SidecarKind, SubQ};

    let dir = tempfile::tempdir().unwrap();
    let cue = dir.path().join("sidecar.cue");
    let sbi = cue.with_extension("SBI");
    let lsd = cue.with_extension("lsd");
    let options = ImportOptions::new();
    let streaming = StreamOptions {
        cache_dir: Some(dir.path().join("cache")),
        ..StreamOptions::default()
    };
    std::fs::write(dir.path().join("data.bin"), [[0; BLOCK]; 3].as_flattened()).unwrap();
    std::fs::write(
        &cue,
        "FILE \"data.bin\" BINARY\nTRACK 01 MODE1/2048\nINDEX 01 00:00:00\n",
    )
    .unwrap();
    let reopen = || stream_disc(&cue, &options, &streaming);
    let base = reopen().unwrap();
    assert!(base.manifest().sidecar.is_none());
    let mut original = Frame::default();
    base.toc().read_normalized(151, &mut original).unwrap();

    let q = SubQ([0x41, 1, 1, 0, 0, 7, 0, 0, 2, 1, 0x80, 0x15]);
    let mut record = vec![0, 2, 1];
    record.extend(q.0);
    std::fs::write(&lsd, record).unwrap();
    let repaired = reopen().unwrap();
    let resident = import_cue(&cue, &options).unwrap();
    let probe = probe_disc_file(&cue, &options).unwrap();
    assert_eq!(probe.fingerprint, None);
    assert_eq!(resident.fingerprint(), repaired.fingerprint());
    assert_eq!(resident.toc().media_digest(), repaired.toc().media_digest());
    assert_ne!(base.fingerprint(), repaired.fingerprint());
    let mark = repaired.manifest().sidecar.as_ref().unwrap();
    assert_eq!(mark.kind(), SidecarKind::Lsd);
    assert_eq!(mark.frames().collect::<Vec<_>>(), [151]);
    for absolute in 0..153 {
        let mut a = Frame::default();
        let mut b = Frame::default();
        base.toc().read_normalized(absolute, &mut a).unwrap();
        repaired.toc().read_normalized(absolute, &mut b).unwrap();
        assert_eq!(a.raw, b.raw);
        assert_eq!(
            resident.toc().sectors()[absolute as usize].subcode,
            b.subcode
        );
        if absolute == 151 {
            q.pack(&mut a.subcode);
        }
        assert_eq!(a.subcode, b.subcode);
    }

    std::fs::write(&sbi, b"SBI\0\x00\x02\x01\x02\x00\x00\x07").unwrap();
    assert_eq!(
        reopen().err().unwrap().kind(),
        top_content::ErrorKind::AmbiguousMember,
    );
    std::fs::remove_file(&lsd).unwrap();
    let sbi_disc = reopen().unwrap();
    let mark = sbi_disc.manifest().sidecar.as_ref().unwrap();
    assert_eq!(mark.kind(), SidecarKind::Sbi);
    assert_eq!(mark.frames().collect::<Vec<_>>(), [151]);
    let mut frame = Frame::default();
    sbi_disc.toc().read_normalized(151, &mut frame).unwrap();
    assert_eq!(&SubQ::unpack(&frame.subcode).0[3..6], &[0, 0, 7]);
    assert_ne!(sbi_disc.fingerprint(), repaired.fingerprint());
    std::fs::remove_file(&sbi).unwrap();

    let mut identical = vec![0, 2, 1];
    identical.extend(SubQ::unpack(&original.subcode).0);
    std::fs::write(&lsd, identical).unwrap();
    let marked = reopen().unwrap();
    assert_eq!(marked.toc().media_digest(), base.toc().media_digest());
    assert_ne!(marked.fingerprint(), base.fingerprint());
    std::fs::remove_file(&lsd).unwrap();
    assert_eq!(reopen().unwrap().fingerprint(), base.fingerprint());
    std::fs::write(
        cue.with_file_name("data.lsd"),
        [0, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    )
    .unwrap();
    let fallback = reopen().unwrap();
    assert_eq!(
        fallback.manifest().sidecar.as_ref().unwrap().kind(),
        SidecarKind::Lsd
    );
    assert_ne!(fallback.fingerprint(), base.fingerprint());

    std::fs::write(
        cue.with_file_name("data.lsd"),
        [0, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    )
    .unwrap();
    assert_eq!(
        reopen().err().unwrap().kind(),
        top_content::ErrorKind::InvalidTimeline,
    );
}

#[test]
fn marty_boot_evidence_is_local_to_sector_zero_and_keeps_other_candidates() {
    use DiscFamily::{Marty, NeoGeoCd};
    use DiscIdentification::{Ambiguous, Identified, Unidentified};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.iso");
    let probe = |sectors: &[[u8; BLOCK]]| {
        std::fs::write(&path, sectors.as_flattened()).unwrap();
        let options = ImportOptions::new();
        let disc = stream_disc(&path, &options, &StreamOptions::default()).unwrap();
        let listed = probe_disc_file(&path, &options).unwrap();
        assert_eq!(listed.evidence, identify_disc(Some(&disc)).unwrap());
        listed.evidence.identification
    };
    let mut sectors = vec![[0; BLOCK]; 32];
    sectors[1][..4].copy_from_slice(b"IPL4");
    sectors[0][32..36].copy_from_slice(b"IPL4");
    assert_eq!(probe(&sectors), Unidentified);
    for offset in [0, 3] {
        sectors[0].fill(0);
        sectors[0][offset..offset + 4].copy_from_slice(b"IPL4");
        assert_eq!(probe(&sectors), Identified(Marty));
    }
    let mut mixed = boot_volume();
    mixed[0][..4].copy_from_slice(b"IPL4");
    assert_eq!(
        probe(&mixed),
        Ambiguous {
            candidates: DiscCandidates::pair(NeoGeoCd, Marty)
        }
    );
}

#[test]
fn marty_playlist_order_and_auxiliary_floppy_have_distinct_identities() {
    use top_content::{floppy::read_floppies, marty::Title, read_disc_playlist};

    let dir = tempfile::tempdir().unwrap();
    let paths = ["boot.iso", "two.iso", "three.iso", "other.iso"].map(|file| dir.path().join(file));
    let mut disc = vec![0; 32 * BLOCK];
    disc[..4].copy_from_slice(b"IPL4");
    std::fs::write(&paths[0], &disc).unwrap();
    disc.fill(0);
    std::fs::write(&paths[1], &disc).unwrap();
    disc[BLOCK] = 3;
    std::fs::write(&paths[2], &disc).unwrap();
    disc[..14].copy_from_slice(b"SEGADISCSYSTEM");
    std::fs::write(&paths[3], &disc).unwrap();
    let playlist = dir.path().join("title.m3u");
    std::fs::write(&playlist, "# Disc set\nboot.iso\ntwo.iso\nthree.iso\n").unwrap();
    let identify = |members: &[std::path::PathBuf]| {
        Title::discs(members, &ImportOptions::new(), &StreamOptions::default())
    };
    let mut members = read_disc_playlist(&playlist).unwrap();
    let title = identify(&members).unwrap();
    let content = title.content(None);
    assert_eq!(content.profile.key(), "fujitsu.marty");
    assert_eq!(content.media.len(), 3);
    assert_eq!(title.key(), content.set_key("marty"));
    assert!(
        identify(&members[..1])
            .unwrap()
            .key()
            .starts_with("marty-disc-")
    );
    members.swap(1, 2);
    assert_ne!(title.key(), identify(&members).unwrap().key());
    let floppy = read_floppies(&vec![0; 1_261_568], true).unwrap().remove(0);
    assert!(Title::floppy(&floppy).is_none());
    let with_disk = title.content(Some(&floppy));
    assert_eq!(with_disk.media[..3], content.media);
    assert_eq!(with_disk.media[3], floppy.medium);
    assert_ne!(with_disk.digest(), content.digest());
    assert!(identify(&[]).is_err());
    assert!(identify(&members[1..]).is_err());
    members.push(paths[3].clone());
    assert!(identify(&members).is_err());
    members[3] = members[1].clone();
    assert!(identify(&members).is_err());
}

#[test]
fn pippin_scan_and_open_require_bootable_hfs_with_a_bounded_trailer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unlabelled.iso");
    let mut sectors = vec![[0; BLOCK]; 32];
    sectors[0][..4].copy_from_slice(b"ER\x08\x00");
    write_be_u32(&mut sectors[0], 4, 32);
    let entry = &mut sectors[1];
    entry[..2].copy_from_slice(b"PM");
    write_be_u32(entry, 4, 1);
    write_be_u32(entry, 8, 2);
    write_be_u32(entry, 12, 30);
    entry[48..57].copy_from_slice(b"Apple_HFS");
    sectors[2][1024..1026].copy_from_slice(b"BD");
    sectors[2][1060..1065].copy_from_slice(b"\x04Test");
    for (boot, block, length, matches) in [
        (true, 0, 0, false),
        (false, 4, 144, false),
        (true, 4, 143, false),
        (true, 120, 144, false),
        (true, 4, 144, true),
    ] {
        sectors[2][..2].copy_from_slice(if boot { b"LK" } else { b"XX" });
        write_be_u32(&mut sectors[2], 1528, block);
        write_be_u32(&mut sectors[2], 1532, length);
        std::fs::write(&path, sectors.as_flattened()).unwrap();
        let (_, found) = open_and_scan_legacy(&path);
        if matches {
            assert_eq!(
                found.identification,
                DiscIdentification::Identified(DiscFamily::Pippin)
            );
            assert_eq!(found.pippin.unwrap().name, b"Test");
        } else {
            assert_eq!(found.identification, DiscIdentification::Unidentified);
            assert!(found.pippin.is_none());
        }
    }

    // The HFS headers and a valid ISO root can coexist on a hybrid.
    let iso = boot_volume();
    sectors[PVD..iso.len()].copy_from_slice(&iso[PVD..]);
    std::fs::write(&path, sectors.as_flattened()).unwrap();
    let (_, found) = open_and_scan_legacy(&path);
    assert_eq!(
        found.identification,
        DiscIdentification::Ambiguous {
            candidates: DiscCandidates::pair(DiscFamily::NeoGeoCd, DiscFamily::Pippin),
        }
    );
    assert!(found.pippin.is_some());

    // The CD-i bridge label and PlayStation boot files share one ISO
    // descriptor. Neither should displace the independent HFS evidence.
    let mut bridge = playstation_volume();
    bridge[PVD][8..25].copy_from_slice(b"CD-RTOS CD-BRIDGE");
    sectors[PVD..bridge.len()].copy_from_slice(&bridge[PVD..]);
    std::fs::write(&path, sectors.as_flattened()).unwrap();
    let (_, found) = open_and_scan_legacy(&path);
    assert_eq!(
        found.identification,
        DiscIdentification::Ambiguous {
            candidates: DiscCandidates::from_slice(&[
                DiscFamily::Cdi,
                DiscFamily::PlayStation,
                DiscFamily::Pippin,
            ]),
        }
    );
    assert!(found.cdi.bridge);
    assert_eq!(found.pippin.unwrap().name, b"Test");
}
