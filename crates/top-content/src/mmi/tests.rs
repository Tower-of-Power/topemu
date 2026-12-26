// SPDX-License-Identifier: MPL-2.0

use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use top_core::{Frame, FrameSource, SectorKind};
use top_mmi_synth::broken::BrokenVariant;
use top_mmi_synth::vbi::{FieldVbi, SPEC_VBI_ROWS, VBI_CAV_STOP, VbiRowPattern, paint_vbi_row};
use top_mmi_synth::video::{PictureParams, synthesize_picture_rgb24};
use top_mmi_synth::zip64::{CompressionMethod, EntryOptions, Zip64Writer};
use top_mmi_synth::{
    FullLengthOptions, MmiSpec, build_broken_mmi_bytes, build_mmi_bytes, write_full_length_mmi,
    write_mmi_to_path,
};

use super::{
    DiscFormat, ErrorKind, MediaInfo, MmiSet, SideManifest, VbiEntry, VbiField, decode, manifest,
    qoi2,
};
use crate::disc::{self, ImportOptions, ResidentDisc};

fn open_fixture(dir: &Path, spec: &MmiSpec) -> MmiSet {
    let file = tempfile::Builder::new()
        .suffix(".mmi")
        .tempfile_in(dir)
        .unwrap();
    write_mmi_to_path(file.path(), spec).unwrap();
    MmiSet::open(file.path(), dir).unwrap()
}

fn open_bytes(bytes: &[u8]) -> Result<MmiSet, super::MmiError> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("case.mmi");
    std::fs::write(&path, bytes).unwrap();
    MmiSet::open(&path, dir.path())
}

fn error(result: Result<MmiSet, super::MmiError>) -> super::MmiError {
    match result {
        Ok(_) => panic!("expected MMI admission failure"),
        Err(error) => error,
    }
}

