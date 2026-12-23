// SPDX-License-Identifier: MPL-2.0
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};

use png::{BitDepth, ColorType};
use tempfile::TempDir;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use super::*;

type Files<'a> = &'a [(&'a str, &'a [u8])];

const COMMON: &str = r#"format = 1
kind = "graphics"
[pack]
id = "test"
name = "Test"
version = "1"
[[game]]
rom-sha1 = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c"
[graphics]
system = "md"
scale = 1
colours = "game"
"#;
const COMMON_LINES: u32 = 12;

/// The manifest whose digest was computed outside this code (see the test).
const DIGEST: &str = r#"format = 1
kind = "overlay"
[pack]
id = "digest"
name = "Digest"
version = "1"
[[game]]
rom-sha1 = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c"
[overlay]
form = "bytes"
[[bytes]]
at = 0
file = "z/é.bin"
[[bytes]]
at = 16
file = "a.bin"
[[bytes]]
at = 32
file = "a.bin"
"#;
const DIGEST_VECTOR: &str = "73d05749eb7aa677c475bfeda384878bb67beaefe34e3700d7e2ac7e40f5d9dc";

fn folder(files: Files<'_>) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in files {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    dir
}

fn zip_with(files: Files<'_>, options: SimpleFileOptions) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn zipped(files: Files<'_>) -> Vec<u8> {
    zip_with(files, SimpleFileOptions::default())
}

fn check_zip(bytes: &[u8]) -> Report {
    let dir = folder(&[("test.zip", bytes)]);
    check(&dir.path().join("test.zip"))
}

/// The faults of a folder that holds this manifest and these files.
fn faults(manifest: &str, files: Files<'_>) -> Vec<(Option<u32>, Problem)> {
    let dir = folder(files);
    fs::write(dir.path().join("pack.toml"), manifest).unwrap();
    check(dir.path())
        .errors
        .into_iter()
        .map(|error| (error.line, error.problem))
        .collect()
}

fn messages(path: &Path) -> Vec<String> {
    check(path).errors.iter().map(ToString::to_string).collect()
}

fn encode(
    size: (u32, u32),
    kind: ColorType,
    depth: BitDepth,
    palette: &[u8],
    data: &[u8],
) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, size.0, size.1);
    encoder.set_color(kind);
    encoder.set_depth(depth);
    if kind == ColorType::Indexed {
        encoder.set_palette(palette.to_vec());
    }
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(data).unwrap();
    writer.finish().unwrap();
    bytes
}

/// An 8 × 8 picture of four bits per pixel whose first row counts from 0.
fn indexed() -> Vec<u8> {
    let mut data = [0; 32];
    data[..4].copy_from_slice(&[0x01, 0x23, 0x45, 0x67]);
    encode((8, 8), ColorType::Indexed, BitDepth::Four, &[7; 48], &data)
}

fn rgba() -> Vec<u8> {
    let data: Vec<u8> = (0..=255).collect();
    encode((8, 8), ColorType::Rgba, BitDepth::Eight, &[], &data)
}

fn rule(extra: &str) -> String {
    format!("{COMMON}[[replace]]\nimage = \"a.png\"\ncell = \"0123456789abcdef\"\n{extra}")
}

#[test]
fn pack_digest_matches_the_vector_computed_from_the_specification() {
    // SHA-256 over the 171 bytes that ADR-0043 §2.5 describes, assembled by
    // hand outside this crate: a.bin, pack.toml, z/é.bin, in that order.
    let every_byte: Vec<u8> = (0..=255).collect();
    let files: Files<'_> = &[
        ("pack.toml", DIGEST.as_bytes()),
        ("z/é.bin", &every_byte),
        ("a.bin", b"first"),
    ];
    let dir = folder(files);
    assert_eq!(
        Pack::open(dir.path())
            .unwrap()
            .digest()
            .unwrap()
            .to_string(),
        DIGEST_VECTOR
    );

    let wrapped: Vec<(String, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (format!("some folder/{name}"), *bytes))
        .collect();
    let wrapped: Vec<(&str, &[u8])> = wrapped.iter().map(|(n, b)| (n.as_str(), *b)).collect();
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for bytes in [zipped(files), zip_with(files, stored), zipped(&wrapped)] {
        let report = check_zip(&bytes);
        assert!(report.errors.is_empty());
        assert_eq!(report.digest.unwrap().to_string(), DIGEST_VECTOR);
    }
}

