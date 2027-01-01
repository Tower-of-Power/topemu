// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 family evidence from the full-image R-CART catalogue.

use alloc::format;
use sha1::{Digest, Sha1};

const CATALOGUE: &str = include_str!("a2600_catalogue.tsv");

/// Read a complete image beyond the normal prefix when the catalogue can
/// contain a cartridge of that length or the size-gated probes need the tail.
#[must_use]
pub fn needs_catalogue_digest(len: u64) -> bool {
    len > super::identify::HEAD as u64
        && (catalogue_has_length(len) || candidate_size(len) || (len <= 524_288 && len % 2048 == 0))
}

mod detection;

pub use crate::a2600_scheme::{MapperError, Scheme};

/// A fact-table row. The original uncertainty marks and evidence are retained.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CatalogueEntry {
    pub sha1: &'static str,
    pub sets: &'static str,
    pub len: u64,
    /// `None` denotes a Kid Vid audio row.
    pub scheme: Option<Scheme>,
    pub scheme_tentative: bool,
    pub ports: [&'static str; 2],
    pub console: &'static str,
    pub display: &'static str,
    pub visible_window: &'static str,
    pub evidence: &'static str,
    /// The jack, from 0, whose second paddle is the one of player one. `None`
    /// is the usual place, the first paddle.
    pub player_one_second: Option<usize>,
}

/// Iterate the full catalogue, including the Kid Vid audio entries.
///
/// # Panics
/// A malformed row in the embedded fact table is a repository error.
pub fn catalogue() -> impl Iterator<Item = CatalogueEntry> {
    catalogue_lines().map(parse_row)
}

fn catalogue_lines() -> impl Iterator<Item = &'static str> {
    CATALOGUE
        .lines()
        .filter(|line| !line.starts_with('#') && !line.starts_with("sha1\t"))
}

fn parse_row(line: &'static str) -> CatalogueEntry {
    let mut columns = line.split('\t');
    let mut next = || columns.next().expect("complete Atari catalogue row");
    let sha1 = next();
    let sets = next();
    let len = next().parse().expect("Atari catalogue image length");
    let id = next();
    let scheme = (id != "NONE")
        .then(|| Scheme::from_id(id.trim_end_matches('?')).expect("known Atari catalogue scheme"));
    let ports = [next(), next()];
    let (console, display, visible_window, evidence) = (next(), next(), next(), next());
    CatalogueEntry {
        sha1,
        sets,
        len,
        scheme,
        scheme_tentative: id.ends_with('?'),
        ports,
        console,
        display,
        visible_window,
        evidence,
        player_one_second: evidence
            .split(';')
            .find_map(|fact| fact.strip_prefix("p1="))
            .map(|fact| match fact.split(':').next() {
                Some("L2") => 0,
                Some("R2") => 1,
                _ => panic!("known Atari catalogue paddle"),
            }),
    }
}

/// Look up the digest of a complete, uncompressed image or archive member.
#[must_use]
pub fn lookup_sha1(sha1: &str) -> Option<CatalogueEntry> {
    if sha1.len() != 40 {
        return None;
    }
    catalogue_lines()
        .find(|line| {
            line.get(..40)
                .is_some_and(|field| field.eq_ignore_ascii_case(sha1))
        })
        .map(parse_row)
}

/// Parse a canonical mapper suffix or its R-CART alias, without the dot.
#[must_use]
pub fn mapper_extension(extension: &str) -> Option<Scheme> {
    detection::suffix(extension)
}

fn catalogue_has_length(len: u64) -> bool {
    // Keep scan I/O bounded to lengths that can actually produce a hit.
    matches!(
        len,
        2048 | 4096
            | 8192
            | 8195
            | 8448
            | 10_495
            | 12_288
            | 16_384
            | 16_896
            | 25_344
            | 32_768
            | 33_792
            | 65_536
    )
}

pub(crate) fn catalogue_match(bytes: &[u8], len: u64) -> bool {
    catalogue_has_length(len)
        && catalogue_for_image(bytes, len).is_some_and(|row| row.scheme.is_some())
}