#[test]
fn compact_cav_has_streaming_digital_and_aligned_analog() {
    let dir = tempfile::tempdir().unwrap();
    let spec = MmiSpec::compact_cav();
    let path = dir.path().join("fixture.mmi");
    let report = write_mmi_to_path(&path, &spec).unwrap();
    let mmi = MmiSet::open(&path, dir.path()).unwrap();
    let side = mmi.side(None).unwrap();
    let expected = &report.sides[0];
    assert_eq!(side.format, DiscFormat::Cav);
    assert_eq!(side.name, expected.name);
    assert_eq!(side.video.regions().total(), Some(15));
    assert_eq!(side.video.dimensions(), (160, 120));
    check_pictures(side, &spec.sides[0]);
    assert_eq!(
        side.vbi_table_hash(),
        [
            0xba, 0x1c, 0x5c, 0x82, 0x1a, 0x97, 0x36, 0xc2, 0x21, 0x07, 0xe7, 0x7d, 0x3c, 0x1a,
            0x64, 0xa9, 0x1f, 0x02, 0x7c, 0x3b, 0xeb, 0x4b, 0x30, 0x9e, 0x86, 0x7e, 0x43, 0xea,
            0xe4, 0x9a, 0x81, 0xa5,
        ]
    );
    assert_eq!(side.analog.skip_pairs(), 4414);
    assert_eq!(side.analog.real_pairs(), expected.raw_audio_active_pairs);
    assert_eq!(
        side.analog.groups(),
        u64::from(expected.digital_lead_out_aba)
    );
    assert_eq!(side.digital.lead_out(), expected.digital_lead_out_aba);
    assert!(side.digital.sectors().is_empty());
    let tracks: Vec<_> = side
        .digital
        .tracks()
        .iter()
        .zip(&expected.track_toc)
        .map(|(track, (number, _, _))| (*number, track.start, track.index_one))
        .collect();
    assert_eq!(tracks, expected.track_toc);

    let mut group = [0; 2352];
    side.analog
        .source()
        .read_exact_at(side.analog.skip_pairs() * 4, &mut group)
        .unwrap();
    let mut hash = Sha256::new();
    hash.update(group);
    hash.update([0; 96]);
    for index in 1..side.analog.groups() {
        side.analog
            .source()
            .read_exact_at((side.analog.skip_pairs() + index * 588) * 4, &mut group)
            .unwrap();
        hash.update(group);
        hash.update([0; 96]);
    }
    let digest: [u8; 32] = hash.finalize().into();
    assert_eq!(side.analog.media_digest(), digest);

    // Independently have the ordinary CUE path normalize all of the same inputs.
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    let native_dir = dir.path().join("native");
    for member in &side.digital_members {
        let destination = native_dir.join(&member.name);
        std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
        let mut bytes = Vec::new();
        zip.by_name(&member.name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        std::fs::write(destination, bytes).unwrap();
    }
    let ordinary: ResidentDisc = disc::import_cue(
        &native_dir.join(&expected.cue_member),
        &ImportOptions::new(),
    )
    .unwrap();
    assert_eq!(MediaInfo::probe(&path).unwrap().name, mmi.name);
    assert_eq!(side.digital.layout(), ordinary.toc().layout());
    assert_eq!(side.digital.fingerprint(), Some(ordinary.fingerprint()));
    assert_eq!(ordinary.manifest().provenance.schema, disc::CANON_SCHEMA);
    assert_eq!(side.digital.media_digest(), ordinary.toc().media_digest());
    let embedded_evidence = side.digital.evidence().unwrap();
    let ordinary_evidence = ordinary.toc().evidence().unwrap();
    assert_eq!(
        embedded_evidence.evidence_digest(),
        ordinary_evidence.evidence_digest()
    );
    let mut actual = Frame::default();
    let mut reference = Frame::default();
    for absolute in 0..side.digital.lead_out() {
        side.digital.read(absolute, &mut actual).unwrap();
        ordinary.toc().read(absolute, &mut reference).unwrap();
        assert_eq!(actual.kind, reference.kind);
        assert_eq!(actual.raw, reference.raw);
        assert_eq!(
            embedded_evidence.sector_evidence(absolute).unwrap(),
            ordinary_evidence.sector_evidence(absolute).unwrap()
        );
        assert_eq!(actual.subcode, reference.subcode);
    }
    assert!(
        side.digital
            .read(side.digital.lead_out(), &mut actual)
            .is_err()
    );
}

#[test]
fn sides_sort_by_sequence_and_selection_is_explicit() {
    let dir = tempfile::tempdir().unwrap();
    let spec = MmiSpec::two_side_reversed_cav_clv();
    let mmi = open_fixture(dir.path(), &spec);
    let cav = mmi.side(None).unwrap();
    let clv = mmi.side(Some(&spec.sides[0].name)).unwrap();
    assert_eq!((cav.sequence_no, cav.format), (1, DiscFormat::Cav));
    assert_eq!((clv.sequence_no, clv.format), (2, DiscFormat::Clv));
    assert_eq!(cav.analog.skip_pairs(), 4414);
    assert_eq!(clv.analog.skip_pairs(), 2942);
    assert_eq!(mmi.sides().len(), 2);
    assert_eq!(
        mmi.side(Some("unknown")).err().unwrap().kind(),
        ErrorKind::ManifestSide
    );
    assert_ne!(cav.identity(), clv.identity());
    for side in mmi.sides() {
        let authored = spec
            .sides
            .iter()
            .find(|authored| authored.sequence_no == side.sequence_no)
            .unwrap();
        let playback = check_pictures(side, authored);
        println!(
            "{}: indexed {} pictures in {:?} and decoded them for presentation in {:?}",
            side.name,
            side.video.picture_count(),
            side.vbi_indexing_time(),
            playback
        );
    }
    assert!(
        error_for_picture(cav, u32::MAX)
            .to_string()
            .contains("is outside")
    );
    let cav_spec = &spec.sides[1];
    let patterns = (0..cav_spec.video.regions.total())
        .map(|picture| cav_spec.video.effective_vbi(picture, cav_spec.disc_format));
    let mut fallback = false;
    let mut conflict = false;
    let mut field_b_stop = false;
    for (pattern, observed) in patterns.zip(cav.vbi_table.pictures()) {
        match (pattern.field_a.primary, pattern.field_a.secondary) {
            (
                VbiRowPattern::MalformedEqualLevels | VbiRowPattern::SubThreshold,
                VbiRowPattern::Code(code),
            ) => {
                assert_eq!(observed.field_a.code, code);
                fallback = true;
            }
            (VbiRowPattern::Code(primary), VbiRowPattern::Code(secondary))
                if primary != secondary =>
            {
                assert_eq!(observed.field_a.code, primary);
                assert!(!observed.field_a.stop);
                conflict = true;
            }
            _ => {}
        }
        if pattern.field_b.primary == VbiRowPattern::Code(VBI_CAV_STOP) && !observed.field_a.stop {
            assert!(observed.field_b.stop);
            field_b_stop = true;
        }
    }
    assert!(fallback && conflict && field_b_stop);
    let transferred = mmi.into_sides();
    assert_eq!(
        transferred
            .iter()
            .map(|side| side.sequence_no)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    let mut standalone_clv = MmiSpec::compact_cav();
    standalone_clv.sides[0].disc_format = top_mmi_synth::DiscFormat::Clv;
    assert_eq!(
        open_fixture(dir.path(), &standalone_clv)
            .side(None)
            .unwrap()
            .format,
        DiscFormat::Clv
    );
}

fn error_for_picture(side: &SideManifest, picture: u32) -> super::MmiError {
    let observed = decode(side, picture).unwrap_err();
    assert_eq!(observed.kind(), ErrorKind::VideoIndex);
    observed
}

fn check_pictures(side: &SideManifest, authored: &top_mmi_synth::SideSpec) -> Duration {
    let mut playback = Duration::ZERO;
    let dimensions = authored.video.dimensions;
    let count = authored.video.regions.total();
    assert_eq!(side.vbi_table.pictures().len(), count as usize);
    for picture in (0..count).rev() {
        let (region, region_local_index) = authored.video.regions.classify(picture);
        let pattern = authored.video.effective_vbi(picture, authored.disc_format);
        let expected = if authored.video.exercise_all_qoi2_opcodes_on_picture == Some(picture) {
            let mut rgb = top_mmi_synth::qoi2::build_opcode_exercise_rgb24(
                dimensions.width,
                dimensions.height,
            );
            if authored.video.has_vbi() {
                let stride = dimensions.width as usize * 3;
                for (line, row) in [
                    (SPEC_VBI_ROWS.field_a_primary, pattern.field_a.primary),
                    (SPEC_VBI_ROWS.field_a_secondary, pattern.field_a.secondary),
                    (SPEC_VBI_ROWS.field_b_primary, pattern.field_b.primary),
                    (SPEC_VBI_ROWS.field_b_secondary, pattern.field_b.secondary),
                ] {
                    let start = line as usize * stride;
                    paint_vbi_row(&mut rgb[start..start + stride], dimensions.width, row);
                }
            }
            rgb
        } else {
            synthesize_picture_rgb24(PictureParams {
                dimensions,
                side_no: authored.side_no,
                is_clv: authored.disc_format.is_clv(),
                qon_index: picture,
                region,
                region_local_index,
                vbi: pattern,
            })
        };
        let start = Instant::now();
        let actual = decode(side, picture).unwrap();
        playback += start.elapsed();
        assert_eq!(
            (actual.width, actual.height),
            (dimensions.width, dimensions.height)
        );
        // This checks the marker strips in both fields and every other pixel.
        assert!(
            actual.pixels.as_ref() == expected.as_slice(),
            "{} picture {picture}",
            side.name
        );
        let observed = side.vbi_table.pictures()[picture as usize];
        assert_eq!(
            observed.field_a,
            expected_field(side.format, VbiField::A, pattern.field_a)
        );
        assert_eq!(
            observed.field_b,
            expected_field(side.format, VbiField::B, pattern.field_b)
        );
    }
    playback
}

fn expected_field(format: DiscFormat, field: VbiField, expected: FieldVbi) -> VbiEntry {
    let code = [expected.primary, expected.secondary]
        .into_iter()
        .find_map(|pattern| {
            if let VbiRowPattern::Code(code) = pattern {
                Some(code)
            } else {
                None
            }
        })
        .unwrap_or(0);
    VbiEntry {
        field,
        code,
        valid: code != 0,
        stop: code == VBI_CAV_STOP && format == DiscFormat::Cav,
    }
}

#[test]
fn qoi2_uses_initial_run_slots_preserves_alpha_and_wraps_deltas() {
    let decode_pixels = |opcodes: &[u8], count| {
        let mut pixels = Vec::new();
        assert!(
            qoi2::decode(opcodes, count, |range, colour| {
                assert_eq!(pixels.len(), range.start);
                pixels.resize(range.end, colour);
            })
            .is_ok()
        );
        pixels
    };
    // Q5. Both run forms populate slot 53, so the subsequent RGB pixel
    // retains alpha 255 and hashes to slot 56 rather than slot 3.
    for (opcode, repetitions) in [(0xc0, 1), (0xe0, 64)] {
        let actual = decode_pixels(&[opcode, 0x35, 0xfc, 1, 0, 0, 0x38], repetitions + 3);
        let mut expected = vec![[0, 0, 0]; repetitions + 1];
        expected.extend([[1, 0, 0], [1, 0, 0]]);
        assert_eq!(actual, expected);
    }
    // Explicit alpha 9 binds the RGBA literal to slot 1 and the RGB literal to slot 5.
    assert_eq!(
        decode_pixels(&[0x6a, 5, 6, 7, 9, 1, 0xfc, 1, 2, 3, 5], 4),
        [[5, 6, 7], [5, 6, 7], [1, 2, 3], [1, 2, 3]]
    );
    assert_eq!(
        decode_pixels(&[0xfd, 1, 0, 0, 2, 0, 0, 0x38, 0x3b], 4),
        [[1, 0, 0], [2, 0, 0], [1, 0, 0], [2, 0, 0]]
    );
    assert_eq!(
        decode_pixels(&[0x40, 0xbf, 0xff], 2),
        [[254, 254, 254], [36, 29, 36]]
    );
}

#[test]
fn member_compression_reordering_and_paths_do_not_change_identity() {
    let dir = tempfile::tempdir().unwrap();
    let mut spec = MmiSpec::compact_cav();
    let first = open_fixture(dir.path(), &spec);
    spec.archive.force_zip64 = true;
    spec.archive.reverse_entry_order = true;
    spec.archive.non_video_compression = Some(CompressionMethod::Deflate);
    spec.sides[0].dir_prefix = "renamed/directory".into();
    spec.sides[0].digital.cue_subpath = "other/nested/input.cue".into();
    let second = open_fixture(dir.path(), &spec);
    assert_ne!(first.manifest.sha256, second.manifest.sha256);
    second.verify_identity(first.identity()).unwrap();
    let side = second.side(None).unwrap();
    side.verify_identity(first.side(None).unwrap().identity())
        .unwrap();
    assert!(side.digital.sectors().is_empty());
    side.digital.read(150, &mut Frame::default()).unwrap();
    assert_eq!(
        side.verify_identity([0; 32]).unwrap_err().kind(),
        ErrorKind::IdentityMismatch
    );
}

#[test]
fn unknown_bad_and_missing_parts_report_their_typed_diagnostics() {
    use BrokenVariant as B;
    use ErrorKind as E;
    let variants = [
        (
            B::UnknownStreamType {
                spelling: "AnalogSubcode".into(),
            },
            E::UnsupportedStream,
        ),
        (B::CompressedRawVideo, E::UnsupportedStream),
        (B::TruncatedQonIndex, E::VideoIndex),
        (B::MismatchedRegionCounts, E::VideoIndex),
        (B::BadCueReference, E::ArchiveMember),
        (B::MissingCueMember, E::ArchiveMember),
        (B::BadZipCrc, E::ArchiveMember),
        (B::ConflictingZipMetadata, E::ArchiveMember),
        (B::CaseCollisionMembers, E::ArchiveMember),
        (B::UnsafeMemberPath, E::ArchiveMember),
        (B::MissingMediaInfo, E::ManifestSide),
        (B::MalformedMediaInfoJson, E::ManifestSide),
        (B::DuplicateJsonKeys, E::ManifestSide),
        (
            B::WrongSystem {
                system: "Unsupported".into(),
            },
            E::ManifestSide,
        ),
        (B::EmptyMediaList, E::ManifestSide),
        (B::AmbiguousSideIdentity, E::ManifestSide),
        (B::WrongRedbookStreamName, E::UnsupportedStream),
        (B::InterframeQonHeader, E::UnsupportedStream),
        (B::InterframeQonPicture, E::UnsupportedStream),
        (B::BadQonMagic, E::VideoIndex),
        (B::OverlappingQonRecords, E::VideoIndex),
        (B::OutOfBoundsQonOffset, E::VideoIndex),
        (B::MisalignedRawAudio, E::AudioExtent),
        (B::ShortRawAudioLeadIn, E::AudioExtent),
        (B::ShortRawAudioActive, E::AudioExtent),
        (B::InvalidCueSyntax, E::DigitalLayout),
        (B::ZeroActiveVideoRegion, E::ManifestSide),
    ];
    for (variant, expected) in variants {
        let (bytes, _) = build_broken_mmi_bytes(&MmiSpec::compact_cav(), &variant).unwrap();
        let observed = error(open_bytes(&bytes));
        assert_eq!(observed.kind(), expected, "{variant:?}: {observed}");
        if matches!(variant, B::BadZipCrc) {
            assert_eq!(
                observed.archive_failure(),
                Some(super::ArchiveFailure::ChecksumMismatch)
            );
        }
        if matches!(variant, B::InvalidCueSyntax) {
            assert_eq!(
                observed.disc_error().unwrap().kind(),
                disc::ErrorKind::UnsupportedLayout
            );
        }
        let detail = observed.to_string();
        match variant {
            B::UnknownStreamType { .. } => assert!(detail.contains("AnalogSubcode"), "{detail}"),
            B::ConflictingZipMetadata => {
                assert!(detail.to_ascii_lowercase().contains("size"), "{detail}");
            }
            B::CaseCollisionMembers => {
                assert!(detail.contains("ambiguous ZIP member name"), "{detail}");
            }
            B::UnsafeMemberPath => assert!(detail.contains("unsafe ZIP member path"), "{detail}"),
            B::BadCueReference => assert!(
                detail.contains("CUE ") && detail.contains("missing ZIP member"),
                "{detail}"
            ),
            B::MissingCueMember => assert!(detail.contains("missing CUE member"), "{detail}"),
            _ => {}
        }
    }
}

#[test]
fn malformed_picture_payloads_fail_admission() {
    for variant in [
        BrokenVariant::TruncatedQoi2Picture,
        BrokenVariant::Qoi2RunPastEnd,
        BrokenVariant::Qoi2TrailingPayload,
    ] {
        let (bytes, _) = build_broken_mmi_bytes(&MmiSpec::compact_cav(), &variant).unwrap();
        let observed = error(open_bytes(&bytes));
        assert_eq!(
            observed.kind(),
            ErrorKind::PictureData,
            "{variant:?}: {observed}"
        );
        assert!(observed.to_string().contains("QON picture 0"));
    }
}

#[test]
fn qon_rejects_an_in_bounds_record_larger_than_the_raster_bound() {
    use top_mmi_synth::qon::{QonHeader, QonMutation, write_qon};

    let (base, report) = build_mmi_bytes(&MmiSpec::compact_cav()).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(base)).unwrap();
    let mut writer = Zip64Writer::new(std::io::Cursor::new(Vec::new()), false);
    let mut pictures = vec![Vec::new(); 15];
    pictures[0] = vec![0; 160 * 120 * 5 + 1];
    let mut oversized = Vec::new();
    write_qon(
        &mut oversized,
        QonHeader {
            width: 160,
            height: 120,
            channels: 3,
            colorspace: 0,
            flags: 0,
            picture_count: 15,
            duration_us: 33_367,
        },
        &pictures,
        QonMutation::None,
    )
    .unwrap();
    for index in 0..zip.len() {
        let mut member = zip.by_index(index).unwrap();
        let name = member.name().unwrap().into_owned();
        let mut data = Vec::new();
        let bytes = if name == report.sides[0].video_member {
            &oversized
        } else {
            member.read_to_end(&mut data).unwrap();
            &data
        };
        writer
            .add_bytes(&name, bytes, EntryOptions::stored())
            .unwrap();
    }
    let bytes = writer.finish().unwrap().into_inner();
    let observed = error(open_bytes(&bytes));
    assert_eq!(observed.kind(), ErrorKind::PictureData);
    assert!(observed.to_string().contains("exceeds 96000 bytes"));
}

#[test]
fn valid_primary_masks_secondary_cav_stop() {
    let mmi = open_bytes(
        &build_mmi_bytes(&MmiSpec::two_side_reversed_cav_clv())
            .unwrap()
            .0,
    )
    .unwrap();
    let field = mmi.sides()[0].vbi_table.pictures()[5].field_a;
    assert!(field.valid);
    assert_eq!(field.code, top_mmi_synth::vbi::vbi_cav_picture(3));
    assert!(!field.stop);
}

#[test]
fn clv_retains_a_cav_stop_code_without_marking_it_as_a_stop() {
    let mut spec = MmiSpec::two_side_reversed_cav_clv();
    spec.sides[0].video.vbi_overrides.insert(
        2,
        top_mmi_synth::vbi::PictureVbi {
            field_a: FieldVbi::primary_code(VBI_CAV_STOP),
            field_b: FieldVbi::empty(),
        },
    );
    let mmi = open_bytes(&build_mmi_bytes(&spec).unwrap().0).unwrap();
    let field = mmi.sides()[1].vbi_table.pictures()[2].field_a;
    assert_eq!(mmi.sides()[1].format, DiscFormat::Clv);
    assert_eq!(field.code, VBI_CAV_STOP);
    assert!(field.valid);
    assert!(!field.stop);
}

#[test]
fn manifest_uses_decimal_integer_tokens_and_optional_stream_declarations() {
    let (bytes, _) = build_mmi_bytes(&MmiSpec::compact_cav()).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut json = String::new();
    zip.by_name("MediaInfo.json")
        .unwrap()
        .read_to_string(&mut json)
        .unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let streams = value["media"][0]["streams"].as_array_mut().unwrap();
    for stream in streams {
        let stream = stream.as_object_mut().unwrap();
        stream.remove("format");
        stream.remove("channels");
    }
    value["media"][0]["format"] = "  reference-CLV  ".into();
    let json = value.to_string();
    assert_eq!(
        manifest::parse(json.as_bytes()).unwrap().sides[0].format,
        DiscFormat::Clv
    );
    for token in [r#""1""#, "-0", "-1", "+1", "1.0", "1e0", "2147483648"] {
        let wrong = json.replace(r#""sequenceNo":1"#, &format!(r#""sequenceNo":{token}"#));
        assert_ne!(wrong, json);
        assert_eq!(
            manifest::parse(wrong.as_bytes()).err().unwrap().kind(),
            ErrorKind::ManifestSide,
            "{token}"
        );
    }
    let nested_duplicate = json.replace(
        r#""sequenceNo":1"#,
        r#""ignored":{"x":1,"x":2},"sequenceNo":1"#,
    );
    assert_eq!(
        manifest::parse(nested_duplicate.as_bytes())
            .err()
            .unwrap()
            .kind(),
        ErrorKind::ManifestSide
    );
}

fn with_extra_member(name: &str, data: &[u8], options: EntryOptions) -> (Vec<u8>, MmiSet) {
    let (base, _) = build_mmi_bytes(&MmiSpec::compact_cav()).unwrap();
    let original = open_bytes(&base).unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(base)).unwrap();
    let mut writer = Zip64Writer::new(std::io::Cursor::new(Vec::new()), false);
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        writer
            .add_bytes(&entry.name().unwrap(), &bytes, EntryOptions::stored())
            .unwrap();
    }
    writer.add_bytes(name, data, options).unwrap();
    (writer.finish().unwrap().into_inner(), original)
}

