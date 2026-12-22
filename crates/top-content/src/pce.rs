// SPDX-License-Identifier: MPL-2.0
//! PC Engine / `TurboGrafx`-16 `HuCard` loading and Games Express CD boot
//! firmware selection.
//!
//! The image rules and the card page map are [`top_cart::pce`]; this adds the
//! file name and the patch chain, so hosts need not depend on `top-cart`.

use std::{fmt, path::Path};

use top_cart::pce::{GAMES_EXPRESS_BLUE, GAMES_EXPRESS_GREEN, strip_copier_header};
use top_core::pce::{
    PceProfile,
    cd::{CdBoard, CdUnit, FirmwareRole, GamesExpressHardwareError},
};

pub use top_cart::pce::{
    CardPlan, Digests, Encoding, EncodingSource, KNOWN_DUMPS, KnownDump, Mapper, MapperChoice,
    Options, PageTarget, PlanError, PrepareError, Prepared, Region, encoding_from_reset_vector,
    known_dump, sf2_source_page,
};

use crate::{
    Foreign, PceCdEvidence, identify,
    patch::{self, PatchError},
};

/// Whether a file is recognised as a `HuCard`: a `.pce` or `.sgx` name and no
/// other system's signature.
#[must_use]
pub fn is_hucard(path: &Path, head: &[u8], len: u64) -> bool {
    identify(path, head, len) == Err(Foreign::OtherSystem(top_cart::identify::PC_ENGINE_LABEL))
}

/// Why a `HuCard` did not load.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HuCardError {
    Image(PlanError),
    /// The bit order cannot be told from the image; set
    /// [`Options::encoding`].
    AmbiguousEncoding,
    Patch(PatchError),
}

impl fmt::Display for HuCardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Image(error) => error.fmt(f),
            Self::AmbiguousEncoding => f.write_str(
                "The bit order of this HuCard cannot be determined. Choose CPU order or bit-reversed.",
            ),
            Self::Patch(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for HuCardError {}

/// Prepare a card from the bytes of the file the user chose. Patches apply in
/// order to the headerless CPU-order image.
///
/// # Errors
/// Returns why the image cannot be mapped or a patch cannot be applied.
pub fn prepare_hucard(
    bytes: &[u8],
    options: Options,
    patches: &[&[u8]],
) -> Result<Prepared, HuCardError> {
    top_cart::pce::prepare(bytes, options, |rom| {
        patches.iter().try_fold(rom, |rom, bytes| {
            let format = patch::detect(bytes).ok_or(PatchError::UnknownFormat)?;
            patch::apply(format, &rom, bytes)
        })
    })
    .map_err(|error| match error {
        PrepareError::Plan(error) => HuCardError::Image(error),
        PrepareError::AmbiguousEncoding => HuCardError::AmbiguousEncoding,
        PrepareError::Patch(error) => HuCardError::Patch(error),
    })
}

/// Games Express slot firmware ready to supply to
/// [`top_core::pce::cd::CdBoot`].
#[derive(Debug, Eq, PartialEq)]
pub struct GamesExpressBoot {
    pub board: CdBoard,
    pub firmware: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GamesExpressBootError {
    MissingDiscEvidence,
    ConflictingDiscEvidence,
    MissingCdUnit,
    Hardware(GamesExpressHardwareError),
    MissingFirmware,
    UnknownFirmware,
}

impl fmt::Display for GamesExpressBootError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MissingDiscEvidence => "The disc has no Games Express boot signature.",
            Self::ConflictingDiscEvidence => "The disc has both licensed PC Engine CD and Games Express boot signatures.",
            Self::MissingCdUnit => "Games Express requires an installed CD unit.",
            Self::Hardware(error) => return error.fmt(f),
            Self::MissingFirmware => "Choose a Games Express blue or green firmware image.",
            Self::UnknownFirmware => "The firmware does not match the SHA-1 and size of a Games Express blue or green card.",
        })
    }
}

impl std::error::Error for GamesExpressBootError {}

