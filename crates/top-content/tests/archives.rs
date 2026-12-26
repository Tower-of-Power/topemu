// SPDX-License-Identifier: MPL-2.0
use std::{
    fs::{self, File},
    io::{self, Cursor, Read, Write},
    path::Path,
};

use sevenz_rust2::{
    ArchiveEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, SourceReader,
};
use top_content::{ArchiveFormat, CartridgeKind, Source};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

#[path = "fixtures/rar.rs"]
mod rar;

const FORMATS: [(&str, ArchiveFormat); 3] = [
    ("zip", ArchiveFormat::Zip),
    ("7z", ArchiveFormat::SevenZip),
    ("rar", ArchiveFormat::Rar),
];

fn cartridge(size: usize, mark: u8) -> Vec<u8> {
    let mut bytes = vec![0; size];
    bytes[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    bytes[0x200..0x20c].copy_from_slice(&[0xe8, 8, 0, 0, 0, 0xeb, 0, 0, 0x05, 0, 0, 0x94]);
    bytes[size - 1] = mark;
    bytes
}

fn read(path: &Path) -> Vec<u8> {
    Source::file(path).read(CartridgeKind::MegaDrive).unwrap().0
}

fn zip_file(method: CompressionMethod, members: &[(&str, &[u8])], zip64: bool) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    if zip64 {
        writer.set_raw_zip64_extensible_data_sector(Box::default());
    }
    for (name, data) in members {
        writer
            .start_file(
                *name,
                SimpleFileOptions::default()
                    .compression_method(method)
                    .large_file(zip64),
            )
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn sevenz_file(
    methods: Vec<EncoderConfiguration>,
    members: &[(&str, &[u8])],
    solid: bool,
) -> Vec<u8> {
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(methods);
    if solid {
        writer
            .push_archive_entries(
                members
                    .iter()
                    .map(|(name, _)| ArchiveEntry::new_file(name))
                    .collect(),
                members
                    .iter()
                    .map(|(_, data)| SourceReader::new(*data))
                    .collect(),
            )
            .unwrap();
    } else {
        for (name, data) in members {
            writer
                .push_archive_entry(ArchiveEntry::new_file(name), Some(*data))
                .unwrap();
        }
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn zip_writable_methods_and_zip64() {
    let dir = tempfile::tempdir().unwrap();
    let rom = cartridge(64 * 1024, 1);
    let path = dir.path().join("game.ZIP");
    for method in [
        CompressionMethod::Stored,
        CompressionMethod::Deflated,
        CompressionMethod::Bzip2,
        CompressionMethod::Zstd,
        CompressionMethod::Xz,
        CompressionMethod::Ppmd,
    ] {
        for zip64 in [false, true] {
            let bytes = zip_file(method, &[("game.md", &rom)], zip64);
            if zip64 {
                assert!(bytes.windows(4).any(|magic| magic == b"PK\x06\x06"));
            }
            fs::write(&path, bytes).unwrap();
            let scan = ArchiveFormat::Zip
                .scan(File::open(&path).unwrap(), || false)
                .unwrap();
            assert!(scan.errors.is_empty(), "{method:?}: {:?}", scan.errors);
            assert_eq!(scan.members.len(), 1);
            assert_eq!(read(&path), rom, "{method:?}");
        }
    }
}

#[test]
fn sevenz_writable_codecs_and_filters_in_solid_and_independent_blocks() {
    use EncoderMethod as M;

    let dir = tempfile::tempdir().unwrap();
    let first = cartridge(1024, 1);
    let second = cartridge(1024, 2);
    let path = dir.path().join("games.7z");
    for codec in [
        M::COPY,
        M::LZMA,
        M::LZMA2,
        M::PPMD,
        M::BZIP2,
        M::DEFLATE,
        M::ZSTD,
        M::BROTLI,
        M::LZ4,
    ] {
        for filter in [
            None,
            Some(M::BCJ_X86_FILTER),
            Some(M::BCJ_ARM_FILTER),
            Some(M::BCJ_ARM64_FILTER),
            Some(M::BCJ_ARM_THUMB_FILTER),
            Some(M::BCJ_PPC_FILTER),
            Some(M::BCJ_SPARC_FILTER),
            Some(M::BCJ_IA64_FILTER),
            Some(M::BCJ_RISCV_FILTER),
            Some(M::DELTA_FILTER),
        ] {
            let mut methods = vec![codec.into()];
            methods.extend(filter.map(EncoderConfiguration::from));
            for solid in [false, true] {
                let bytes = sevenz_file(
                    methods.clone(),
                    &[("first.md", &first), ("sub/second.md", &second)],
                    solid,
                );
                fs::write(&path, bytes).unwrap();
                let scan = ArchiveFormat::SevenZip
                    .scan(File::open(&path).unwrap(), || false)
                    .unwrap();
                assert!(
                    scan.errors.is_empty(),
                    "{codec:?} {filter:?} {solid}: {:?}",
                    scan.errors
                );
                assert_eq!(scan.members.len(), 2);
                assert_eq!(read(&path), first);
                let source = Source {
                    path: path.clone(),
                    member: Some(scan.members[1].id.clone()),
                };
                assert_eq!(source.game_path(), Path::new("second.md"));
                assert_eq!(source.read(CartridgeKind::MegaDrive).unwrap().0, second);
            }
        }
    }
}

#[test]
fn fixture_methods_without_encoders() {
    let dir = tempfile::tempdir().unwrap();
    let mut expected = vec![0; 64 * 1024];
    expected[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    for chunk in expected[0x200..0x300].as_chunks_mut::<8>().0 {
        chunk.copy_from_slice(&[0xe8, 8, 0, 0, 0, 0xeb, 0, 0]);
    }

    for (filename, bytes) in [
        (
            "deflate64.zip",
            include_bytes!("fixtures/deflate64.zip").as_slice(),
        ),
        ("lzma.zip", include_bytes!("fixtures/lzma.zip").as_slice()),
        ("bcj2.7z", include_bytes!("fixtures/bcj2.7z").as_slice()),
    ] {
        let path = dir.path().join(filename);
        fs::write(&path, bytes).unwrap();
        assert_eq!(read(&path), expected, "{filename}");
    }

    let path = dir.path().join("legacy.zip");
    fs::write(&path, include_bytes!("fixtures/legacy.zip")).unwrap();
    let scan = ArchiveFormat::Zip
        .scan(File::open(&path).unwrap(), || false)
        .unwrap();
    assert!(scan.errors.is_empty(), "{:?}", scan.errors);
    assert_eq!(scan.members.len(), 6);
    for member in scan.members {
        let source = Source {
            path: path.clone(),
            member: Some(member.id),
        };
        let (bytes, _) = source.read(CartridgeKind::MegaDrive).unwrap();
        assert_eq!(bytes, expected[..0x200]);
    }
}

#[test]
fn archives_skip_non_games_and_never_follow_nested_archives() {
    let dir = tempfile::tempdir().unwrap();
    let one = cartridge(64 * 1024, 1);
    let mut two = cartridge(1024, 2);
    two[..4].copy_from_slice(&0x00ff_fe00_u32.to_be_bytes());
    two[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    two[0x100..0x200].fill(0);

    // A plausible reset pair is insufficient when the exception table is invalid.
    let mut bad_vectors = two.clone();
    bad_vectors[8..20].fill(0x55);
    // An untagged MPEG-1 Layer III stream can mimic the initial stack pointer.
    let mut audio = two.clone();
    let frame = [0xff, 0xfb, 0x94, 0x00];
    audio[..4].copy_from_slice(&frame);
    audio[384..388].copy_from_slice(&frame);

    let inner = zip_file(CompressionMethod::Deflated, &[("inner.md", &one)], false);
    let non_games = [
        ("README.txt", b"Text only".as_slice()),
        ("nested.zip", &inner),
        ("download.bin", &bad_vectors),
        ("untagged.bin", &audio),
    ];
    let mut members = non_games.to_vec();
    members.extend([("first.md", one.as_slice()), ("folder/second.md", &two)]);
    for (extension, format) in FORMATS {
        let path = dir.path().join(format!("games.{extension}"));
        let archive = |members: &[(&str, &[u8])]| match format {
            ArchiveFormat::Rar => rar::stored(members),
            ArchiveFormat::Zip => zip_file(CompressionMethod::Deflated, members, false),
            ArchiveFormat::SevenZip => {
                sevenz_file(vec![EncoderMethod::LZMA2.into()], members, true)
            }
        };
        fs::write(&path, archive(&non_games)).unwrap();
        let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
        assert!(scan.errors.is_empty());
        assert!(scan.members.is_empty());
        assert!(
            Source::file(&path)
                .read(CartridgeKind::MegaDrive)
                .unwrap_err()
                .to_string()
                .contains("no readable Mega Drive cartridges")
        );

        fs::write(&path, archive(&members)).unwrap();
        let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
        assert!(scan.errors.is_empty());
        assert_eq!(
            scan.members.iter().map(|m| m.id.name()).collect::<Vec<_>>(),
            ["first.md", "folder/second.md"]
        );
        assert_eq!(read(&path), one);
        let source = Source {
            path: path.clone(),
            member: Some(scan.members[1].id.clone()),
        };
        assert_eq!(source.read(CartridgeKind::MegaDrive).unwrap().0, two);
        fs::write(&path, archive(&members[1..])).unwrap();
        assert!(
            source
                .read(CartridgeKind::MegaDrive)
                .unwrap_err()
                .to_string()
                .contains("Rescan")
        );
    }
}

#[test]
fn duplicate_zip_names_have_distinct_members() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("duplicates.zip");
    let first = cartridge(1024, 1);
    let second = cartridge(1024, 2);
    let mut bytes = zip_file(
        CompressionMethod::Stored,
        &[("first.md", &first), ("other.md", &second)],
        false,
    );
    // The writer rejects duplicate names. Rename the second entry in both
    // of its headers to exercise the iterable reader.
    let names = bytes
        .windows(8)
        .enumerate()
        .filter_map(|(i, name)| (name == b"other.md").then_some(i))
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 2);
    for index in names {
        bytes[index..index + 8].copy_from_slice(b"first.md");
    }
    fs::write(&path, bytes).unwrap();
    let scan = ArchiveFormat::Zip
        .scan(File::open(&path).unwrap(), || false)
        .unwrap();
    assert!(scan.errors.is_empty());
    assert_eq!(scan.members.len(), 2);
    for (member, expected) in scan.members.into_iter().zip([first, second]) {
        assert_eq!(member.id.name(), "first.md");
        let source = Source {
            path: path.clone(),
            member: Some(member.id),
        };
        assert_eq!(source.read(CartridgeKind::MegaDrive).unwrap().0, expected);
    }
}

#[test]
fn encrypted_archives_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    for (filename, bytes) in [
        (
            "zipcrypto.zip",
            include_bytes!("fixtures/zipcrypto.zip").as_slice(),
        ),
        ("aes.zip", include_bytes!("fixtures/aes.zip").as_slice()),
        (
            "encrypted-data.7z",
            include_bytes!("fixtures/encrypted-data.7z").as_slice(),
        ),
        (
            "encrypted-header.7z",
            include_bytes!("fixtures/encrypted-header.7z").as_slice(),
        ),
    ] {
        let path = dir.path().join(filename);
        fs::write(&path, bytes).unwrap();
        let error = Source::file(&path)
            .read(CartridgeKind::MegaDrive)
            .unwrap_err();
        assert!(
            error.to_string().contains("Encrypted"),
            "{filename}: {error}"
        );
    }
}

#[test]
fn scans_stop_before_the_tail_of_an_independent_member() {
    let dir = tempfile::tempdir().unwrap();
    // At 64 KiB the Atari catalogue probes require a full digest.
    let rom = cartridge(1024 * 1024, 1);
    let members = [("game.md", rom.as_slice())];
    let payloads = [
        ("game.rar", ArchiveFormat::Rar, rar::stored(&members)),
        (
            "game.zip",
            ArchiveFormat::Zip,
            zip_file(CompressionMethod::Stored, &members, false),
        ),
        (
            "game.7z",
            ArchiveFormat::SevenZip,
            sevenz_file(vec![EncoderMethod::COPY.into()], &members, false),
        ),
    ];
    for (name, format, mut bytes) in payloads {
        let start = bytes
            .windows(rom.len())
            .position(|window| window == rom)
            .unwrap();
        bytes[start + rom.len() - 1] ^= 1;
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();

        let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
        assert!(scan.errors.is_empty(), "{name}: {:?}", scan.errors);
        assert_eq!(scan.members.len(), 1);
        assert!(Source::file(&path).read(CartridgeKind::MegaDrive).is_err());
    }
}

#[test]
fn oversized_members_are_refused_even_before_a_rom_in_a_solid_block() {
    let dir = tempfile::tempdir().unwrap();
    let limit = 33 * 1024 * 1024;
    let rom = cartridge(1024, 2);
    let zip = dir.path().join("oversized.zip");
    let mut writer = ZipWriter::new(File::create(&zip).unwrap());
    writer
        .start_file(
            "huge.md",
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .unwrap();
    writer.write_all(&rom).unwrap();
    io::copy(
        &mut io::repeat(0).take(limit + 1 - rom.len() as u64),
        &mut writer,
    )
    .unwrap();
    writer.finish().unwrap();

    let seven = dir.path().join("oversized.7z");
    let mut writer = ArchiveWriter::new(File::create(&seven).unwrap()).unwrap();
    writer.set_content_methods(vec![EncoderMethod::DEFLATE.into()]);
    let huge = Cursor::new(rom.as_slice()).chain(io::repeat(0).take(limit + 1 - rom.len() as u64));
    let game = Cursor::new(rom.as_slice()).chain(io::repeat(0).take(0));
    writer
        .push_archive_entries(
            vec![
                ArchiveEntry::new_file("huge.md"),
                ArchiveEntry::new_file("hidden.md"),
            ],
            vec![SourceReader::new(huge), SourceReader::new(game)],
        )
        .unwrap();
    writer.finish().unwrap();

    for (path, format) in [(zip, ArchiveFormat::Zip), (seven, ArchiveFormat::SevenZip)] {
        let error = Source::file(&path)
            .read(CartridgeKind::MegaDrive)
            .unwrap_err();
        assert!(error.to_string().contains("33 MiB"), "{error}");
        let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
        assert!(scan.members.is_empty());
        assert!(scan.errors[0].contains("33 MiB"));
    }
}

#[test]
fn titles_come_from_loose_files_or_archive_names() {
    assert_eq!(Source::file("folder/My Game.md").title(), "My Game");
    assert_eq!(Source::file("folder/遊び.v1.2.md").title(), "遊び.v1.2");
    let dir = tempfile::tempdir().unwrap();
    let rom = cartridge(1024, 1);
    for (extension, format) in FORMATS {
        let path = dir.path().join(format!("My Game.{extension}"));
        for multiple in [false, true] {
            let mut members = vec![
                ("rom.bin", rom.as_slice()),
                ("README.txt", b"read me".as_slice()),
                ("not-a-rom.bin", b"non-ROM sibling".as_slice()),
            ];
            if multiple {
                members.push(("folder/Second.md", &rom));
            }
            let bytes = match format {
                ArchiveFormat::Rar => rar::stored(&members),
                ArchiveFormat::Zip => zip_file(CompressionMethod::Deflated, &members, false),
                ArchiveFormat::SevenZip => {
                    sevenz_file(vec![EncoderMethod::COPY.into()], &members, true)
                }
            };
            fs::write(&path, bytes).unwrap();
            let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
            let expected = if multiple {
                "My Game — rom"
            } else {
                "My Game"
            };
            let source = Source {
                path: path.clone(),
                member: Some(scan.members[0].id.clone()),
            };
            assert_eq!(source.title(), expected);
            let (_, opened) = Source::file(&path).read(CartridgeKind::MegaDrive).unwrap();
            assert_eq!(opened.title(), expected);
            assert_eq!(
                source.read(CartridgeKind::MegaDrive).unwrap().1.title(),
                expected
            );
            if multiple {
                let second = Source {
                    path: path.clone(),
                    member: Some(scan.members[1].id.clone()),
                };
                assert_eq!(second.title(), "My Game — Second");
            }
        }
    }
}

#[test]
fn archive_paths_are_filtered_before_identification() {
    let dir = tempfile::tempdir().unwrap();
    let rom = cartridge(1024, 1);
    // Even a positively identified cartridge is ignored at these locations.
    let mut members: Vec<_> = [
        "Localizable.strings",
        "no-extension",
        "photo.png",
        ".hidden.md",
        "folder/.hidden/game.md",
        "CrossOver.app/Contents/game.bin",
        "CROSSOVER.APP\\Contents\\game.bin",
        "__MACOSX/game.md",
        "folder/English.lproj/game.md",
        "folder/English.LPROJ\\game.md",
    ]
    .into_iter()
    .map(|name| (name, rom.as_slice()))
    .collect();
    let declared_extensions: Vec<&str> = top_content::Family::ALL
        .iter()
        .flat_map(|family| {
            let claims = family.claims();
            claims
                .extensions
                .iter()
                .chain(claims.shared_extensions)
                .copied()
        })
        .collect();
    let valid: Vec<_> = top_content::ROM_EXTENSIONS
        .iter()
        .copied()
        .chain(declared_extensions.iter().copied())
        .map(|ext| format!("folder/game.{ext}").to_uppercase())
        .collect();
    members.extend(valid.iter().map(|name| (name.as_str(), rom.as_slice())));
    // This scan admits Mega Drive cartridges. These names belong to another
    // system whatever the bytes say.
    let other_systems = [
        "A52", "CAR", "A78", "GBA", "AGB", "MB", "J64", "JAG", "ABS", "COF", "INT", "ITV", "VB",
        "CHF", "Z64", "N64", "V64",
    ];
    let admitted: Vec<_> = valid
        .iter()
        .map(String::as_str)
        .filter(|name| {
            let ext = name.rsplit('.').next().unwrap();
            !other_systems.contains(&ext)
                && !declared_extensions
                    .iter()
                    .any(|declared| ext.eq_ignore_ascii_case(declared))
        })
        .collect();
    for (extension, format) in FORMATS {
        let path = dir.path().join(format!("filtered.{extension}"));
        let bytes = match format {
            ArchiveFormat::Rar => rar::stored(&members),
            ArchiveFormat::Zip => zip_file(CompressionMethod::Stored, &members, false),
            ArchiveFormat::SevenZip => {
                sevenz_file(vec![EncoderMethod::COPY.into()], &members, true)
            }
        };
        fs::write(&path, bytes).unwrap();
        let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
        // 32x is an allowed extension, but this fixture contains MD bytes.
        let found: Vec<_> = scan.members.iter().map(|member| member.id.name()).collect();
        assert_eq!(found, admitted, "{:?}", scan.errors);
    }
}

#[test]
fn unrelated_archives_without_rom_extensions_do_not_decode_payloads() {
    let dir = tempfile::tempdir().unwrap();
    let rom = cartridge(1024, 1);
    let names: Vec<_> = (0..1100)
        .map(|i| format!("resources/{i}.strings"))
        .collect();
    let members: Vec<_> = names
        .iter()
        .map(|name| (name.as_str(), rom.as_slice()))
        .collect();
    for (extension, format) in FORMATS {
        let path = dir.path().join(format!("installer.{extension}"));
        let mut bytes = match format {
            ArchiveFormat::Rar => rar::stored(&members),
            ArchiveFormat::Zip => zip_file(CompressionMethod::Stored, &members, false),
            ArchiveFormat::SevenZip => {
                sevenz_file(vec![EncoderMethod::COPY.into()], &members, true)
            }
        };
        // Corrupt the first payload: metadata-only rejection must not report CRC errors.
        let start = bytes
            .windows(rom.len())
            .position(|window| window == rom)
            .unwrap();
        bytes[start] ^= 1;
        fs::write(&path, bytes).unwrap();
        let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
        assert!(scan.members.is_empty());
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert!(
            Source::file(&path)
                .read(CartridgeKind::MegaDrive)
                .unwrap_err()
                .to_string()
                .contains("no readable")
        );
    }
}

#[test]
fn utf16_strings_are_not_headerless_cartridges_even_when_renamed() {
    // LE BOM + '/' masks to a RAM stack address; '/ ' masks to a ROM PC.
    // Every following '/ ' pair also passes the old vector-table heuristic.
    let mut text = vec![0; 100 * 1024];
    text[..2].copy_from_slice(&[0xff, 0xfe]);
    for (i, word) in text[2..].as_chunks_mut::<2>().0.iter_mut().enumerate() {
        word.copy_from_slice(
            &(if i % 2 == 0 {
                u16::from(b'/')
            } else {
                u16::from(b' ')
            })
            .to_le_bytes(),
        );
    }
    for name in ["Localizable.strings", "renamed.bin"] {
        assert_eq!(
            top_content::identify(Path::new(name), &text, text.len() as u64),
            Err(top_content::Foreign::NotCartridge)
        );
    }
    let dir = tempfile::tempdir().unwrap();
    for (extension, format) in FORMATS {
        let path = dir.path().join(format!("lookalike.{extension}"));
        let members = [("renamed.bin", text.as_slice())];
        let bytes = match format {
            ArchiveFormat::Rar => rar::stored(&members),
            ArchiveFormat::Zip => zip_file(CompressionMethod::Deflated, &members, false),
            ArchiveFormat::SevenZip => {
                sevenz_file(vec![EncoderMethod::COPY.into()], &members, true)
            }
        };
        fs::write(&path, bytes).unwrap();
        assert!(
            format
                .scan(File::open(&path).unwrap(), || false)
                .unwrap()
                .members
                .is_empty()
        );
    }
    let mut misplaced = vec![0; 1024];
    misplaced[0x120..0x130].copy_from_slice(b"SEGA MEGA DRIVE ");
    assert_eq!(
        top_content::identify(Path::new("lookalike.md"), &misplaced, 1024),
        Err(top_content::Foreign::NotCartridge)
    );
}

fn archive_bytes(format: ArchiveFormat, members: &[(&str, &[u8])], solid: bool) -> Vec<u8> {
    match format {
        ArchiveFormat::Rar => rar::stored(members),
        ArchiveFormat::Zip => zip_file(CompressionMethod::Stored, members, false),
        ArchiveFormat::SevenZip => sevenz_file(vec![EncoderMethod::COPY.into()], members, solid),
    }
}

#[test]
fn current_directory_prefixes_and_unicode_multidot_titles() {
    let dir = tempfile::tempdir().unwrap();
    let rom = cartridge(1024, 1);
    for (extension, format) in FORMATS {
        let path = dir.path().join(format!("遊び.v1.2.{extension}"));
        let members = [
            ("./遊び.rev.1.md", rom.as_slice()),
            (".\\folder\\./二.rev.2.mgd", &rom),
            ("../escape.md", &rom),
            (".\\..\\escape.md", &rom),
            ("./.hidden.md", &rom),
        ];
        fs::write(&path, archive_bytes(format, &members, true)).unwrap();
        let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
        assert_eq!(scan.members.len(), 2);
        for (member, expected) in scan
            .members
            .iter()
            .zip(["遊び.v1.2 — 遊び.rev.1", "遊び.v1.2 — 二.rev.2"])
        {
            let source = Source {
                path: path.clone(),
                member: Some(member.id.clone()),
            };
            assert_eq!(source.title(), expected);
            assert_eq!(
                source.read(CartridgeKind::MegaDrive).unwrap().1.title(),
                expected
            );
        }
    }
}

#[test]
fn metadata_and_candidate_limits_are_independent() {
    let dir = tempfile::tempdir().unwrap();
    let rom = cartridge(1024, 1);
    let docs: Vec<_> = (0..1100).map(|i| format!("docs/{i}/readme.txt")).collect();
    let names: Vec<_> = (0..=top_content::MAX_ROM_CANDIDATES)
        .map(|i| format!("game{i}.md"))
        .collect();
    for (extension, format) in FORMATS {
        let path = dir.path().join(format!("many.{extension}"));
        let mut members = vec![("first.md", rom.as_slice())];
        members.extend(
            docs.iter()
                .map(|name| (name.as_str(), b"documentation".as_slice())),
        );
        members.push(("last.md", &rom));
        fs::write(&path, archive_bytes(format, &members, true)).unwrap();
        let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
        assert_eq!(scan.members.len(), 2, "{:?}", scan.errors);
        assert_eq!(scan.members[1].id.name(), "last.md");
        // Metadata after 1,024 skipped entries is also reachable before the first ROM.
        members.remove(0);
        fs::write(&path, archive_bytes(format, &members, true)).unwrap();
        assert_eq!(
            format
                .scan(File::open(&path).unwrap(), || false)
                .unwrap()
                .members
                .len(),
            1
        );
        let members: Vec<_> = names
            .iter()
            .map(|name| (name.as_str(), rom.as_slice()))
            .collect();
        fs::write(&path, archive_bytes(format, &members, true)).unwrap();
        let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
        assert_eq!(scan.members.len(), top_content::MAX_ROM_CANDIDATES);
    }
}

#[test]
fn initial_failed_candidates_stop_unrelated_archives_early() {
    let dir = tempfile::tempdir().unwrap();
    let rom = cartridge(1024, 1);
    let names: Vec<_> = (0..top_content::MAX_INITIAL_MISSES)
        .map(|i| format!("resource{i}.bin"))
        .collect();
    let mut members: Vec<_> = names
        .iter()
        .map(|name| (name.as_str(), b"not a ROM".as_slice()))
        .collect();
    members.push(("too-late.md", &rom));
    for (extension, format) in FORMATS {
        let path = dir.path().join(format!("unrelated.{extension}"));
        fs::write(&path, archive_bytes(format, &members, true)).unwrap();
        let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
        assert!(scan.members.is_empty());
        assert!(
            Source::file(&path)
                .read(CartridgeKind::MegaDrive)
                .unwrap_err()
                .to_string()
                .contains("no readable")
        );
        // Fifteen misses leave one attempt for the first genuine cartridge.
        fs::write(&path, archive_bytes(format, &members[1..], true)).unwrap();
        assert_eq!(
            format
                .scan(File::open(&path).unwrap(), || false)
                .unwrap()
                .members
                .len(),
            1
        );
    }
}

#[test]
fn selected_members_skip_independent_siblings_and_missing_is_not_masked() {
    let dir = tempfile::tempdir().unwrap();
    let sibling = cartridge(64 * 1024, 1);
    let wanted = cartridge(1024, 2);
    for (extension, format) in FORMATS {
        let path = dir.path().join(format!("selection.{extension}"));
        let members = [
            ("sibling.md", sibling.as_slice()),
            ("wanted.md", wanted.as_slice()),
        ];
        let mut bytes = archive_bytes(format, &members, false);
        fs::write(&path, &bytes).unwrap();
        let scan = format.scan(File::open(&path).unwrap(), || false).unwrap();
        let source = Source {
            path: path.clone(),
            member: Some(scan.members[1].id.clone()),
        };
        let start = bytes
            .windows(sibling.len())
            .position(|window| window == sibling)
            .unwrap();
        // This would fail before reaching wanted.md if its independent sibling
        // were decoded and drained, as the previous launch path did.
        bytes[start] ^= 1;
        fs::write(&path, bytes).unwrap();
        let (actual, loaded) = source.read(CartridgeKind::MegaDrive).unwrap();
        assert_eq!(actual, wanted);
        assert_eq!(loaded.title(), "selection — wanted");
        let mut bytes = archive_bytes(format, &members[..1], false);
        let start = bytes
            .windows(sibling.len())
            .position(|window| window == sibling)
            .unwrap();
        bytes[start] ^= 1;
        fs::write(&path, bytes).unwrap();
        let error = source
            .read(CartridgeKind::MegaDrive)
            .unwrap_err()
            .to_string();
        assert!(error.contains("missing or has changed"), "{error}");
    }
}

#[test]
fn sevenz_trailing_empty_block_does_not_invert_file_ranges() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trailing-empty.7z");
    let rom = cartridge(1024, 1);
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(vec![EncoderMethod::COPY.into()]);
    for name in ["first.md", "second.md"] {
        writer
            .push_archive_entry(ArchiveEntry::new_file(name), Some(rom.as_slice()))
            .unwrap();
    }
    // The writer can emit an unreferenced block with zero unpack sub-streams.
    writer
        .push_archive_entries::<&[u8]>(Vec::new(), Vec::new())
        .unwrap();
    let bytes = writer.finish().unwrap().into_inner();
    let archive = sevenz_rust2::Archive::read_with_memory_limit(
        &mut Cursor::new(&bytes),
        &sevenz_rust2::Password::empty(),
        128 * 1024,
    )
    .unwrap();
    assert_eq!(archive.blocks.len(), 3);
    assert_eq!(archive.stream_map.block_first_file_index, [0, 1, 0]);
    fs::write(&path, bytes).unwrap();
    let scan = ArchiveFormat::SevenZip
        .scan(File::open(&path).unwrap(), || false)
        .unwrap();
    assert!(scan.errors.is_empty(), "{:?}", scan.errors);
    assert_eq!(scan.members.len(), 2);
    for member in scan.members {
        let source = Source {
            path: path.clone(),
            member: Some(member.id),
        };
        assert_eq!(source.read(CartridgeKind::MegaDrive).unwrap().0, rom);
    }
}

#[test]
fn selected_zip_member_with_changed_non_utf8_name_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("changed-name.zip");
    let rom = cartridge(1024, 1);
    let mut bytes = zip_file(CompressionMethod::Stored, &[("wanted.md", &rom)], false);
    fs::write(&path, &bytes).unwrap();
    let scan = ArchiveFormat::Zip
        .scan(File::open(&path).unwrap(), || false)
        .unwrap();
    let source = Source {
        path: path.clone(),
        member: Some(scan.members[0].id.clone()),
    };
    for (signature, flag_offset, name_offset) in [(b"PK\x03\x04", 6, 30), (b"PK\x01\x02", 8, 46)] {
        let header = bytes
            .windows(4)
            .position(|window| window == signature)
            .unwrap();
        bytes[header + flag_offset + 1] |= 0x08; // Name is flagged as UTF-8.
        bytes[header + name_offset] = 0xff; // Invalid UTF-8 in the replacement name.
    }
    fs::write(&path, bytes).unwrap();
    let error = source
        .read(CartridgeKind::MegaDrive)
        .unwrap_err()
        .to_string();
    assert!(error.contains("missing or has changed"), "{error}");
}

#[test]
fn rar4_and_rar5_scan_and_reopen_compressed_cartridges_by_signature() {
    use top_content::{Family, FamilyChoice};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("collection.bin");
    for bytes in [
        include_bytes!("fixtures/rar4.rar").as_slice(),
        include_bytes!("fixtures/rar5.rar").as_slice(),
    ] {
        fs::write(&path, bytes).unwrap();
        assert_eq!(
            ArchiveFormat::from_prefix(&bytes[..6]),
            Some(ArchiveFormat::Rar)
        );
        let scan = ArchiveFormat::Rar
            .scan_library(File::open(&path).unwrap(), || false)
            .unwrap();
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        assert_eq!(scan.members.len(), 2);
        let (first, source) = Source::file(&path).read_library_payload_bounded().unwrap();
        assert_eq!(first, cartridge(65536, 1));
        assert_eq!(source.title(), "collection — first");
        let second = Source {
            path: path.clone(),
            member: Some(scan.members[1].id.clone()),
        };
        let (payload, reopened, family) = second.read_family(FamilyChoice::Auto, None).unwrap();
        assert_eq!(payload, cartridge(65536, 2));
        assert_eq!(reopened, second);
        assert_eq!(family.family, Family::MegaDrive);
        assert_eq!(reopened.game_path(), Path::new("second.md"));
    }
}

#[test]
fn rar_refuses_encryption_solid_volumes_and_oversized_members() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("game.RaR");
    assert_eq!(
        ArchiveFormat::from_extension(&path),
        Some(ArchiveFormat::Rar)
    );
    let data = cartridge(1024, 1);
    let members = [("game.md", data.as_slice())];
    for (main, file, size, reason) in [
        (0x80, 0, None, "Encrypted"),
        (0, 4, None, "Encrypted"),
        (8, 0, None, "Solid"),
        (0, 0x10, None, "Solid"),
        (1, 0, None, "Multi-volume"),
        (0, 2, None, "Multi-volume"),
        (0, 0, Some(33 * 1024 * 1024 + 1), "33 MiB"),
    ] {
        fs::write(&path, rar::archive(&members, main, file, size)).unwrap();
        let err = Source::file(&path).read_library_payload().unwrap_err();
        assert!(
            err.to_string().contains(reason),
            "{main}/{file} expected {reason}, got {err}"
        );
        let scan = ArchiveFormat::Rar.scan_library(File::open(&path).unwrap(), || false);
        match scan {
            Ok(scan) => {
                assert!(scan.members.is_empty());
                assert!(scan.errors[0].contains(reason));
            }
            Err(error) => assert!(error.to_string().contains(reason)),
        }
    }
}

#[test]
fn rar_duplicate_names_and_cancellation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("games.rar");
    let first = cartridge(1024, 1);
    let second = cartridge(1024, 2);
    fs::write(
        &path,
        rar::stored(&[("game.md", &first), ("game.md", &second)]),
    )
    .unwrap();
    let scan = ArchiveFormat::Rar
        .scan_families(File::open(&path).unwrap(), || false)
        .unwrap();
    assert_eq!(scan.members.len(), 2);
    assert_ne!(scan.members[0].id, scan.members[1].id);
    let selected = Source::archive_member(path.clone(), 1, "game.md".into());
    assert_eq!(selected.read_library_payload().unwrap().0, second);
    let changed = Source::archive_member(path.clone(), 1, "other.md".into());
    assert!(
        changed
            .read_library_payload()
            .unwrap_err()
            .to_string()
            .contains("Rescan")
    );
    let error = ArchiveFormat::Rar
        .scan(File::open(path).unwrap(), || true)
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
}