#[test]
fn unreferenced_members_get_structure_checks_but_no_payload_crc() {
    let mut options = EntryOptions::stored();
    options.corrupt_crc = true;
    let (bytes, original) = with_extra_member("extra.bin", b"extra", options);
    open_bytes(&bytes)
        .unwrap()
        .verify_identity(original.identity())
        .unwrap();
    let (unsafe_path, _) = with_extra_member("../unreferenced", b"extra", EntryOptions::stored());
    assert_eq!(
        error(open_bytes(&unsafe_path)).kind(),
        ErrorKind::ArchiveMember
    );
}

#[test]
fn malformed_zip64_footer_bounds_fail_admission() {
    let mut spec = MmiSpec::compact_cav();
    spec.archive.force_zip64 = true;
    let (bytes, _) = build_mmi_bytes(&spec).unwrap();
    let footer = bytes
        .windows(4)
        .rposition(|window| window == b"PK\x06\x06")
        .unwrap();
    for field in [4, 40, 48] {
        let mut bad = bytes.clone();
        bad[footer + field..footer + field + 8].copy_from_slice(&u64::MAX.to_le_bytes());
        let observed = open_bytes(&bad)
            .err()
            .unwrap_or_else(|| panic!("admitted a bad ZIP64 field at {field}"));
        assert_eq!(observed.kind(), ErrorKind::ArchiveMember);
    }
}