fn catalogue_for_image(bytes: &[u8], len: u64) -> Option<CatalogueEntry> {
    let digest = full_digest(bytes, len)?;
    lookup_sha1(&digest).filter(|row| row.len == len)
}

fn full_digest(bytes: &[u8], len: u64) -> Option<alloc::string::String> {
    (bytes.len() as u64 == len).then(|| format!("{:x}", Sha1::digest(bytes)))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapperSource {
    Explicit,
    Catalogue,
    Extension,
    Signature,
    Size,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resolution {
    pub scheme: Scheme,
    pub source: MapperSource,
    pub catalogue: Option<CatalogueEntry>,
    pub conflicting_hints: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolveError {
    NotCartridge,
    UnresolvedScheme,
    Mapper(MapperError),
}

impl core::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotCartridge => f.write_str("not an Atari 2600 cartridge image"),
            Self::UnresolvedScheme => f.write_str("unresolved Atari 2600 cartridge scheme"),
            Self::Mapper(error) => error.fmt(f),
        }
    }
}

impl core::error::Error for ResolveError {}

/// Identify the mapper after family selection. Pass the final extension of
/// the uncompressed member without its dot, or `None` for pathless images.
/// A classification can describe an unsupported or malformed cartridge.
///
/// # Errors
/// Returns an error for audio and empty images or when no mapper is identified.
pub fn classify(
    image: &[u8],
    extension: Option<&str>,
    explicit: Option<Scheme>,
) -> Result<Resolution, ResolveError> {
    if image.is_empty()
        || extension
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wav") || ext.eq_ignore_ascii_case("mp3"))
        || (image.starts_with(b"RIFF") && image.get(8..12) == Some(b"WAVE"))
    {
        return Err(ResolveError::NotCartridge);
    }
    let catalogue = catalogue_for_image(image, image.len() as u64);
    if catalogue.is_some_and(|row| row.scheme.is_none()) {
        return Err(ResolveError::NotCartridge);
    }
    let by_hash = catalogue.and_then(|row| row.scheme);
    let by_name = extension.and_then(mapper_extension);
    let probe = detection::probe(image);
    let (scheme, source) = explicit
        .map(|scheme| (scheme, MapperSource::Explicit))
        .or_else(|| by_hash.map(|scheme| (scheme, MapperSource::Catalogue)))
        .or_else(|| by_name.map(|scheme| (scheme, MapperSource::Extension)))
        .or(probe)
        .ok_or(ResolveError::UnresolvedScheme)?;
    let conflicting_hints = [
        by_hash,
        by_name,
        probe
            .filter(|(_, source)| *source == MapperSource::Signature)
            .map(|(scheme, _)| scheme),
    ]
    .into_iter()
    .flatten()
    .any(|hint| hint != scheme);
    Ok(Resolution {
        scheme,
        source,
        catalogue,
        conflicting_hints,
    })
}

/// Identify and validate a complete cartridge image using the supplied override.
///
/// Validation failure drops the [`Resolution`]. Call [`classify`] to retain its evidence.
///
/// # Errors
/// Returns a typed error for unrecognized, unsupported or malformed images.
pub fn resolve(
    image: &[u8],
    extension: Option<&str>,
    explicit: Option<Scheme>,
) -> Result<Resolution, ResolveError> {
    let resolved = classify(image, extension, explicit)?;
    resolved
        .scheme
        .validate(image)
        .map_err(ResolveError::Mapper)?;
    Ok(resolved)
}

/// Whether a mapper signature hints at the family. A blank image is not
/// evidence: its equal pages pass the mirror and extra-RAM probes.
pub(crate) fn suggests_family(bytes: &[u8], len: u64) -> bool {
    arm_elf_header(bytes)
        || (bytes.len() as u64 == len
            && bytes.windows(2).any(|pair| pair[0] != pair[1])
            && detection::probe(bytes).is_some_and(|(_, source)| source == MapperSource::Signature))
}

