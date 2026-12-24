// SPDX-License-Identifier: MPL-2.0
use std::path::Path;

use sha2::{Digest, Sha256};
use top_cart::{identify as cartridge, sms};

pub use top_cart::a8::{
    AtariChoice, AtariResolution, AtariResolveError, Fact as XegsCartFact, resolve_atari_cartridge,
};

pub use cartridge::{
    CartridgeLaunch, DeclaredSystem, Family, FamilyCandidates, FamilyChoice, FamilyError,
    FamilyProvenance, FamilyResolution, Foreign, HEAD, PBC_KEY, PBC_LABEL, ROM_EXTENSIONS,
};

#[must_use]
pub fn has_rom_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(cartridge::has_rom_extension)
}

fn file_name(path: &Path) -> cartridge::FileName<'_> {
    cartridge::FileName {
        base: path.file_name().and_then(|name| name.to_str()),
        extension: path.extension().and_then(|extension| extension.to_str()),
    }
}

/// Check whether a file can be a Mega Drive cartridge, before board selection.
///
/// # Errors
/// Returns the identified reason when the file is not a Mega Drive cartridge.
pub fn identify(path: &Path, head: &[u8], len: u64) -> Result<Option<[u8; 0x200]>, Foreign> {
    cartridge::identify(file_name(path), head, len)
}