#[test]
fn legacy_directory_size_uses_the_metadata_limit() {
    let (mut bytes, _) = build_mmi_bytes(&MmiSpec::compact_cav()).unwrap();
    let footer = bytes.len() - 22;
    assert_eq!(&bytes[footer..footer + 4], b"PK\x05\x06");
    let declared_size = u32::try_from(disc::METADATA_CAP + 1).unwrap();
    bytes[footer + 12..footer + 16].copy_from_slice(&declared_size.to_le_bytes());
    let observed = error(open_bytes(&bytes));
    assert_eq!(observed.kind(), ErrorKind::ArchiveMember);
    assert!(
        observed
            .to_string()
            .contains("central directory exceeds the metadata limit")
    );
}

#[test]
fn footer_search_ignores_invalid_footer_signatures_inside_a_comment() {
    let (bytes, _) = build_mmi_bytes(&MmiSpec::compact_cav()).unwrap();
    let original = open_bytes(&bytes).unwrap();
    let mut false_footer = [0; 22];
    false_footer[..4].copy_from_slice(b"PK\x05\x06");
    for comment in [
        false_footer.as_slice(),
        &[false_footer.as_slice(), b"suffix"].concat(),
    ] {
        let mut archive = bytes.clone();
        let footer = archive.len() - 22;
        assert_eq!(&archive[footer..footer + 4], b"PK\x05\x06");
        archive[footer + 20..footer + 22]
            .copy_from_slice(&u16::try_from(comment.len()).unwrap().to_le_bytes());
        archive.extend_from_slice(comment);
        open_bytes(&archive)
            .unwrap()
            .verify_identity(original.identity())
            .unwrap();
    }
}