#[test]
fn pack_ignores_files_that_the_manifest_does_not_name() {
    let every_byte: Vec<u8> = (0..=255).collect();
    let files: Files<'_> = &[
        ("pack.toml", DIGEST.as_bytes()),
        ("z/é.bin", &every_byte),
        ("a.bin", b"first"),
        ("README.md", b"read me"),
        ("sources/a.xcf", b"layers"),
        (".git/config", b""),
        ("__MACOSX/pack.toml", b"?"),
        ("z/Thumbs.db", b"?"),
        ("desktop.ini", b"?"),
    ];
    let dir = folder(files);
    for report in [check(dir.path()), check_zip(&zipped(files))] {
        assert!(report.errors.is_empty());
        assert_eq!(report.digest.unwrap().to_string(), DIGEST_VECTOR);
    }
}

#[test]
fn pack_digest_changes_with_a_named_file() {
    let dir = folder(&[
        ("pack.toml", DIGEST.as_bytes()),
        ("z/é.bin", b""),
        ("a.bin", b"first"),
    ]);
    let digest = check(dir.path()).digest.unwrap();
    assert_ne!(digest.to_string(), DIGEST_VECTOR);
}

#[test]
fn pack_refuses_what_is_not_a_pack() {
    let dir = folder(&[("other.txt", b"text"), ("Pack.toml", b"")]);
    assert_eq!(
        check(dir.path()).errors[0].problem,
        Problem::NoManifest {
            found: Some("Pack.toml".into())
        }
    );
    assert_eq!(
        check(&dir.path().join("other.txt")).errors[0].problem,
        Problem::NotAPack
    );
    assert!(matches!(
        check(&dir.path().join("absent")).errors[0].problem,
        Problem::Unreadable(_)
    ));
    let two = zipped(&[("a/pack.toml", b""), ("b/pack.toml", b"")]);
    assert_eq!(
        check_zip(&two).errors[0].problem,
        Problem::SeveralPacks(vec!["a".into(), "b".into()])
    );
    let deep = zipped(&[("a/b/pack.toml", b"")]);
    assert_eq!(
        check_zip(&deep).errors[0].problem,
        Problem::NoManifest { found: None }
    );
}

#[test]
fn pack_zip_refuses_two_members_of_one_path() {
    // The writer refuses to make such a zip, so rename a member afterwards,
    // in its local header and in the central directory.
    let mut bytes = zipped(&[
        ("pack.toml", COMMON.as_bytes()),
        ("one.bin", b"1"),
        ("two.bin", b"2"),
    ]);
    let mut renamed = 0;
    for at in 0..bytes.len() - 7 {
        if &bytes[at..at + 7] == b"two.bin" {
            bytes[at..at + 7].copy_from_slice(b"one.bin");
            renamed += 1;
        }
    }
    assert_eq!(renamed, 2);
    let report = check_zip(&bytes);
    assert_eq!(
        report.errors[0].problem,
        Problem::DuplicatePath {
            path: "one.bin".into()
        }
    );
    assert_eq!(report.digest, None);

    let forms = zipped(&[
        ("pack.toml", COMMON.as_bytes()),
        ("\u{e9}.png", b"1"),
        ("e\u{301}.png", b"2"),
    ]);
    assert_eq!(
        check_zip(&forms).errors[0].problem,
        Problem::DuplicatePath {
            path: "\u{e9}.png".into()
        }
    );
}

#[test]
fn pack_zip_takes_stored_and_deflated_members_only() {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Bzip2);
    let bytes = zip_with(&[("pack.toml", COMMON.as_bytes())], options);
    assert_eq!(
        check_zip(&bytes).errors[0].problem,
        Problem::Compression {
            path: "pack.toml".into(),
            method: "Bzip2".into()
        }
    );
}

