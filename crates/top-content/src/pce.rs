// SPDX-License-Identifier: MPL-2.0
//! PC Engine / `TurboGrafx`-16 `HuCard` loading: recognition and the
//! strip → normalize → patch → hash order.
//!
//! The image rules and the card page map are [`top_cart::pce`]; this adds the
//! file name and the patch chain, so hosts need not depend on `top-cart`.

use std::{fmt, path::Path};

pub use top_cart::pce::{
    CardPlan, Digests, Encoding, EncodingSource, KNOWN_DUMPS, KnownDump, Mapper, MapperChoice,
    Options, PageTarget, PlanError, PrepareError, Prepared, Region, encoding_from_reset_vector,
    known_dump, sf2_source_page,
};

use crate::{
    Foreign, identify,
    patch::{self, PatchError},
};

/// Whether a file is recognised as a `HuCard`: a `.pce` name and no other
/// system's signature. `.sgx` is not recognised.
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

#[cfg(test)]
mod tests {
    use super::*;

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
        for name in ["card.bin", "card.sgx", "card"] {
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
}