fn zip_entry_headers(bytes: &[u8], name: &str) -> (usize, usize) {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let entry = zip.by_name(name).unwrap();
    (
        usize::try_from(entry.header_start()).unwrap(),
        usize::try_from(entry.central_header_start()).unwrap(),
    )
}

#[test]
fn encrypted_entry_is_rejected_even_when_unreferenced() {
    let (mut bytes, _) = with_extra_member("extra.bin", b"extra", EntryOptions::stored());
    let (local, central) = zip_entry_headers(&bytes, "extra.bin");
    bytes[local + 6] |= 1;
    bytes[central + 8] |= 1;
    let observed = error(open_bytes(&bytes));
    assert_eq!(observed.kind(), ErrorKind::ArchiveMember);
    assert_eq!(
        observed.archive_failure(),
        Some(super::ArchiveFailure::Encryption)
    );
}

// Change only declared lengths. The deflated data remains a small ordinary
// fixture so this regression cannot generate a large payload.
fn change_declared_deflate_size(bytes: &mut [u8], (local, central): (usize, usize), size: u32) {
    assert_eq!(&bytes[local + 8..local + 10], &8u16.to_le_bytes());
    assert_eq!(
        bytes[local + 6] & 8,
        0,
        "fixture must write sizes in the local header"
    );
    bytes[local + 22..local + 26].copy_from_slice(&size.to_le_bytes());
    bytes[central + 24..central + 28].copy_from_slice(&size.to_le_bytes());
}