#[test]
fn pack_paths_stay_inside_the_pack() {
    for (path, fault) in [
        ("../a.png", PathFault::Parent),
        ("art/../../a.png", PathFault::Parent),
        ("/a.png", PathFault::Absolute),
        ("art\\\\a.png", PathFault::Backslash),
        ("C:/a.png", PathFault::DriveLetter),
        ("art//a.png", PathFault::Empty),
        ("", PathFault::Empty),
        ("./a.png", PathFault::Ignored),
        (".art/a.png", PathFault::Ignored),
    ] {
        let manifest =
            format!("{COMMON}[[replace]]\nimage = \"{path}\"\ncell = \"0123456789abcdef\"\n");
        let path = path.replace("\\\\", "\\");
        assert_eq!(
            faults(&manifest, &[]),
            [(Some(COMMON_LINES + 2), Problem::Path { path, fault })]
        );
    }
}

#[cfg(unix)]
#[test]
fn pack_refuses_symbolic_links_it_names() {
    let picture = indexed();
    let outside = folder(&[("a.png", &picture)]);
    let manifest = rule("");
    let link = Problem::Link {
        path: "a.png".into(),
    };

    let dir = folder(&[("pack.toml", manifest.as_bytes())]);
    std::os::unix::fs::symlink(outside.path().join("a.png"), dir.path().join("a.png")).unwrap();
    let report = check(dir.path());
    assert_eq!(report.errors[0].problem, link);
    assert_eq!(report.digest, None);

    // The same through a linked folder.
    let nested = manifest.replace("a.png", "art/a.png");
    let dir = folder(&[("pack.toml", nested.as_bytes())]);
    std::os::unix::fs::symlink(outside.path(), dir.path().join("art")).unwrap();
    assert_eq!(
        check(dir.path()).errors[0].problem,
        Problem::Link {
            path: "art/a.png".into()
        }
    );

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("pack.toml", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(manifest.as_bytes()).unwrap();
    zip.add_symlink("a.png", "../a.png", SimpleFileOptions::default())
        .unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    assert_eq!(check_zip(&bytes).errors[0].problem, link);
}

#[test]
fn pack_names_are_case_sensitive_and_normalised() {
    let picture = indexed();
    let manifest = rule("");
    let files: Files<'_> = &[("pack.toml", manifest.as_bytes()), ("A.png", &picture)];
    assert_eq!(
        check_zip(&zipped(files)).errors[0].to_string(),
        "Test: `a.png` (line 14) is not in the pack. Found `A.png`: names are case-sensitive."
    );
    assert_eq!(
        messages(folder(files).path()),
        ["Test: `a.png` (line 14) is not in the pack. Found `A.png`: names are case-sensitive."]
    );

    let composed = rule("").replace("a.png", "\u{e9}.png");
    let decomposed = rule("").replace("a.png", "e\u{301}.png");
    for (manifest, file) in [(&composed, "e\u{301}.png"), (&decomposed, "\u{e9}.png")] {
        let bytes = zipped(&[("pack.toml", manifest.as_bytes()), (file, &picture)]);
        assert!(check_zip(&bytes).errors.is_empty());
    }

    let both =
        format!("{composed}[[replace]]\nimage = \"e\u{301}.png\"\ncell = \"0123456789abcdef\"\n");
    assert_eq!(
        faults(&both, &[("\u{e9}.png", &picture)]),
        [(
            Some(17),
            Problem::TwoSpellings {
                path: "e\u{301}.png".into(),
                other: "\u{e9}.png".into()
            }
        )]
    );
}

#[test]
fn pack_reports_a_newer_format_alone() {
    let dir = folder(&[(
        "pack.toml",
        b"format = 2\nkind = \"music\"\n[pack]\nname = \"Later\"\nmood = 1\n",
    )]);
    assert_eq!(
        messages(dir.path()),
        ["Later needs a newer TopEmu (pack format 2, this version reads 1)."]
    );
}

#[test]
fn pack_suggests_the_known_key() {
    let manifest = COMMON.replace("colours =", "colour =");
    let dir = folder(&[("pack.toml", manifest.as_bytes())]);
    assert_eq!(
        messages(dir.path()),
        [
            "Test, `pack.toml` line 9: `graphics.colours` is missing.",
            "Test, `pack.toml` line 12: unknown key `colour`. Did you mean `colours`?",
        ]
    );

    assert_eq!(
        faults(&format!("{COMMON}[[replaces]]\n[music]\n"), &[]),
        [
            (
                Some(13),
                Problem::UnknownKey {
                    key: "replaces".into(),
                    table: true,
                    suggestion: Some("replace")
                }
            ),
            (
                Some(14),
                Problem::UnknownKey {
                    key: "music".into(),
                    table: true,
                    suggestion: None
                }
            ),
        ]
    );
}

#[test]
fn pack_reports_a_syntax_error_with_its_line() {
    let found = faults(&format!("{COMMON}scale = 2\n"), &[]);
    assert!(
        matches!(&found[..], [(Some(13), Problem::Syntax(_))]),
        "{found:?}"
    );
}

#[test]
fn pack_reports_every_missing_key() {
    let found = faults("format = 1\nkind = \"overlay\"\n[pack]\n[overlay]\n", &[]);
    let missing: Vec<_> = found
        .iter()
        .map(|(line, problem)| match problem {
            Problem::MissingKey { key } => (line.unwrap(), key.as_str()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        missing,
        [
            (1, "[[game]]"),
            (3, "pack.id"),
            (3, "pack.name"),
            (3, "pack.version"),
            (4, "overlay.form"),
        ]
    );
}

#[test]
fn pack_reports_wrong_values_with_their_line() {
    let picture = indexed();
    for (extra, key) in [
        ("match = \"grid\"\n", "replace.match"),
        ("colours = \"mine\"\n", "replace.colours"),
        ("layer = \"plane-c\"\n", "replace.layer"),
        ("layer = []\n", "replace.layer"),
        ("priority = 1\n", "replace.priority"),
        ("palette-line = 4\n", "replace.palette-line"),
        ("palette = \"blank\"\n", "replace.palette"),
        ("flip = \"vh\"\n", "replace.flip"),
    ] {
        let found = faults(&rule(extra), &[("a.png", &picture)]);
        assert!(
            matches!(&found[..], [(Some(16), Problem::Value { key: at, .. })] if at == key),
            "{extra}: {found:?}"
        );
    }
    for (from, to, line) in [
        ("format = 1", "format = \"1\"", 1),
        ("kind = \"graphics\"", "kind = \"graphic\"", 2),
        ("id = \"test\"", "id = \"Test\"", 4),
        ("0f1e2d3c4b5a", "0f1e", 8),
        ("system = \"md\"", "system = \"snes\"", 10),
        ("scale = 1", "scale = 5", 11),
    ] {
        let found = faults(&COMMON.replace(from, to), &[]);
        assert!(
            matches!(&found[..], [(Some(at), Problem::Value { .. })] if *at == line),
            "{to}: {found:?}"
        );
    }
}

#[test]
fn pack_checks_the_grid() {
    let picture = indexed();
    let grid = |cells: &str| {
        let manifest = format!("{COMMON}[[replace]]\nimage = \"a.png\"\n{cells}\n");
        faults(&manifest, &[("a.png", &picture)])
    };
    assert!(grid("cells = [[\"blank\"]]").is_empty());
    for (cells, line) in [
        ("cells = []", 15),
        ("cells = [\"blank\"]", 15),
        ("cells = [\n [\"blank\", \"-\"],\n [\"blank\"],\n]", 17),
        ("cells = [\n [\"blank\"],\n [\"0123456789ABCDEF\"],\n]", 17),
    ] {
        let found = grid(cells);
        assert!(
            matches!(&found[..], [(Some(at), Problem::Value { .. })] if *at == line),
            "{cells}: {found:?}"
        );
    }
    assert!(matches!(
        &grid("cell = \"blank\"\ncells = [[\"blank\"]]")[..],
        [(Some(13), Problem::Conflict { .. })]
    ));
}

#[test]
fn pack_refuses_keys_of_another_kind_or_form() {
    let found = faults(&format!("{COMMON}[overlay]\nform = \"files\"\n"), &[]);
    assert_eq!(
        found,
        [(
            Some(13),
            Problem::MisplacedKey {
                key: "overlay".into(),
                needs: "`kind = \"overlay\"`"
            }
        )]
    );
    let manifest = DIGEST.replace("form = \"bytes\"", "form = \"patch\"\npatch = \"a.bin\"");
    let found = faults(&manifest, &[("a.bin", b"")]);
    assert_eq!(
        found,
        [(
            Some(12),
            Problem::MisplacedKey {
                key: "bytes".into(),
                needs: "`form = \"bytes\"`"
            }
        )]
    );
    let manifest = DIGEST.replace(
        "rom-sha1 = \"0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c\"",
        &format!("disc = \"{DIGEST_VECTOR}\""),
    );
    let found = faults(&manifest, &[("a.bin", b""), ("z/é.bin", b"")]);
    assert!(
        matches!(&found[..], [(Some(7), Problem::MisplacedKey { .. })]),
        "{found:?}"
    );
}

#[test]
fn pack_refuses_an_overlay_that_lists_no_change() {
    let (head, _) = DIGEST.split_once("[[bytes]]").unwrap();
    let disc = head.replace(
        "rom-sha1 = \"0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c\"",
        &format!("disc = \"{DIGEST_VECTOR}\""),
    );
    let files = disc.replace("\"bytes\"", "\"files\"\nvolume = \"iso9660\"");
    for (manifest, table) in [
        (head.to_owned(), "bytes"),
        // A checksum alone is no entry, and neither is an empty list.
        (
            format!("bytes = []\n{head}md-checksum = \"fix\"\n"),
            "bytes",
        ),
        (disc.replace("\"bytes\"", "\"sectors\""), "sectors"),
        (files, "file"),
    ] {
        let line = manifest.lines().position(|line| line == "[overlay]");
        let line = u32::try_from(line.unwrap() + 1).unwrap();
        assert_eq!(
            faults(&manifest, &[]),
            [(Some(line), Problem::EmptyOverlay { table })],
            "{manifest}"
        );
        let dir = folder(&[("pack.toml", manifest.as_bytes())]);
        assert!(Pack::open(dir.path()).is_err());
        assert_eq!(
            messages(dir.path()),
            [format!(
                "Digest, `pack.toml` line {line}: the overlay changes nothing: it has no \
                 `[[{table}]]` table."
            )]
        );
    }
}

#[test]
fn pack_decodes_an_indexed_picture_with_its_palette() {
    let picture = indexed();
    let dir = folder(&[("pack.toml", rule("").as_bytes()), ("a.png", &picture)]);
    let picture = Pack::open(dir.path()).unwrap().picture(0).unwrap();
    assert_eq!((picture.width, picture.height), (8, 8));
    let mut expected = vec![0; 64];
    expected[..8].copy_from_slice(&[0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(
        picture.pixels,
        Pixels::Indexed {
            indices: expected,
            palette: vec![[7; 3]; 16]
        }
    );
}

#[test]
fn pack_decodes_pictures_with_their_own_colours() {
    let manifest = rule("colours = \"own\"\n");
    let decode = |bytes: &[u8]| {
        let dir = folder(&[("pack.toml", manifest.as_bytes()), ("a.png", bytes)]);
        match Pack::open(dir.path()).unwrap().picture(0).unwrap().pixels {
            Pixels::Rgba(pixels) => pixels,
            Pixels::Indexed { .. } => panic!("an RGBA picture"),
        }
    };
    let pixels = decode(&rgba());
    assert_eq!(pixels.len(), 64);
    assert_eq!(
        (pixels[0], pixels[63]),
        ([0, 1, 2, 3], [252, 253, 254, 255])
    );

    let rgb = encode(
        (8, 8),
        ColorType::Rgb,
        BitDepth::Eight,
        &[],
        &[1_u8, 2, 3].repeat(64),
    );
    assert_eq!(decode(&rgb), [[1_u8, 2, 3, 255]; 64]);
    let grey = encode(
        (8, 8),
        ColorType::GrayscaleAlpha,
        BitDepth::Eight,
        &[],
        &[9_u8, 5].repeat(64),
    );
    assert_eq!(decode(&grey), [[9_u8, 9, 9, 5]; 64]);
}

#[test]
fn pack_reports_a_picture_of_the_wrong_size() {
    let picture = encode(
        (32, 40),
        ColorType::Indexed,
        BitDepth::Eight,
        &[0; 48],
        &[0; 32 * 40],
    );
    let manifest = rule("").replace("scale = 1", "scale = 2").replace(
        "cell = \"0123456789abcdef\"",
        "cells = [[\"blank\", \"-\"], [\"-\", \"-\"], [\"-\", \"-\"]]",
    );
    let dir = folder(&[("pack.toml", manifest.as_bytes()), ("a.png", &picture)]);
    let report = check(dir.path());
    assert_eq!(
        report.errors[0].to_string(),
        "Test: `a.png` (line 14) is 32 × 40. 2 by 3 cells at scale 2 need 32 × 48."
    );
    // The digest says which files these are, right or wrong.
    assert!(report.digest.is_some());
}

#[test]
fn pack_reports_a_picture_of_the_wrong_form() {
    let deep = encode(
        (8, 8),
        ColorType::Rgba,
        BitDepth::Sixteen,
        &[],
        &[0; 8 * 8 * 8],
    );
    let grey = encode((8, 8), ColorType::Grayscale, BitDepth::Eight, &[], &[0; 64]);
    let many = encode(
        (8, 8),
        ColorType::Indexed,
        BitDepth::Eight,
        &[0; 65 * 3],
        &[0; 64],
    );
    let (indexed, rgba) = (indexed(), rgba());
    for (colours, picture, message) in [
        (
            "game",
            &rgba,
            "is not an indexed picture. Save it with 16 colours, or set `colours = \"own\"` for \
             this rule.",
        ),
        (
            "game",
            &many,
            "has a palette of 65 colours. Save it with 16 colours; 64 is the most a picture may \
             have.",
        ),
        (
            "own",
            &indexed,
            "is an indexed picture. Save it as RGBA with 8 bits per channel, or set `colours = \
             \"game\"` for this rule.",
        ),
        (
            "own",
            &deep,
            "has 16 bits per channel. Save it as RGBA with 8 bits per channel.",
        ),
        (
            "own",
            &grey,
            "is a grey picture without alpha. Save it as RGBA with 8 bits per channel.",
        ),
    ] {
        let manifest = rule(&format!("colours = \"{colours}\"\n"));
        let dir = folder(&[("pack.toml", manifest.as_bytes()), ("a.png", picture)]);
        assert_eq!(
            messages(dir.path()),
            [format!("Test: `a.png` (line 14) {message}")]
        );
    }
}

#[test]
fn pack_reports_a_damaged_picture() {
    let picture = indexed();
    for bytes in [&b"text"[..], &picture[..picture.len() / 2]] {
        let found = faults(&rule(""), &[("a.png", bytes)]);
        assert!(
            matches!(&found[..], [(Some(14), Problem::PictureBroken { .. })]),
            "{found:?}"
        );
    }
    // One palette entry, and pixels that use eight.
    let mut data = [0; 32];
    data[0] = 0x07;
    let short = encode((8, 8), ColorType::Indexed, BitDepth::Four, &[0; 3], &data);
    let found = faults(&rule(""), &[("a.png", &short)]);
    assert!(matches!(
        &found[..],
        [(Some(14), Problem::PictureBroken { .. })]
    ));
}

#[test]
fn pack_open_does_not_decode_pictures() {
    let dir = folder(&[("pack.toml", rule("").as_bytes()), ("a.png", b"text")]);
    assert!(Pack::open(dir.path()).is_ok());
}

// The five worked examples of ADR-0043, §3.7 and §4.5.
const GRAPHICS_EXAMPLE: &str = r#"format = 1
kind = "graphics"

[pack]
id = "pack-test-hd"
name = "Pack test cartridge, redrawn"
version = "1.0"
authors = ["A. Author"]
description = "Hero, font and ground tiles at twice the detail."

[[game]]
title = "Pack test cartridge"
rom-sha1 = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c"

[[game]]
title = "Pack test cartridge (revision A)"
rom-sha1 = "a1b2c3d4e5f60718293a4b5c6d7e8f9001122334"

[graphics]
system = "md"
scale = 2                  # every picture below has 16 pixels per cell side
colours = "game"           # indexed pictures that follow the game's palette

# The hero standing: a sprite two cells wide and three tall.
# art/hero-stand.png is 32 x 48 pixels. The bottom right cell is not part
# of the sprite. The bottom left cell is a flat colour that the brick wall
# also uses: group matching keeps the cloth on the hero and off the wall.
[[replace]]
image = "art/hero-stand.png"
layer = "sprite"
match = "group"
cells = [
  ["3f9a1c0e52b7d864", "7c01e4a9b3f2d516"],
  ["a2b4c6d8e0f13579", "09dd3b7a1e5c8f24"],
  ["6e6e6e6e11112222", "-"],
]

# The font is a sheet: each cell is matched on its own, wherever the game
# draws it. art/font.png is 64 x 32 pixels: four cells per row, two rows.
# A real font has more rows; the grid may be as large as the sheet.
[[replace]]
image = "art/font.png"
cells = [
  ["0a11c2d3e4f50617", "1b22d3e4f5061728", "2c33e4f506172839", "3d44f5061728394a"],
  ["4e55061728394a5b", "5f6617283940a5b6", "607728394a5b6c7d", "7188394a5b6c7d8e"],
]

# A sign with writing. The game also shows it mirrored; each direction gets
# its own readable picture, and neither is flipped by the compositor.
[[replace]]
image = "art/sign.png"
cell = "c4d5e6f708192a3b"
flip = "none"

[[replace]]
image = "art/sign-mirrored.png"
cell = "c4d5e6f708192a3b"
flip = "h"

# A painted sky with its own colours (an RGBA picture), shown only while the
# game uses the daytime palette. At dusk the original tile returns.
[[replace]]
image = "art/sky-day.png"
cell = "1122334455667788"
layer = "plane-b"
colours = "own"
palette = "99aabbccddeeff00"
"#;

const FILES_EXAMPLE: &str = r#"format = 1
kind = "overlay"

[pack]
id = "overlay-test-english"
name = "Overlay test disc, English text"
version = "0.3"
authors = ["A. Author"]

[[game]]
title = "Overlay test disc"
disc = "5b0c9a7e3d1f4826a9c0e1d2f3b4a5968778695a4b3c2d1e0f9e8d7c6b5a4938"

[overlay]
form = "files"
volume = "iso9660"

[[file]]
path = "TEXT/STORY.BIN"
with = "files/STORY.BIN"

[[file]]
path = "MOVIE/INTRO.STR"
with = "files/INTRO.STR"
place = "in-place"         # the test program reads this one by sector number
"#;

const SECTORS_EXAMPLE: &str = r#"format = 1
kind = "overlay"

[pack]
id = "overlay-test-menu"
name = "Overlay test disc, new menu block"
version = "1.0"

[[game]]
disc = "5b0c9a7e3d1f4826a9c0e1d2f3b4a5968778695a4b3c2d1e0f9e8d7c6b5a4938"

[overlay]
form = "sectors"

[[sectors]]
lba = 4210                 # the sector number disc tools show: 0 is the
mode = "mode1"             # first sector of the program area
file = "blocks/menu.bin"   # 4,096 bytes: sectors 4210 and 4211

[[sectors]]
lba = 20000
mode = "raw"
file = "blocks/jingle.raw" # a multiple of 2,352 bytes, here audio samples
"#;

const BYTES_EXAMPLE: &str = r#"format = 1
kind = "overlay"

[pack]
id = "pack-test-title"
name = "Pack test cartridge, new title screen"
version = "1.0"

[[game]]
rom-sha1 = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c"

[overlay]
form = "bytes"
md-checksum = "fix"

[[bytes]]
at = 0x01A000
file = "data/title-tiles.bin"

[[bytes]]
at = 0x000150
file = "data/header-name.bin"
"#;

const PATCH_EXAMPLE: &str = r#"format = 1
kind = "overlay"

[pack]
id = "pack-test-english"
name = "Pack test cartridge, English"
version = "2.1"

[[game]]
rom-sha1 = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c"

[overlay]
form = "patch"
patch = "english.bps"
result = "c0ffee11223344556677889900aabbccddeeff00"   # optional check
"#;

/// Parse an example of the ADR, which has no faults.
fn example(text: &str) -> Manifest {
    let parsed = parse::parse(text);
    let faults: Vec<_> = parsed.faults.iter().map(|f| (f.line, &f.problem)).collect();
    assert!(faults.is_empty(), "{faults:?}");
    parsed.manifest.unwrap()
}

#[test]
fn pack_graphics_example_of_the_specification_parses() {
    let manifest = example(GRAPHICS_EXAMPLE);
    assert_eq!(manifest.id, "pack-test-hd");
    assert_eq!(manifest.authors, ["A. Author"]);
    assert_eq!(manifest.games.len(), 2);
    let Body::Graphics(graphics) = manifest.body else {
        panic!("a graphics pack");
    };
    assert_eq!((graphics.scale, graphics.rules.len()), (2, 5));
    let [hero, font, sign, mirrored, sky] = &graphics.rules[..] else {
        panic!("five rules");
    };
    assert_eq!((hero.grid.columns, hero.grid.rows), (2, 3));
    assert_eq!(hero.grid.cells[1], Some(CellKey(0x7c01_e4a9_b3f2_d516)));
    assert_eq!(hero.grid.cells[5], None);
    assert_eq!(hero.matching, Matching::Group);
    assert_eq!(hero.conditions.layers, Some(vec![Layer::Sprite]));
    assert_eq!((font.grid.columns, font.grid.rows), (4, 2));
    assert_eq!(font.matching, Matching::Cell);
    assert_eq!(font.conditions, Conditions::default());
    assert_eq!(sign.conditions.flip, Some(Flip::None));
    assert_eq!(mirrored.conditions.flip, Some(Flip::Horizontal));
    assert_eq!((sign.colours, sky.colours), (Colours::Game, Colours::Own));
    assert_eq!(
        sky.conditions.palette,
        Some(PaletteKey(0x99aa_bbcc_ddee_ff00))
    );
}

#[test]
fn pack_overlay_examples_of_the_specification_parse() {
    let Body::Overlay(Overlay::Files { files, result, .. }) = example(FILES_EXAMPLE).body else {
        panic!("a files overlay");
    };
    assert_eq!((files.len(), result), (2, None));
    assert_eq!(files[0].path, "TEXT/STORY.BIN");
    assert_eq!(files[0].with.path, "files/STORY.BIN");
    assert_eq!(
        (files[0].place, files[1].place),
        (Place::Auto, Place::InPlace)
    );

    let Body::Overlay(Overlay::Sectors { ranges, .. }) = example(SECTORS_EXAMPLE).body else {
        panic!("a sectors overlay");
    };
    assert_eq!((ranges[0].lba, ranges[0].mode), (4210, SectorMode::Mode1));
    assert_eq!((ranges[1].lba, ranges[1].mode), (20_000, SectorMode::Raw));

    let Body::Overlay(Overlay::Bytes {
        ranges,
        grow,
        fix_md_checksum,
        ..
    }) = example(BYTES_EXAMPLE).body
    else {
        panic!("a bytes overlay");
    };
    assert_eq!((ranges[0].at, ranges[1].at), (0x01_a000, 0x150));
    assert_eq!((grow, fix_md_checksum), (false, true));

    let Body::Overlay(Overlay::Patch { patch, result }) = example(PATCH_EXAMPLE).body else {
        panic!("a patch overlay");
    };
    assert_eq!(patch.path, "english.bps");
    assert_eq!(result.unwrap()[..4], [0xc0_u8, 0xff, 0xee, 0x11]);
}