/// Resolve the Games Express boot ROM after selecting the PC Engine CD family.
/// The disc evidence selects Games Express. The chosen image's normalized
/// SHA-1 and size select blue or green. Both revisions use the same hardware
/// matrix, and the disc signatures carry no card revision information.
///
/// # Errors
/// Refuses absent or conflicting PCE boot evidence, unsupported hardware,
/// or missing or unrecognized firmware.
pub fn resolve_games_express(
    evidence: PceCdEvidence,
    profile: PceProfile,
    unit: Option<CdUnit>,
    firmware: Option<&[u8]>,
) -> Result<GamesExpressBoot, GamesExpressBootError> {
    use GamesExpressBootError as Error;
    if evidence.games_express.is_none() {
        return Err(Error::MissingDiscEvidence);
    }
    if evidence.licensed {
        return Err(Error::ConflictingDiscEvidence);
    }
    let unit = unit.ok_or(Error::MissingCdUnit)?;
    unit.validate_games_express(profile)
        .map_err(Error::Hardware)?;

    let firmware = firmware.ok_or(Error::MissingFirmware)?;
    let (body, _) = strip_copier_header(firmware);
    if body.len() != GAMES_EXPRESS_BLUE.0 && body.len() != GAMES_EXPRESS_GREEN.0 {
        return Err(Error::UnknownFirmware);
    }
    let prepared =
        prepare_hucard(firmware, Options::default(), &[]).map_err(|_| Error::UnknownFirmware)?;
    let role = games_express_role((prepared.identity.len, prepared.identity.sha1))
        .ok_or(Error::UnknownFirmware)?;
    Ok(GamesExpressBoot {
        board: CdBoard {
            unit,
            firmware: role,
        },
        firmware: prepared.rom,
    })
}

fn games_express_role(identity: (usize, [u8; 20])) -> Option<FirmwareRole> {
    match identity {
        GAMES_EXPRESS_BLUE => Some(FirmwareRole::GamesExpressBlue),
        GAMES_EXPRESS_GREEN => Some(FirmwareRole::GamesExpressGreen),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GamesExpressEvidence::HackerMarker;

    fn card() -> Vec<u8> {
        let mut rom = vec![0x01; 0x8000];
        rom[0x1ffe..0x2000].copy_from_slice(&[0x00, 0xe0]);
        rom
    }

    #[test]
    fn hucard_recognition_needs_the_pce_name() {
        let rom = card();
        let len = rom.len() as u64;
        assert!(is_hucard(Path::new("card.PCE"), &rom, len));
        assert!(is_hucard(Path::new("card.sgx"), &rom, len));
        for name in ["card.bin", "card"] {
            assert!(!is_hucard(Path::new(name), &rom, len), "{name}");
        }
        assert!(!is_hucard(Path::new("card.pce"), b"PK\x03\x04", 4));
    }

    #[test]
    fn patch_applies_after_header_and_bit_order() {
        let mut file = vec![0xaa; 512];
        file.extend(card().iter().map(|byte| byte.reverse_bits()));
        // IPS: one byte, 0x55, at offset 0.
        let ips: &[u8] = b"PATCH\x00\x00\x00\x00\x01\x55EOF";
        let options = Options {
            encoding: Some(Encoding::BitReversed),
            ..Options::default()
        };
        let plain = prepare_hucard(&file, options, &[]).unwrap();
        assert_eq!(plain.rom, card());
        let patched = prepare_hucard(&file, options, &[ips]).unwrap();
        assert_eq!(patched.rom[0], 0x55);
        assert_eq!(patched.rom[1..], card()[1..]);
        assert_eq!(patched.source, plain.source);
        assert_ne!(patched.identity, plain.identity);
        assert_eq!(
            prepare_hucard(&file, options, &[b"no"]),
            Err(HuCardError::Patch(PatchError::UnknownFormat))
        );
    }

    #[test]
    fn games_express_roles_require_normalized_digest_and_size() {
        for ((len, digest), role) in [
            (GAMES_EXPRESS_BLUE, FirmwareRole::GamesExpressBlue),
            (GAMES_EXPRESS_GREEN, FirmwareRole::GamesExpressGreen),
        ] {
            assert_eq!(games_express_role((len, digest)), Some(role));
            assert_eq!(
                known_dump(len, digest).unwrap().encoding,
                Encoding::CpuOrder
            );
            assert_eq!(games_express_role((len, [0; 20])), None);
            assert_eq!(games_express_role((len / 2, digest)), None);
        }
    }

    #[test]
    fn games_express_refuses_no_unit_and_same_size_unknown_image() {
        let evidence = PceCdEvidence {
            licensed: false,
            games_express: Some(HackerMarker),
        };
        let rom = card();
        let profile = PceProfile::default();
        assert_eq!(
            resolve_games_express(evidence, profile, None, Some(&rom)),
            Err(GamesExpressBootError::MissingCdUnit)
        );
        assert_eq!(
            resolve_games_express(evidence, profile, Some(CdUnit::Ifu30), Some(&rom)),
            Err(GamesExpressBootError::UnknownFirmware)
        );
        assert_eq!(
            resolve_games_express(evidence, profile, Some(CdUnit::TurboGrafxCd), Some(&rom)),
            Err(GamesExpressBootError::Hardware(
                GamesExpressHardwareError::TurboGrafxCd
            ))
        );
    }
}