#[test]
fn oversized_declared_raw_audio_is_rejected_before_deflate() {
    let mut spec = MmiSpec::compact_cav();
    spec.archive.force_zip64 = false;
    spec.archive.non_video_compression = Some(CompressionMethod::Deflate);
    let (mut bytes, report) = build_mmi_bytes(&spec).unwrap();
    let side = &report.sides[0];
    let headers = zip_entry_headers(&bytes, &side.raw_audio_member);
    let max_audio_bytes =
        4 * (side.raw_audio_spec_skip_pairs + u64::from(disc::LEAD_OUT_LIMIT) * 588);
    change_declared_deflate_size(
        &mut bytes,
        headers,
        u32::try_from(max_audio_bytes + 4).unwrap(),
    );
    let observed = error(open_bytes(&bytes));
    assert_eq!(observed.kind(), ErrorKind::AudioExtent, "{observed}");
    assert!(
        observed
            .to_string()
            .contains(&format!("exceeds {max_audio_bytes} bytes"))
    );
}

#[test]
fn oversized_aggregate_binary_extent_is_rejected_before_the_first_deflate() {
    let mut spec = MmiSpec::compact_cav();
    spec.sides[0].digital.bin_layout = top_mmi_synth::digital::BinLayout::PerTrackBins;
    spec.archive.force_zip64 = false;
    spec.archive.non_video_compression = Some(CompressionMethod::Deflate);
    let (mut bytes, report) = build_mmi_bytes(&spec).unwrap();
    let bins: Vec<_> = report
        .entries
        .iter()
        .filter(|entry| {
            Path::new(&entry.name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
        })
        .map(|entry| zip_entry_headers(&bytes, &entry.name))
        .collect();
    assert_eq!(bins.len(), 2);
    let total_limit = disc::EmbeddedCue::MAX_MEMBER_BYTES;
    let declared = u32::try_from(total_limit / 2 + 1).unwrap();
    for headers in bins {
        change_declared_deflate_size(&mut bytes, headers, declared);
    }
    let observed = error(open_bytes(&bytes));
    assert_eq!(observed.kind(), ErrorKind::DigitalLayout, "{observed}");
    assert_eq!(
        observed.disc_error().unwrap().kind(),
        disc::ErrorKind::BoundExceeded
    );
    assert!(observed.to_string().contains(&format!(
        "total BINARY length {} exceeds {total_limit} bytes",
        u64::from(declared) * 2
    )));
}

#[test]
fn unsupported_zip_compression_is_distinct_from_a_bad_payload() {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Bzip2);
    zip.start_file("unused.txt", options).unwrap();
    zip.write_all(b"unused").unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    let observed = error(open_bytes(&bytes));
    assert_eq!(observed.kind(), ErrorKind::ArchiveMember);
    assert_eq!(
        observed.archive_failure(),
        Some(super::ArchiveFailure::UnsupportedCompression)
    );
}

