// SPDX-License-Identifier: MPL-2.0
#[path = "../../../testroms/ngcd/boot_volume.rs"]
mod boot_volume;

use boot_volume::{BLOCK, IPL, PVD, boot_volume};
use top_content::{
    DiscFamily, DiscIdentification, ImportOptions, IsoDiagnostic, StreamOptions, identify_disc,
    probe_disc_file, stream_disc,
};

#[test]
fn resolves_ipl_and_sega_evidence_from_admitted_track_one() {
    use DiscFamily::{NeoGeoCd, Sega};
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
            candidates: [Sega, NeoGeoCd]
        }
    );
    assert_eq!(dual.identification.select(None), None);
    for family in [Sega, NeoGeoCd] {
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
    assert_eq!(
        empty.identification.select(Some(DiscFamily::NeoGeoCd)),
        Some(DiscFamily::NeoGeoCd)
    );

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
                candidates: [DiscFamily::Sega, DiscFamily::NeoGeoCd]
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
    for (frame, user) in raw.as_chunks_mut::<2352>().0.iter_mut().zip(sectors) {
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
    assert!(matches!(
        evidence.identification,
        DiscIdentification::Ambiguous { .. }
    ));
    assert_eq!(evidence, identify_disc(Some(&disc)).unwrap());
}