/// Read cartridge hints from the ordinary prefix or a complete hash candidate.
///
/// # Errors
/// Returns identification errors encountered while collecting hints.
pub fn identify_family(
    path: Option<&Path>,
    head: &[u8],
    len: u64,
    declared: Option<DeclaredSystem>,
) -> Result<FamilyCandidates, FamilyError> {
    cartridge::identify_family(path.map(file_name).unwrap_or_default(), head, len, declared)
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SmsImageFormat {
    #[default]
    Raw,
    /// The caller explicitly declares a 512-byte copier header.
    Copier512,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SmsPayloadError {
    ShortCopierHeader,
    Length,
}

/// Extract an explicitly described SMS/GG payload and hash every payload byte.
///
/// # Errors
/// Returns an error for a short declared header or an unrepresentable length.
pub fn sms_payload(
    bytes: &[u8],
    format: SmsImageFormat,
) -> Result<(&[u8], sms::PayloadIdentity), SmsPayloadError> {
    let payload = match format {
        SmsImageFormat::Raw => bytes,
        SmsImageFormat::Copier512 => bytes.get(512..).ok_or(SmsPayloadError::ShortCopierHeader)?,
    };
    Ok((
        payload,
        sms::PayloadIdentity {
            bytes: u64::try_from(payload.len()).map_err(|_| SmsPayloadError::Length)?,
            sha256: Sha256::digest(payload).into(),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sms_image(region: u8) -> Vec<u8> {
        let mut image = vec![0; 0x8000];
        image[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
        image[0x7fff] = (region << 4) | 0x0c;
        image
    }

    #[test]
    fn cart_type_names_the_family_and_bare_images_keep_the_older_rules() {
        let path = Some(Path::new("test.car"));
        let mut bytes = vec![0; 16 + 8192];
        bytes[..4].copy_from_slice(b"CART");
        for (id, family) in [(1_u32, Family::Atari8Bit), (19, Family::Atari5200)] {
            bytes[4..8].copy_from_slice(&id.to_be_bytes());
            let found = identify_family(path, &bytes, bytes.len() as u64, None)
                .unwrap()
                .resolve(FamilyChoice::Auto)
                .unwrap();
            assert_eq!(found.family, family);
            assert_eq!(found.provenance, FamilyProvenance::Header);
        }
        let raw = &mut bytes[16..];
        raw[..2].copy_from_slice(&[0xa9, 0x01]);
        let resolve = |path| {
            identify_family(Some(Path::new(path)), raw, raw.len() as u64, None)
                .unwrap()
                .resolve(FamilyChoice::Auto)
        };
        let bare = resolve("test.car").unwrap();
        assert_eq!(bare.family, Family::Atari5200);
        assert_eq!(bare.provenance, FamilyProvenance::Extension);
        assert_eq!(
            resolve("test.rom"),
            Err(FamilyError::Foreign(Foreign::NotCartridge))
        );
    }

    #[test]
    fn atari_cartridge_resolver_preserves_family_evidence_and_requests_raw_choices() {
        use top_cart::{a8, a5200};

        let mut image = vec![0; 16 + 0x8000];
        image[..4].copy_from_slice(b"CART");
        image[4..8].copy_from_slice(&12_u32.to_be_bytes());
        let auto = AtariChoice::Auto;
        assert!(matches!(
            resolve_atari_cartridge(&image, auto, &[]),
            Ok(AtariResolution::Xegs(resolution))
                if resolution.scheme == a8::Scheme::Xegs32
                    && resolution.provenance == a8::Provenance::Header
        ));

        image[4..8].copy_from_slice(&4_u32.to_be_bytes());
        let legacy = a5200::resolve(&image, None).unwrap();
        assert_eq!(legacy.provenance, a5200::Provenance::Header);
        assert_eq!(
            resolve_atari_cartridge(&image, auto, &[]),
            Ok(AtariResolution::Atari5200(legacy))
        );

        image[11] = 1; // Bad checksum: 5200 header cannot settle the family.
        for bytes in [&image[..], &image[16..]] {
            assert!(matches!(
                resolve_atari_cartridge(bytes, auto, &[]),
                Err(AtariResolveError::Xegs(a8::ResolveError::AmbiguousFamily {
                    candidates, ..
                })) if candidates == [
                    a8::CandidateFamily::Atari8Bit,
                    a8::CandidateFamily::Other(Family::Atari5200)
                ]
            ));
        }

        let raw = &image[16..];
        let choice = AtariChoice::Xegs(Some(12));
        let Ok(AtariResolution::Xegs(resolved)) = resolve_atari_cartridge(raw, choice, &[]) else {
            panic!("explicit XEGS mapper was refused");
        };
        let facts = [XegsCartFact {
            sha1: resolved.sha1,
            payload_len: raw.len(),
            type_id: 5,
        }];
        assert!(matches!(
            resolve_atari_cartridge(raw, auto, &facts),
            Ok(AtariResolution::Xegs(resolution))
                if resolution.scheme == a8::Scheme::Db32
                    && resolution.provenance == a8::Provenance::Hash
        ));
        assert!(matches!(
            resolve_atari_cartridge(&[0; 0x800], auto, &[]),
            Ok(AtariResolution::Xegs(resolution)) if resolution.scheme == a8::Scheme::Standard2
        ));
    }

    #[test]
    fn computer_media_and_programs_are_not_library_content() {
        for name in [
            "a.atr", "a.xfd", "a.atx", "a.cas", "a.xex", "a.obx", "a.exe", "a.com",
        ] {
            assert!(!has_rom_extension(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn atari_5200_extensions_select_only_the_family() {
        let mut bytes = [0xff; 4096];
        bytes[..2].copy_from_slice(&[0xa9, 0xa5]);
        for path in ["test.A52", "test.car"].map(Path::new) {
            assert!(has_rom_extension(path));
            let candidates = identify_family(Some(path), &bytes, 4096, None).unwrap();
            let resolution = candidates.resolve(FamilyChoice::Auto).unwrap();
            assert_eq!(resolution.family, Family::Atari5200);
            assert_eq!(resolution.provenance, FamilyProvenance::Extension);
            assert_eq!(
                candidates.resolve_launch(FamilyChoice::Auto, true),
                Err(FamilyError::Foreign(Foreign::OtherSystem("Atari 5200")))
            );
        }
    }

    #[test]
    fn pbc_selection_keeps_the_sms_family_and_refuses_foreign_payloads() {
        let resolve = |payload: &[u8], pbc| {
            identify_family(None, payload, payload.len() as u64, None)?
                .resolve_launch(FamilyChoice::Auto, pbc)
        };
        let sms = sms_image(4);
        let auto = resolve(&sms, false).unwrap();
        assert_eq!(auto.payload.family, Family::MasterSystem);
        assert!(!auto.pbc);
        for payload in [&sms[..], &[0x76, 0x00]] {
            let launch = resolve(payload, true).unwrap();
            assert!(launch.pbc);
            assert_eq!(launch.payload.family, Family::MasterSystem);
            assert_eq!(launch.payload.provenance, FamilyProvenance::Explicit);
        }
        let mut md = sms.clone();
        md[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        assert_eq!(
            resolve(&md, true),
            Err(FamilyError::Foreign(Foreign::OtherSystem("Mega Drive")))
        );
        assert_eq!(
            resolve(&sms_image(6), true),
            Err(FamilyError::Foreign(Foreign::OtherSystem("Game Gear")))
        );
        md[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
        assert_eq!(resolve(&md, true), Err(FamilyError::Foreign(Foreign::S32x)));
    }

    #[test]
    fn headerless_sg_sc_use_extension_declaration_or_anonymous_retry() {
        let image = vec![0; 0x8000];
        let len = image.len() as u64;
        let anonymous = identify_family(None, &image, len, None).unwrap();
        assert_eq!(
            anonymous.resolve(FamilyChoice::Auto),
            Err(FamilyError::Foreign(Foreign::NotCartridge))
        );
        for (names, family) in [
            (["boot.SG", "boot.sg1000"], Family::Sg1000),
            (["boot.SC", "boot.sc3000"], Family::Sc3000),
        ] {
            for path in names.map(Path::new) {
                assert!(has_rom_extension(path));
                assert_eq!(
                    identify(path, &image, len),
                    Err(Foreign::OtherSystem(family.label()))
                );
                let candidates = identify_family(Some(path), &image, len, None).unwrap();
                assert_eq!(
                    candidates.resolve(FamilyChoice::Auto).unwrap().family,
                    family
                );
                let gg = sms_image(6);
                let candidates = identify_family(Some(path), &gg, len, None).unwrap();
                assert_eq!(
                    candidates.resolve(FamilyChoice::Auto),
                    Err(FamilyError::Ambiguous {
                        first: family,
                        second: Family::GameGear,
                    })
                );
                assert!(
                    candidates
                        .resolve(FamilyChoice::Explicit(family))
                        .unwrap()
                        .conflicting_hints
                );
            }
            assert_eq!(
                anonymous
                    .resolve(FamilyChoice::Explicit(family))
                    .unwrap()
                    .family,
                family
            );
            let declared =
                identify_family(None, &image, len, Some(DeclaredSystem::Supported(family)))
                    .unwrap();
            assert_eq!(
                declared.resolve(FamilyChoice::Auto).unwrap().provenance,
                FamilyProvenance::Declaration
            );
        }
    }

    #[test]
    fn family_conflicts_are_typed_and_explicit_choice_reports_them() {
        let mut image = sms_image(7);
        let probe =
            |path, data: &[u8]| identify_family(path, data, data.len() as u64, None).unwrap();
        let sms = Family::MasterSystem;
        let gg = Family::GameGear;
        let md = Family::MegaDrive;
        let auto = FamilyChoice::Auto;

        let from_sms_extension = probe(Some(Path::new("boot.SmS")), &image);
        assert_eq!(
            from_sms_extension.resolve(auto),
            Err(FamilyError::Ambiguous {
                first: sms,
                second: gg
            })
        );
        image[0x7fff] = 0x4c;
        assert_eq!(
            probe(Some(Path::new("boot.gg")), &image).resolve(auto),
            Err(FamilyError::Ambiguous {
                first: gg,
                second: sms,
            })
        );
        image[0x100..0x104].copy_from_slice(b"SEGA");
        for path in [None, Some(Path::new("boot.bin"))] {
            let candidate = probe(path, &image);
            assert_eq!(
                candidate.resolve(auto),
                Err(FamilyError::Ambiguous {
                    first: md,
                    second: sms
                })
            );
            assert_eq!(
                candidate.resolve(FamilyChoice::Explicit(sms)),
                Ok(FamilyResolution {
                    family: sms,
                    provenance: FamilyProvenance::Explicit,
                    conflicting_hints: true,
                })
            );
        }
        assert_eq!(
            from_sms_extension
                .resolve(FamilyChoice::Explicit(gg))
                .unwrap()
                .family,
            gg
        );
    }

    #[test]
    fn weak_vectors_yield_to_an_eight_bit_extension_or_header() {
        let mut image = vec![0; 0x8000];
        image[..4].copy_from_slice(&0xff_fe00_u32.to_be_bytes());
        image[4..8].copy_from_slice(&0x0200_u32.to_be_bytes());
        let probe = |path, data: &[u8]| {
            identify_family(Some(Path::new(path)), data, data.len() as u64, None)
                .unwrap()
                .resolve(FamilyChoice::Auto)
                .unwrap()
        };
        assert_eq!(probe("boot.bin", &image).family, Family::MegaDrive);
        assert_eq!(probe("boot.sms", &image).family, Family::MasterSystem);
        assert_eq!(probe("boot.gg", &image).family, Family::GameGear);
        image[0x7ff0..].copy_from_slice(&sms_image(5)[0x7ff0..]);
        assert_eq!(
            probe("boot.bin", &image),
            FamilyResolution {
                family: Family::GameGear,
                provenance: FamilyProvenance::Header,
                conflicting_hints: false,
            }
        );
    }

    #[test]
    fn matching_extension_and_header_resolve_dual_signatures() {
        for (region, name, family) in [
            (4, "boot.sms", Family::MasterSystem),
            (6, "boot.gg", Family::GameGear),
            (4, "boot.md", Family::MegaDrive),
            (4, "boot.GeN", Family::MegaDrive),
            (6, "boot.smd", Family::MegaDrive),
        ] {
            let mut image = sms_image(region);
            image[..4].copy_from_slice(&0xff_fe00_u32.to_be_bytes());
            image[4..8].copy_from_slice(&0x0200_u32.to_be_bytes());
            for signature in [b"SEGA".as_slice(), b" SEGA", b"  SEGA"] {
                image[0x100..0x110].fill(0);
                image[0x100..0x100 + signature.len()].copy_from_slice(signature);
                let candidate =
                    identify_family(Some(Path::new(name)), &image, image.len() as u64, None)
                        .unwrap();
                assert!(candidate.md_header);
                assert!(candidate.md_vectors);
                assert_eq!(
                    candidate.resolve(FamilyChoice::Auto),
                    Ok(FamilyResolution {
                        family,
                        provenance: FamilyProvenance::Header,
                        conflicting_hints: true,
                    })
                );
                let override_family = if family == Family::MegaDrive {
                    Family::from(sms::Header::parse(&image).unwrap().system().unwrap())
                } else {
                    Family::MegaDrive
                };
                assert_eq!(
                    candidate.resolve(FamilyChoice::Explicit(override_family)),
                    Ok(FamilyResolution {
                        family: override_family,
                        provenance: FamilyProvenance::Explicit,
                        conflicting_hints: true,
                    })
                );
            }
        }
    }

    #[test]
    fn leading_space_md_header_competes_with_eight_bit_headers() {
        for region in 3..=7 {
            let mut image = sms_image(region);
            image[0x100..0x105].copy_from_slice(b" SEGA");
            let family = Family::from(sms::Header::parse(&image).unwrap().system().unwrap());
            for path in [None, Some(Path::new("boot.bin"))] {
                let candidate = identify_family(path, &image, image.len() as u64, None).unwrap();
                assert!(candidate.md_header);
                assert_eq!(
                    candidate.resolve(FamilyChoice::Auto),
                    Err(FamilyError::Ambiguous {
                        first: Family::MegaDrive,
                        second: family,
                    })
                );
                assert!(
                    candidate
                        .resolve(FamilyChoice::Explicit(family))
                        .unwrap()
                        .conflicting_hints
                );
            }
        }
    }

    #[test]
    fn unclassified_tmr_header_is_a_hint_with_a_matching_md_extension() {
        let mut image = sms_image(0);
        image[0x100..0x104].copy_from_slice(b"SEGA");
        for (name, conflicting_hints) in [("boot.md", true), ("boot.bin", false)] {
            assert_eq!(
                identify_family(Some(Path::new(name)), &image, image.len() as u64, None)
                    .unwrap()
                    .resolve(FamilyChoice::Auto),
                Ok(FamilyResolution {
                    family: Family::MegaDrive,
                    provenance: FamilyProvenance::Header,
                    conflicting_hints,
                })
            );
        }
    }

    #[test]
    fn md_extensions_are_conflicting_family_hints() {
        for name in ["boot.md", "boot.GeN"] {
            for region in [4, 6] {
                let image = sms_image(region);
                let family = Family::from(sms::Header::parse(&image).unwrap().system().unwrap());
                let candidate =
                    identify_family(Some(Path::new(name)), &image, image.len() as u64, None)
                        .unwrap();
                assert_eq!(candidate.extension, Some(Family::MegaDrive));
                assert_eq!(
                    candidate.resolve(FamilyChoice::Auto),
                    Err(FamilyError::Ambiguous {
                        first: Family::MegaDrive,
                        second: family,
                    })
                );
                let selected = candidate.resolve(FamilyChoice::Explicit(family)).unwrap();
                assert_eq!(selected.provenance, FamilyProvenance::Explicit);
                assert!(selected.conflicting_hints);
            }
        }
    }

    #[test]
    fn non_identifying_eight_bit_header_needs_override_despite_vectors() {
        for region in (0..=15).filter(|region| !(3..=7).contains(region)) {
            let mut image = sms_image(region);
            image[..4].copy_from_slice(&0xff_fe00_u32.to_be_bytes());
            image[4..8].copy_from_slice(&0x0200_u32.to_be_bytes());
            for path in [
                None,
                Some(Path::new("boot.bin")),
                Some(Path::new("boot.md")),
                Some(Path::new("boot.gen")),
            ] {
                let candidate = identify_family(path, &image, image.len() as u64, None).unwrap();
                assert!(candidate.md_vectors);
                assert!(candidate.sega_header.is_some());
                assert_eq!(
                    candidate.resolve(FamilyChoice::Auto),
                    Err(FamilyError::Foreign(Foreign::NotCartridge))
                );
                for family in [Family::MegaDrive, Family::MasterSystem, Family::GameGear] {
                    assert_eq!(
                        candidate
                            .resolve(FamilyChoice::Explicit(family))
                            .unwrap()
                            .family,
                        family
                    );
                }
            }
        }
    }

    #[test]
    fn md_only_family_results_keep_legacy_validation_and_provenance() {
        let mut image = vec![0; 0x8000];
        image[..4].copy_from_slice(&0xff_fe00_u32.to_be_bytes());
        image[4..8].copy_from_slice(&0x0200_u32.to_be_bytes());
        for signature in [b"".as_slice(), b"SEGA", b" SEGA", b"  SEGA"] {
            image[0x100..0x110].fill(0);
            image[0x100..0x100 + signature.len()].copy_from_slice(signature);
            for name in ["boot", "boot.bin", "boot.md", "boot.gen"] {
                let path = Path::new(name);
                assert!(identify(path, &image, image.len() as u64).is_ok());
                assert_eq!(
                    identify_family(Some(path), &image, image.len() as u64, None)
                        .unwrap()
                        .resolve(FamilyChoice::Auto),
                    Ok(FamilyResolution {
                        family: Family::MegaDrive,
                        provenance: if signature.is_empty() {
                            FamilyProvenance::Vectors
                        } else {
                            FamilyProvenance::Header
                        },
                        conflicting_hints: false,
                    })
                );
            }
        }
        // Preserve the legacy rejection of text containing a space signature.
        let mut text = vec![b' '; 0x8000];
        text[0x100..0x105].copy_from_slice(b" SEGA");
        for name in ["boot.bin", "boot.md", "boot.gen"] {
            let path = Path::new(name);
            assert_eq!(
                identify(path, &text, text.len() as u64),
                Err(Foreign::NotCartridge)
            );
            assert_eq!(
                identify_family(Some(path), &text, text.len() as u64, None)
                    .unwrap()
                    .resolve(FamilyChoice::Auto),
                Err(FamilyError::Foreign(Foreign::NotCartridge))
            );
        }
        // A filename alone must not bypass the existing MD validation.
        image.fill(0);
        for name in ["boot.md", "boot.gen"] {
            assert!(
                identify_family(Some(Path::new(name)), &image, image.len() as u64, None)
                    .unwrap()
                    .resolve(FamilyChoice::Auto)
                    .is_err()
            );
        }
    }

    #[test]
    fn full_digest_covers_tail_and_unreachable_rom() {
        let mut image = vec![0; 16 * 1024 + 512];
        image[16 * 1024..].fill(0x6a);
        let (raw, id) = sms_payload(&image, SmsImageFormat::Raw).unwrap();
        assert_eq!(raw, image);
        assert_eq!(id.bytes, 16 * 1024 + 512);
        assert_eq!(id.sha256, <[u8; 32]>::from(Sha256::digest(&image)));
        let mut container = vec![0x29; 512];
        container.extend(&image);
        assert_eq!(
            sms_payload(&container, SmsImageFormat::Copier512),
            Ok((raw, id))
        );
        assert_eq!(
            sms_payload(&image[..511], SmsImageFormat::Copier512),
            Err(SmsPayloadError::ShortCopierHeader)
        );
        assert_ne!(sms_payload(&container, SmsImageFormat::Raw).unwrap().1, id);

        let mut oversized = vec![0; 5 * 1024 * 1024 + 1];
        let before = sms_payload(&oversized, SmsImageFormat::Raw).unwrap().1;
        *oversized.last_mut().unwrap() = 0xb1;
        let (after, id) = sms_payload(&oversized, SmsImageFormat::Raw).unwrap();
        assert_eq!(after, oversized);
        assert_eq!(id.bytes, 5 * 1024 * 1024 + 1);
        assert_ne!(id.sha256, before.sha256);
    }

    #[test]
    fn lynx_family_recognizes_headers_and_raw_extension() {
        let mut bytes = [0; 65];
        for (name, magic, provenance) in [
            ("game.lnx", *b"LYNX", FamilyProvenance::Header),
            ("game.bin", *b"LNX2", FamilyProvenance::Header),
            ("game.LYX", [0; 4], FamilyProvenance::Extension),
        ] {
            let path = Path::new(name);
            bytes[..4].copy_from_slice(&magic);
            assert!(has_rom_extension(path));
            let result = identify_family(Some(path), &bytes, bytes.len() as u64, None)
                .unwrap()
                .resolve(FamilyChoice::Auto)
                .unwrap();
            assert_eq!(result.family, Family::Lynx);
            assert_eq!(result.provenance, provenance);
            assert_eq!(result.family.frame_cut(), 1);
            assert_eq!(result.family.label(), "Atari Lynx");
        }

        // An iNES header names its own family over the Lynx extension.
        bytes[..4].copy_from_slice(b"NES\x1a");
        let renamed = identify_family(
            Some(Path::new("renamed.lyx")),
            &bytes,
            bytes.len() as u64,
            None,
        )
        .unwrap()
        .resolve(FamilyChoice::Auto)
        .unwrap();
        assert_eq!(renamed.family, Family::Nes);
        assert_eq!(renamed.provenance, FamilyProvenance::Header);
    }

    #[test]
    fn coleco_vision_is_named_by_its_extension_or_by_an_unclaimed_header() {
        let resolve = |name: &str, bytes: &[u8]| {
            identify_family(Some(Path::new(name)), bytes, bytes.len() as u64, None)
                .and_then(|family| family.resolve(FamilyChoice::Auto))
        };
        let mut image = vec![0; 0x4000];
        let named = resolve("game.col", &image).unwrap();
        assert_eq!(named.family, Family::Coleco);
        assert_eq!(named.provenance, FamilyProvenance::Extension);
        assert!(has_rom_extension(Path::new("GAME.COL")));

        // Without the extension, only the two header bytes tell.
        assert!(resolve("game.rom", &image).is_err());
        for header in [[0xaa, 0x55], [0x55, 0xaa]] {
            image[..2].copy_from_slice(&header);
            let found = resolve("game.rom", &image).unwrap();
            assert_eq!(found.family, Family::Coleco);
            assert_eq!(found.provenance, FamilyProvenance::Header);
        }
        // They do not outrank another system's extension or header.
        for (name, family) in [
            ("game.sg", Family::Sg1000),
            ("game.sms", Family::MasterSystem),
            ("game.a26", Family::Atari2600),
        ] {
            assert_eq!(resolve(name, &image).unwrap().family, family, "{name}");
        }
        image[..4].copy_from_slice(b"NES\x1a");
        assert_eq!(resolve("game.col", &image).unwrap().family, Family::Nes);
    }

    #[test]
    fn only_the_name_or_the_player_selects_a_family_without_a_signature() {
        let bytes = [0; 2048];
        let resolve = |name, bytes: &[u8], choice| {
            let path = Path::new(name);
            assert!(has_rom_extension(path), "{name}");
            identify_family(Some(path), bytes, bytes.len() as u64, None)
                .and_then(|candidates| candidates.resolve(choice))
                .map(|resolution| resolution.family)
        };
        // A signature outranks the name.
        let mut nes = vec![0; 16 + 0x4000];
        nes[..6].copy_from_slice(b"NES\x1a\x01\0");
        for (family, name) in [
            (Family::Odyssey2, "game.o2"),
            (Family::VirtualBoy, "game.vb"),
            (Family::Channelf, "game.chf"),
        ] {
            let explicit = FamilyChoice::Explicit(family);
            assert_eq!(resolve(name, &bytes, FamilyChoice::Auto), Ok(family));
            assert_eq!(resolve("game.bin", &bytes, explicit), Ok(family));
            assert_ne!(resolve("game.bin", &bytes, FamilyChoice::Auto), Ok(family));
            assert_ne!(resolve(name, &nes, FamilyChoice::Auto), Ok(family));
        }
    }

    #[test]
    fn lynx_object_requires_both_signature_fields_and_a_payload() {
        let path = Path::new("game.O");
        assert!(has_rom_extension(path));
        let header = [
            0x80, 0x08, 0x04, 0x00, 0x00, 0x0b, b'B', b'S', b'9', b'3', 0x00,
        ];
        let identify = |bytes: &[u8]| identify_family(Some(path), bytes, bytes.len() as u64, None);
        let candidates = identify(&header).unwrap();
        assert_eq!(
            candidates.resolve(FamilyChoice::Auto).unwrap().family,
            Family::Lynx
        );
        assert_eq!(
            candidates.resolve_launch(FamilyChoice::Auto, true),
            Err(FamilyError::Foreign(Foreign::OtherSystem("Atari Lynx")))
        );
        let mut bad_prefix = header;
        bad_prefix[0] = 0;
        let mut bad_suffix = header;
        bad_suffix[6] = 0;
        for bytes in [
            &bad_prefix[..],
            &bad_suffix[..],
            &header[..10],
            b"\x7fELFobject",
        ] {
            assert_eq!(
                identify(bytes),
                Err(FamilyError::Foreign(Foreign::NotCartridge))
            );
        }
    }

    #[test]
    fn gb_extensions_are_recognized_for_archive_and_family_routing() {
        let mut raw = vec![0u8; 0x8000];
        raw[0] = 0x00;
        raw[1] = 0xc3;
        for (name, expected) in [
            ("game.gb", Family::GameBoy),
            ("game.sgb", Family::GameBoy),
            ("game.gbc", Family::GameBoyColor),
            ("game.cgb", Family::GameBoyColor),
        ] {
            let path = Path::new(name);
            assert!(has_rom_extension(path), "{name}");
            let found = identify_family(Some(path), &raw, raw.len() as u64, None)
                .unwrap()
                .resolve(FamilyChoice::Auto)
                .unwrap();
            assert_eq!(found.family, expected, "{name}");
            assert_eq!(found.family.frame_cut(), 3);
        }
    }

    #[test]
    fn snes_extensions_are_recognized_for_archive_and_family_routing() {
        let mut raw = vec![0u8; 0x8000];
        raw[0] = 0x78;
        raw[1] = 0xdb;
        for name in ["game.sfc", "game.smc", "game.swc", "game.fig", "GAME.SFC"] {
            let path = Path::new(name);
            assert!(has_rom_extension(path), "{name}");
            let candidates = identify_family(Some(path), &raw, raw.len() as u64, None).unwrap();
            let found = candidates.resolve(FamilyChoice::Auto).unwrap();
            assert_eq!(found.family, Family::Snes, "{name}");
            assert_eq!(found.family.frame_cut(), 1);
            assert_eq!(found.family.label(), "Super Nintendo");
            assert_eq!(
                candidates.resolve_launch(FamilyChoice::Auto, true),
                Err(FamilyError::Foreign(Foreign::OtherSystem("Super Nintendo")))
            );
        }
    }

    #[test]
    fn nes_extensions_and_headers_are_recognized_for_archive_and_family_routing() {
        let mut ines = vec![0u8; 16 + 16 * 1024];
        ines[..4].copy_from_slice(b"NES\x1a");
        ines[4] = 1;
        for name in ["game.nes", "game.unf", "game.unif", "GAME.NES"] {
            let path = Path::new(name);
            assert!(has_rom_extension(path), "{name}");
            let candidates = identify_family(Some(path), &ines, ines.len() as u64, None).unwrap();
            let found = candidates.resolve(FamilyChoice::Auto).unwrap();
            assert_eq!(found.family, Family::Nes, "{name}");
            assert_eq!(found.family.frame_cut(), 1);
            assert_eq!(found.family.label(), "NES / Famicom");
            assert_eq!(
                candidates.resolve_launch(FamilyChoice::Auto, true),
                Err(FamilyError::Foreign(Foreign::OtherSystem("NES / Famicom")))
            );
        }
    }

    #[test]
    fn fds_extensions_and_headers_are_recognized_for_archive_and_family_routing() {
        let mut fds = vec![0u8; 16 + 65_500];
        fds[..4].copy_from_slice(b"FDS\x1a");
        fds[4] = 1;
        fds[16..31].copy_from_slice(b"\x01*NINTENDO-HVC*");
        fds[16 + 56] = 2;
        let mut qd = vec![0u8; 65_536];
        qd[..15].copy_from_slice(b"\x01*NINTENDO-HVC*");
        qd[58] = 2;
        for (name, bytes) in [
            ("disk.fds", fds.as_slice()),
            ("DISK.FDS", fds.as_slice()),
            ("disk.qd", qd.as_slice()),
            ("DISK.QD", qd.as_slice()),
        ] {
            let path = Path::new(name);
            assert!(has_rom_extension(path), "{name}");
            let candidates =
                identify_family(Some(path), &bytes[..HEAD], bytes.len() as u64, None).unwrap();
            let found = candidates.resolve(FamilyChoice::Auto).unwrap();
            assert_eq!(found.family, Family::Fds, "{name}");
            assert_eq!(found.family.frame_cut(), 1);
            assert_eq!(found.family.label(), "Famicom Disk System");
            assert_eq!(
                candidates.resolve_launch(FamilyChoice::Auto, true),
                Err(FamilyError::Foreign(Foreign::OtherSystem(
                    "Famicom Disk System"
                )))
            );
        }
    }
}

#[cfg(test)]
mod a7800_tests {
    use super::*;

    fn resolve(name: &str, data: &[u8], choice: FamilyChoice) -> Result<Family, FamilyError> {
        identify_family(Some(Path::new(name)), data, data.len() as u64, None)?
            .resolve(choice)
            .map(|resolution| resolution.family)
    }

    #[test]
    fn a78_routes_by_suffix_or_magic_even_with_an_invalid_envelope() {
        assert_eq!(
            resolve("test.A78", &[], FamilyChoice::Auto),
            Ok(Family::Atari7800)
        );
        assert_eq!(
            resolve("test.bin", b"\x05ATARI7800", FamilyChoice::Auto),
            Ok(Family::Atari7800)
        );
    }

    #[test]
    fn plausible_7800_footer_cannot_reclassify_existing_bin_families() {
        let mut bytes = vec![0; 0x1_0000];
        let tail = bytes.len() - 8;
        bytes[tail..tail + 6].copy_from_slice(&[0xff, 0xe3, 0, 0, 0x10, 0xe0]);
        let auto = FamilyChoice::Auto;
        assert_eq!(
            resolve("test.bin", &bytes, auto),
            Err(FamilyError::AmbiguousAtari)
        );
        assert_eq!(
            resolve(
                "test.bin",
                &bytes,
                FamilyChoice::Explicit(Family::Atari7800)
            ),
            Ok(Family::Atari7800)
        );
        assert_eq!(
            resolve(
                "test.bin",
                &bytes,
                FamilyChoice::Explicit(Family::Atari2600)
            ),
            Ok(Family::Atari2600)
        );
        bytes[0x100..0x104].copy_from_slice(b"SEGA");
        assert_eq!(resolve("test.bin", &bytes, auto), Ok(Family::MegaDrive));
        bytes[0x100..0x104].fill(0);
        bytes[..4].copy_from_slice(b"NES\x1a");
        assert_eq!(resolve("test.bin", &bytes, auto), Ok(Family::Nes));
        bytes[..4].copy_from_slice(b"LYNX");
        assert_eq!(resolve("test.bin", &bytes, auto), Ok(Family::Lynx));
    }

    #[test]
    fn recognized_a78_and_md_headers_require_family_choice() {
        let mut bytes = vec![0; 0x8000];
        bytes[0] = 4;
        bytes[1..10].copy_from_slice(b"ATARI7800");
        bytes[0x100..0x104].copy_from_slice(b"SEGA");
        assert_eq!(
            resolve("test.bin", &bytes, FamilyChoice::Auto),
            Err(FamilyError::Ambiguous {
                first: Family::Atari7800,
                second: Family::MegaDrive,
            })
        );
        assert_eq!(
            resolve(
                "test.bin",
                &bytes,
                FamilyChoice::Explicit(Family::MegaDrive)
            ),
            Ok(Family::MegaDrive)
        );
    }
}