/// R-CART §16 reserves relocatable little-endian ARM ELF32 for Atari.
pub(crate) fn arm_elf_header(head: &[u8]) -> bool {
    head.len() >= 52
        && head.starts_with(b"\x7fELF\x01\x01\x01")
        && head.get(16..20) == Some(b"\x01\x00\x28\x00")
}

/// R-CART §16 size evidence can prompt a family choice. The inclusive
/// 10,240–10,496 byte range is the DPC range in
/// `crates/top-a2600/src/cart/mod.rs` §16.
pub(crate) fn candidate_size(len: u64) -> bool {
    matches!(
        len,
        2048 | 4096 | 6144 | 8192 | 8195 | 10_240
            ..=10_496
                | 12_288
                | 16_384
                | 24_576
                | 28_672
                | 29_696
                | 32_768
                | 61_440
                | 65_536
                | 131_072
                | 262_144
                | 524_288
    ) || (8448..=524_288).contains(&len) && len % 8448 == 0
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::identify::{
        Family, FamilyChoice, FamilyError, FamilyProvenance, FileName, identify_family,
    };

    #[test]
    fn atari_family_keys_and_explicit_choice() {
        let mut bytes = [0; 4096];
        bytes[0] = 0xff;
        let len = bytes.len() as u64;
        let probe = |extension| {
            identify_family(
                FileName {
                    base: None,
                    extension,
                },
                &bytes,
                len,
                None,
            )
            .unwrap()
        };
        let named = probe(Some("A26"));
        let selected = named.resolve(FamilyChoice::Auto).unwrap();
        assert_eq!(selected.family, Family::Atari2600);
        assert_eq!(selected.provenance, FamilyProvenance::Extension);
        assert_eq!(selected.family.frame_cut(), 2);
        assert_eq!(Family::MegaDrive.frame_cut(), 1);
        assert_eq!(
            named
                .resolve(FamilyChoice::Explicit(Family::MasterSystem))
                .unwrap()
                .family,
            Family::MasterSystem
        );

        for extension in [None, Some("bin")] {
            let undecided = probe(extension);
            assert_eq!(
                undecided.resolve(FamilyChoice::Auto),
                Err(FamilyError::AmbiguousAtari)
            );
            assert_eq!(
                undecided
                    .resolve(FamilyChoice::Explicit(Family::Atari2600))
                    .unwrap()
                    .family,
                Family::Atari2600
            );
        }
    }

    #[test]
    fn atari_prompt_does_not_apply_to_rom_extension() {
        let mut bytes = [0; 4096];
        bytes[0] = 0xff;
        let name = FileName {
            base: None,
            extension: Some("rom"),
        };
        assert_eq!(
            identify_family(name, &bytes, bytes.len() as u64, None)
                .unwrap()
                .resolve(FamilyChoice::Auto),
            Err(FamilyError::Foreign(crate::identify::Foreign::NotCartridge))
        );
    }

    #[test]
    fn atari_catalogue_matches_only_the_complete_payload() {
        let mut bytes = alloc::vec![0; 64 * 1024];
        let len = bytes.len() as u64;
        let digest = format!("{:x}", Sha1::digest(&bytes));
        assert_eq!(full_digest(&bytes, len).as_deref(), Some(digest.as_str()));
        assert_eq!(full_digest(&bytes[..crate::identify::HEAD], len), None);
        *bytes.last_mut().unwrap() = 1;
        assert_ne!(full_digest(&bytes, len), Some(digest));
    }

    #[test]
    #[ignore = "requires the private catalogue image in TOP_ATARI2600_ROM"]
    fn atari_private_image_resolves_by_full_catalogue_sha1() {
        use crate::identify::HEAD;
        use std::{env, fs};

        let path = env::var_os("TOP_ATARI2600_ROM").expect("path to the private Atari image");
        let bytes = fs::read(path).expect("read the private Atari image");
        let len = bytes.len() as u64;
        let digest = format!("{:x}", Sha1::digest(&bytes));
        assert!(
            lookup_sha1(&digest).is_some_and(|row| row.len == len && row.scheme.is_some()),
            "SHA-1 {digest} is absent from the cartridge catalogue"
        );
        assert!(catalogue_match(&bytes, len));
        if bytes.len() > HEAD {
            assert!(!catalogue_match(&bytes[..HEAD], len));
        }
        let resolved = identify_family(FileName::default(), &bytes, len, None)
            .unwrap()
            .resolve(FamilyChoice::Auto)
            .unwrap();
        assert_eq!(resolved.family, Family::Atari2600);
        assert_eq!(resolved.provenance, FamilyProvenance::Catalogue);
    }

    #[test]
    fn atari_catalogue_read_lengths_cover_every_cartridge() {
        for len in catalogue()
            .filter(|row| row.scheme.is_some())
            .map(|row| row.len)
        {
            assert!(catalogue_has_length(len), "missing cartridge length {len}");
        }
    }

    #[test]
    fn atari_extension_cannot_bypass_media_validation() {
        let name = FileName {
            base: None,
            extension: Some("a26"),
        };
        let wave = b"RIFF\x04\0\0\0WAVE";
        for choice in [
            FamilyChoice::Auto,
            FamilyChoice::Explicit(Family::Atari2600),
        ] {
            assert_eq!(
                identify_family(name, wave, wave.len() as u64, None)
                    .unwrap()
                    .resolve(choice),
                Err(FamilyError::Foreign(crate::identify::Foreign::NotCartridge))
            );
        }
    }
}