#[test]
fn effective_subcode_changes_identity_and_is_delivered_as_packed_symbols() {
    let spec = MmiSpec::compact_cav();
    let (_, report) = build_mmi_bytes(&spec).unwrap();
    let cue = Path::new(&report.sides[0].cue_member);
    let mut channels = [0; 96];
    channels[0] = 0x80;
    channels[12] = 0x40;
    channels[84 + 11] = 1;
    let (bytes, original) = with_extra_member(
        &cue.with_extension("sub").to_string_lossy(),
        &channels,
        EntryOptions::stored(),
    );
    let with_sub = open_bytes(&bytes).unwrap();
    let side = with_sub.side(None).unwrap();
    assert_eq!(
        with_sub
            .verify_identity(original.identity())
            .unwrap_err()
            .kind(),
        ErrorKind::IdentityMismatch
    );
    assert_ne!(
        side.digital.fingerprint(),
        original.side(None).unwrap().digital.fingerprint()
    );
    assert_ne!(
        side.digital.media_digest(),
        original.side(None).unwrap().digital.media_digest()
    );
    let mut expected = [0; 96];
    expected[0] = 0x80;
    expected[1] = 0x40;
    expected[95] = 1;
    let mut frame = Frame::default();
    let mut base = Frame::default();
    side.digital.read(150, &mut frame).unwrap();
    assert_eq!(frame.subcode, expected);
    for absolute in [149, 151] {
        side.digital.read(absolute, &mut frame).unwrap();
        original
            .side(None)
            .unwrap()
            .digital
            .read(absolute, &mut base)
            .unwrap();
        assert_eq!(frame.subcode, base.subcode);
    }
    let (bytes, _) = with_extra_member(
        &cue.with_extension("sbi").to_string_lossy(),
        b"SBI\0",
        EntryOptions::stored(),
    );
    assert_eq!(
        error(open_bytes(&bytes)).disc_error().unwrap().kind(),
        disc::ErrorKind::UnsupportedFormat
    );
}

#[test]
fn analog_read_uses_aba_zero_and_the_ramp_across_group_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let spec = MmiSpec::compact_cav();
    let mmi = open_fixture(dir.path(), &spec);
    let analog = &mmi.side(None).unwrap().analog;
    let pattern = spec.sides[0].raw_audio.pattern;
    assert_eq!(analog.skip_pairs(), 3 * 44_100 * 1001 / 30_000);
    let mut frame = Frame::default();
    let sample = |frame: &Frame, pair: usize| {
        let at = pair * 4;
        (
            i16::from_le_bytes([frame.raw[at], frame.raw[at + 1]]),
            i16::from_le_bytes([frame.raw[at + 2], frame.raw[at + 3]]),
        )
    };
    for aba in [0u32, 1, 150] {
        analog.read(aba, &mut frame).unwrap();
        assert_eq!(frame.kind, SectorKind::Audio);
        assert_eq!(frame.subcode, [0; 96]);
        for pair in [0, 1, 587] {
            assert_eq!(
                sample(&frame, pair),
                pattern.sample_at(u64::from(aba) * 588 + pair as u64)
            );
        }
    }
    analog.read_aba(-1, &mut frame).unwrap();
    assert_eq!(frame.raw, [0; 2352]);
    assert_eq!(frame.subcode, [0; 96]);
    assert_eq!(frame.kind, SectorKind::Audio);
    frame.raw.fill(0x5a);
    let end = u32::try_from(analog.groups()).unwrap();
    assert_eq!(analog.read(end, &mut frame).unwrap_err().frame, end);
    assert_eq!(frame.raw, [0x5a; 2352]);
}

#[test]
fn analog_coverage_counts_final_padding() {
    let dir = tempfile::tempdir().unwrap();
    let mut spec = MmiSpec::compact_cav();
    let (_, report) = build_mmi_bytes(&spec).unwrap();
    let needed = u64::from(report.sides[0].digital_lead_out_aba) * 588;
    spec.sides[0].raw_audio.active_pairs = Some(needed - 587);
    let mmi = open_fixture(dir.path(), &spec);
    let side = mmi.side(None).unwrap();
    assert_eq!(side.analog.real_pairs(), needed - 587);
    assert_eq!(side.analog.tail_silence_pairs(), 587);
    assert_eq!(side.analog.groups() * 588, needed);
    let mut last = Frame::default();
    let end = u32::try_from(side.analog.groups()).unwrap();
    side.analog.read(end - 1, &mut last).unwrap();
    let (left, right) = spec.sides[0].raw_audio.pattern.sample_at(needed - 588);
    assert_eq!(last.raw[..2], left.to_le_bytes());
    assert_eq!(last.raw[2..4], right.to_le_bytes());
    assert!(last.raw[4..].iter().all(|&byte| byte == 0));
    assert_eq!(last.subcode, [0; 96]);
    let mut expected = Sha256::new();
    let mut group = Frame::default();
    for aba in 0..end - 1 {
        side.analog.read(aba, &mut group).unwrap();
        expected.update(group.raw);
        expected.update(group.subcode);
    }
    expected.update(last.raw);
    expected.update(last.subcode);
    assert_eq!(
        side.analog.media_digest(),
        <[u8; 32]>::from(expected.finalize())
    );
}