#[cfg(test)]
mod mapper_tests {
    use super::*;
    use crate::identify::{FamilyChoice, FamilyError, FileName, identify_family};

    #[test]
    fn a2600_catalogue_classifies_all_rows() {
        let mut total = 0;
        let mut unsupported = 0;
        let mut audio = 0;
        let mut previous = "";
        for row in catalogue() {
            assert_eq!(row.sha1.len(), 40);
            assert!(row.sha1.bytes().all(|byte| byte.is_ascii_hexdigit()));
            assert!(row.sha1 > previous);
            assert_eq!(lookup_sha1(row.sha1), Some(row));
            previous = row.sha1;
            total += 1;
            match row.scheme {
                Some(scheme) if !scheme.implemented() => unsupported += 1,
                Some(_) => (),
                None => audio += 1,
            }
        }
        assert_eq!((total, unsupported, audio), (915, 1, 7));
    }

    /// Issue #5363: these games give player one the second paddle of a pair.
    #[test]
    fn a2600_catalogue_names_the_paddle_of_player_one() {
        let found: alloc::vec::Vec<_> = catalogue()
            .filter_map(|row| Some((&row.sha1[..8], row.player_one_second?)))
            .collect();
        assert_eq!(
            found,
            [
                ("10f66b51", 0),
                ("1ffe89d7", 0),
                ("36b9edc7", 0),
                ("55e98fe1", 1),
                ("8e83fd77", 0),
                ("b45582de", 0),
                ("b89443a0", 0),
                ("bffb3d41", 0),
            ]
        );
        for row in catalogue() {
            if let Some(jack) = row.player_one_second {
                assert!(row.ports[jack].starts_with("PADDLES"), "{}", row.sha1);
            }
        }
    }

    #[test]
    fn a2600_catalogue_puts_the_light_gun_in_the_left_port_of_sentinel() {
        let row = lookup_sha1("fcf5f8a7d6e59a339c2002e3d4084d87deb670fe").unwrap();
        assert_eq!(row.ports, ["LIGHTGUN", "JOYSTICK?"]);
        let guns = catalogue().filter(|row| row.ports.contains(&"LIGHTGUN"));
        assert_eq!(guns.count(), 1);
    }

    #[test]
    fn a2600_mapper_precedence_and_typed_failures() {
        let mut image = alloc::vec![0xea; 8192];
        image[4096] = 0x55;
        image[500..503].copy_from_slice(&[0xad, 0xe9, 0xff]);
        assert_eq!(resolve(&image, None, None).unwrap().scheme, Scheme::E0);
        let extension = resolve(&image, Some("F8s"), None).unwrap();
        assert_eq!(
            (extension.scheme, extension.source),
            (Scheme::F8Sc, MapperSource::Extension)
        );
        assert!(extension.conflicting_hints);
        let explicit = resolve(&image, Some("F8s"), Some(Scheme::Fe)).unwrap();
        assert_eq!(
            (explicit.scheme, explicit.source),
            (Scheme::Fe, MapperSource::Explicit)
        );
        assert!(explicit.conflicting_hints);
        assert_eq!(
            resolve(&image, Some("E78"), Some(Scheme::F6)),
            Err(ResolveError::Mapper(MapperError::InvalidImage {
                scheme: Scheme::F6,
                len: 8192
            })),
        );
        assert_eq!(
            resolve(&image, Some("DPC+"), None),
            Err(ResolveError::Mapper(MapperError::InvalidImage {
                scheme: Scheme::DpcPlus,
                len: 8192
            })),
        );
        assert_eq!(
            resolve(&image, Some("ELF"), None),
            Err(ResolveError::Mapper(MapperError::InvalidImage {
                scheme: Scheme::Elf,
                len: 8192
            })),
        );
        assert_eq!(
            resolve(&[0; 2050], None, None),
            Err(ResolveError::UnresolvedScheme)
        );
        assert_eq!(
            resolve(&image, Some("mp3"), Some(Scheme::F8)),
            Err(ResolveError::NotCartridge)
        );
    }

    #[test]
    fn a2600_unmatched_60_kib_image_has_no_f4_fallback() {
        let mut image = alloc::vec![0xea; 61_440];
        assert_eq!(
            resolve(&image, None, None),
            Err(ResolveError::UnresolvedScheme)
        );

        image[..5].copy_from_slice(b"LENIN");
        let classified = classify(&image, None, None).unwrap();
        assert_eq!(
            (classified.scheme, classified.source),
            (Scheme::Cty, MapperSource::Signature)
        );
    }

    #[test]
    fn a2600_signatures_only_suggest_the_family() {
        let mut image = [0; 8192];
        image[500..503].copy_from_slice(&[0xad, 0xe9, 0xff]);
        image[4096] = 0x02;
        for extension in [None, Some("bin"), Some("e0")] {
            let name = FileName {
                extension,
                ..FileName::default()
            };
            assert_eq!(
                identify_family(name, &image, image.len() as u64, None)
                    .unwrap()
                    .resolve(FamilyChoice::Auto),
                Err(FamilyError::AmbiguousAtari),
            );
        }
    }

    #[test]
    fn a2600_blank_images_do_not_suggest_the_family() {
        for (len, scheme) in [
            (4096, Scheme::Rom2K),
            (8192, Scheme::F8Sc),
            (16_384, Scheme::F6Sc),
            (32_768, Scheme::F4Sc),
        ] {
            for fill in [0x00, 0xff] {
                let mut image = alloc::vec![fill; len];
                let signature = Some((scheme, MapperSource::Signature));
                assert_eq!(detection::probe(&image), signature, "{len} {fill:#x}");
                assert!(!suggests_family(&image, len as u64), "{len} {fill:#x}");

                // The same layout with program bytes keeps its signature.
                for half in image.chunks_exact_mut(2048) {
                    half[0x100] = 0x4c;
                }
                assert_eq!(detection::probe(&image), signature, "{len} {fill:#x}");
                assert!(suggests_family(&image, len as u64), "{len} {fill:#x}");
            }
        }
    }

    #[test]
    fn a2600_full_tail_changes_the_mapper_probe() {
        let mut image = alloc::vec![0; 65_536];
        image[256] = 0xff;
        let len = image.len() as u64;
        assert!(needs_catalogue_digest(len));
        assert_eq!(classify(&image, None, None).unwrap().scheme, Scheme::F0);
        image[65_532..].copy_from_slice(b"EFSC");
        assert_eq!(classify(&image, None, None).unwrap().scheme, Scheme::EfSc);
        assert!(!catalogue_match(&image[..crate::identify::HEAD], len));
    }
}