fn large_fixture_directory() -> tempfile::TempDir {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .expect("set CARGO_TARGET_DIR on a disk with ample space");
    tempfile::tempdir_in(target).unwrap()
}

#[test]
#[ignore = "uses an archive with a sparse >4 GiB padding member"]
fn zip64_offsets_above_four_gib_do_not_change_identity() {
    let dir = large_fixture_directory();
    let mut spec = MmiSpec::compact_cav();
    let base = open_fixture(dir.path(), &spec);
    spec.archive.sparse_pad_member = Some(("padding.bin".into(), u64::from(u32::MAX) + 1));
    let path = dir.path().join("sparse.mmi");
    let report = write_mmi_to_path(&path, &spec).unwrap();
    let video = &report.sides[0].video_member;
    assert!(
        report
            .entries
            .iter()
            .any(|entry| &entry.name == video && entry.data_offset > u64::from(u32::MAX))
    );
    MmiSet::open(&path, dir.path())
        .unwrap()
        .verify_identity(base.identity())
        .unwrap();
}

#[test]
#[ignore = "writes a full-length synthetic side of about 610 MiB"]
fn full_length_digital_extent_uses_no_resident_sector_budget() {
    let dir = large_fixture_directory();
    let path = dir.path().join("full.mmi");
    let report = write_full_length_mmi(&path, &FullLengthOptions::default()).unwrap();
    let end = report.sides[0].digital_lead_out_aba;
    let mmi = MmiSet::open(&path, dir.path()).unwrap();
    let side = mmi.side(None).unwrap();
    assert_eq!(side.digital.lead_out(), end);
    assert!(u64::from(end) * disc::SECTOR_BYTES > disc::RESIDENT_CAP);
    assert_eq!(
        disc::resident_budget(end, 0, 0, 0, 0).unwrap_err().kind(),
        disc::ErrorKind::ResidentLimit
    );
    assert!(side.digital.sectors().is_empty());
    side.digital.read(end - 1, &mut Frame::default()).unwrap();
}

#[test]
fn analog_and_qon_are_independently_bound_to_the_side() {
    let dir = tempfile::tempdir().unwrap();
    let base = MmiSpec::compact_cav();
    let original = open_fixture(dir.path(), &base);
    let original = original.side(None).unwrap();
    let mut analog = base.clone();
    analog.sides[0].raw_audio.pattern = top_mmi_synth::raw_audio::AudioPattern::Silent;
    let analog = open_fixture(dir.path(), &analog);
    let analog = analog.side(None).unwrap();
    assert_eq!(analog.digital.fingerprint(), original.digital.fingerprint());
    assert_eq!(
        analog.video.source().identity(),
        original.video.source().identity()
    );
    assert_ne!(analog.analog.identity(), original.analog.identity());
    assert_eq!(
        analog
            .verify_identity(original.identity())
            .unwrap_err()
            .kind(),
        ErrorKind::IdentityMismatch
    );

    let mut video = base;
    video.sides[0].video.duration_us += 1;
    let video = open_fixture(dir.path(), &video);
    let video = video.side(None).unwrap();
    assert_eq!(video.digital.fingerprint(), original.digital.fingerprint());
    assert_eq!(video.analog.identity(), original.analog.identity());
    assert_ne!(
        video.video.source().identity(),
        original.video.source().identity()
    );
    assert_eq!(
        video
            .verify_identity(original.identity())
            .unwrap_err()
            .kind(),
        ErrorKind::IdentityMismatch
    );
}

#[test]
fn admits_the_nec_pac_fixture() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pac.mmi");
    top_mmi_synth::write_mmi_to_path(&path, &top_mmi_synth::MmiSpec::ldrom2()).unwrap();
    assert_eq!(
        super::MediaInfo::probe(&path).unwrap().system,
        super::LdSystem::LdRom2
    );
    let set = super::MmiSet::open(&path, dir.path()).unwrap();
    assert_eq!(set.system, super::LdSystem::LdRom2);
    assert_eq!(set.sides().len(), 1);
    assert_eq!(set.sides()[0].digital.tracks().len(), 2);
}

#[test]
fn preloaded_mmi_keeps_video_and_deflated_tracks_after_archive_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preload.mmi");
    let mut spec = MmiSpec::compact_cav();
    spec.archive.non_video_compression = Some(CompressionMethod::Deflate);
    write_mmi_to_path(&path, &spec).unwrap();
    let expected = MmiSet::open(&path, dir.path()).unwrap().identity();
    let game = crate::GamePreload::default();
    // Deflated members must not need a staging file in RAM mode.
    let loaded = MmiSet::open_with_preload(&path, &dir.path().join("absent"), Some(&game)).unwrap();
    assert_eq!(game.fallback(), None);
    loaded.verify_identity(expected).unwrap();
    std::fs::write(&path, []).unwrap();
    let side = loaded.side(None).unwrap();
    check_pictures(side, &spec.sides[0]);
    side.digital.read_frame(150, &mut Frame::default()).unwrap();
    side.analog
        .source()
        .read_exact_at(0, &mut [0; 2352])
        .unwrap();
}
