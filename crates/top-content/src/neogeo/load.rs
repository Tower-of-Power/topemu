// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge loader: a verified prepared image with typed errors (I-NG-PREP1).
//!
//! # Used in
//!
//! The launch path of the Neo Geo AES and MVS cartridge family (M-NG). The
//! importer, `.neo` reader and recipe catalogue of later cuts end in a
//! [`PreparedImage`]. This loader is where a host gets a cartridge the core
//! may consume. Firmware is a separate input, resolved per board row by
//! [`crate::firmware::neogeo`].
//!
//! # Overview
//!
//! [`Cartridge`] wraps a decoded [`PreparedImage`] that passed the checks
//! below. The container decode (digest, hashes, bounds) is
//! [`prepared`](super::prepared)'s. This module adds what a cartridge needs on
//! top of a well-formed container.
//!
//! # Behaviour and quirks
//!
//! 1. **Required regions.** P, S, M1, V-A and C must be present and not empty.
//!    V-B is optional. An absent V-B means the ADPCM-B bus reads the V-A bytes
//!    and a present V-B of any length, zero included, is a separate bus
//!    ([`super::layout`] quirk 11), so [`Cartridge::vb`] keeps the difference.
//! 2. **Unit alignment.** P holds 16-bit words, S holds 32-byte tiles and C holds
//!    128-byte tiles ([`super::layout`] quirks 4, 5 and 8). A length that is not a
//!    whole number of units is refused. No other size rule applies: a region keeps
//!    its recipe length and the loader never pads one to a power of two
//!    ([`super::layout`], "Region sizes that need a decision").
//! 3. **Bounded input.** A host file or byte string larger than
//!    [`MAX_IMAGE_BYTES`] is refused before it is read or decoded. The limit is
//!    a host policy that sits above the largest catalogued cartridge (a 64 MiB C
//!    and a 9 MiB P, [`super::layout`] size table), not a hardware fact.
//! 4. **Identity.** [`Cartridge::identity`] is the manifest digest, which is the
//!    compatibility identity of the cartridge (ADR-0021, "Content, catalogue and
//!    transforms" item 4). [`Cartridge::expect_identity`] refuses an image whose
//!    digest differs from the one a caller recorded, for example a state or an
//!    expected slot manifest.
//! 5. **No silent fallback.** Every failure is a [`LoadError`]. The loader does
//!    not repair, pad, truncate or substitute a region.
//!
//! # Known unknowns
//!
//! None for the loader. Region semantics are open in U-2415..U-2429 (CART).
//!
//! # References
//!
//! Designed for this project from the headers of [`super::prepared`] and
//! [`super::layout`] and the ADR-0021 section "Content, catalogue and
//! transforms". No other format or emulator source was consulted. Confidence:
//! project design.

use super::prepared::{PreparedError, PreparedImage, Region};
use super::recipe::Catalogue;
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use top_cart::neogeo::{
    CART_RAM_8K_BYTES, CartRamProfile, Cartridge as CoreCartridge, FixBank, LinkProfile,
    ProtectionKind,
};

/// The largest prepared image the loader accepts, in bytes (512 MiB).
pub const MAX_IMAGE_BYTES: u64 = 512 * 1024 * 1024;

/// The regions every cartridge needs, in table order.
pub const REQUIRED_REGIONS: [Region; 5] = [Region::P, Region::S, Region::M1, Region::VA, Region::C];

/// Bytes in one 16-bit program word.
const P_UNIT: usize = 2;
/// Bytes in one fix-layer tile.
const S_UNIT: usize = 32;
/// Bytes in one sprite tile.
const C_UNIT: usize = 128;

/// Why a cartridge could not be loaded.
#[derive(Debug)]
pub enum LoadError {
    /// The file could not be opened or read.
    Io(std::io::Error),
    /// The input is larger than [`MAX_IMAGE_BYTES`].
    TooLarge {
        /// Size of the input in bytes.
        len: u64,
    },
    /// The container is malformed.
    Image(PreparedError),
    /// A required region is absent.
    MissingRegion(Region),
    /// A required region is present and has no bytes.
    EmptyRegion(Region),
    /// A region is not a whole number of its unit (word or tile).
    BadRegionLength {
        /// The region.
        region: Region,
        /// Its length in bytes.
        len: usize,
        /// The unit the length must divide by, in bytes.
        unit: usize,
    },
    /// The image is not the cartridge the caller expected.
    IdentityMismatch {
        /// The digest the caller expected.
        expected: [u8; 32],
        /// The digest of the loaded image.
        actual: [u8; 32],
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "cannot read the cartridge image: {error}"),
            Self::TooLarge { len } => write!(
                f,
                "cartridge image has {len} bytes, more than the {MAX_IMAGE_BYTES} byte limit"
            ),
            Self::Image(error) => write!(f, "invalid cartridge image: {error}"),
            Self::MissingRegion(r) => write!(f, "cartridge has no {} region", r.name()),
            Self::EmptyRegion(r) => write!(f, "cartridge {} region is empty", r.name()),
            Self::BadRegionLength { region, len, unit } => write!(
                f,
                "cartridge {} region has {len} bytes, not a multiple of {unit}",
                region.name()
            ),
            Self::IdentityMismatch { .. } => {
                f.write_str("cartridge is not the one that was expected")
            }
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Image(error) => Some(error),
            _ => None,
        }
    }
}

impl From<PreparedError> for LoadError {
    fn from(error: PreparedError) -> Self {
        Self::Image(error)
    }
}

/// A cartridge that passed the loader's checks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cartridge {
    image: PreparedImage,
}

impl Cartridge {
    /// Check an image already in memory.
    ///
    /// # Errors
    /// [`LoadError::MissingRegion`], [`LoadError::EmptyRegion`] or
    /// [`LoadError::BadRegionLength`].
    pub fn from_image(image: PreparedImage) -> Result<Self, LoadError> {
        for region in REQUIRED_REGIONS {
            let bytes = image
                .region(region)
                .ok_or(LoadError::MissingRegion(region))?;
            if bytes.is_empty() {
                return Err(LoadError::EmptyRegion(region));
            }
            let unit = match region {
                Region::P => P_UNIT,
                Region::S => S_UNIT,
                Region::C => C_UNIT,
                _ => 1,
            };
            if !bytes.len().is_multiple_of(unit) {
                return Err(LoadError::BadRegionLength {
                    region,
                    len: bytes.len(),
                    unit,
                });
            }
        }
        Ok(Self { image })
    }

    /// Decode, verify and check an encoded prepared image.
    ///
    /// # Errors
    /// [`LoadError::TooLarge`], [`LoadError::Image`] for a malformed
    /// container, then the errors of [`Cartridge::from_image`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, LoadError> {
        let len = bytes.len() as u64;
        if len > MAX_IMAGE_BYTES {
            return Err(LoadError::TooLarge { len });
        }
        Self::from_image(PreparedImage::decode(bytes)?)
    }

    /// Read a prepared image from a host file, bounded by
    /// [`MAX_IMAGE_BYTES`], then decode and check it.
    ///
    /// # Errors
    /// [`LoadError::Io`] when the path is not a readable regular file, then the
    /// errors of [`Cartridge::from_bytes`].
    pub fn from_path(path: &Path) -> Result<Self, LoadError> {
        let file = File::open(path).map_err(LoadError::Io)?;
        let meta = file.metadata().map_err(LoadError::Io)?;
        if !meta.is_file() {
            return Err(LoadError::Io(std::io::Error::other(
                "Choose a regular file.",
            )));
        }
        if meta.len() > MAX_IMAGE_BYTES {
            return Err(LoadError::TooLarge { len: meta.len() });
        }
        let mut bytes = Vec::new();
        // The file can grow after the size check, so the read is bounded too.
        file.take(MAX_IMAGE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(LoadError::Io)?;
        Self::from_bytes(&bytes)
    }

    /// Refuse a cartridge whose [`identity`](Cartridge::identity) differs from
    /// the recorded one.
    ///
    /// # Errors
    /// [`LoadError::IdentityMismatch`].
    pub fn expect_identity(self, expected: &[u8; 32]) -> Result<Self, LoadError> {
        let actual = self.identity();
        if &actual == expected {
            Ok(self)
        } else {
            Err(LoadError::IdentityMismatch {
                expected: *expected,
                actual,
            })
        }
    }

    /// The compatibility identity: the manifest digest (recipe id, cartridge RAM
    /// size and every region's length and SHA-256).
    #[must_use]
    pub fn identity(&self) -> [u8; 32] {
        self.image.manifest().digest()
    }

    /// The recipe id.
    #[must_use]
    pub fn recipe(&self) -> &str {
        self.image.recipe()
    }

    /// Cartridge RAM size in bytes, `0` for none.
    #[must_use]
    pub fn cart_ram_bytes(&self) -> u32 {
        self.image.cart_ram_bytes()
    }

    /// The 68000 program, big-endian 16-bit words.
    #[must_use]
    pub fn p(&self) -> &[u8] {
        self.required(Region::P)
    }

    /// The fix-layer tiles.
    #[must_use]
    pub fn s(&self) -> &[u8] {
        self.required(Region::S)
    }

    /// The Z80 program.
    #[must_use]
    pub fn m1(&self) -> &[u8] {
        self.required(Region::M1)
    }

    /// The ADPCM-A samples.
    #[must_use]
    pub fn va(&self) -> &[u8] {
        self.required(Region::VA)
    }

    /// The ADPCM-B samples. `None` means the ADPCM-B bus reads V-A; `Some` of
    /// any length, zero included, is a separate bus.
    #[must_use]
    pub fn vb(&self) -> Option<&[u8]> {
        self.image.region(Region::VB)
    }

    /// The sprite tiles.
    #[must_use]
    pub fn c(&self) -> &[u8] {
        self.required(Region::C)
    }

    /// The checked image.
    #[must_use]
    pub fn image(&self) -> &PreparedImage {
        &self.image
    }

    /// Give up the checked image.
    #[must_use]
    pub fn into_image(self) -> PreparedImage {
        self.image
    }

    /// Select the multi-play link profile for this prepared cartridge
    /// (S-NG-MVS quirks 21 and 28).
    ///
    /// Uses the catalogue row when `catalogue` holds [`Self::recipe`] and that
    /// row selects [`LinkProfile::Linkable`]; otherwise inspects the `"NEO-GEO"`
    /// program header NGH word at `$0108` (`0x0006`, `0x0019`, `0x0038`). Every
    /// other cartridge gets [`LinkProfile::None`].
    #[must_use]
    pub fn link_profile(&self, catalogue: Option<&Catalogue>) -> LinkProfile {
        if let Some(catalogue) = catalogue
            && let Some(recipe) = catalogue.recipe(self.recipe())
            && catalogue.link_profile(recipe).is_linkable()
        {
            return LinkProfile::Linkable;
        }
        LinkProfile::from_program(self.p())
    }

    /// Select the `BrezzaSoft` cartridge battery RAM and V-Liner I/O profile
    /// for this prepared cartridge (S-NG-PROT R6).
    ///
    /// Uses the catalogue row when `catalogue` holds [`Self::recipe`] and it
    /// selects a non-default profile; otherwise falls back to
    /// [`CartRamProfile::Ram8K`] when the prepared manifest declares an 8 KiB
    /// cartridge RAM.
    #[must_use]
    pub fn cart_ram_profile(&self, catalogue: Option<&Catalogue>) -> CartRamProfile {
        if let Some(catalogue) = catalogue
            && let Some(recipe) = catalogue.recipe(self.recipe())
        {
            let profile = catalogue.cart_ram_profile(recipe);
            if profile != CartRamProfile::None {
                return profile;
            }
        }
        if self.cart_ram_bytes() as usize == CART_RAM_8K_BYTES {
            CartRamProfile::Ram8K
        } else {
            CartRamProfile::None
        }
    }

    /// Select the runtime protection device from this cartridge's catalogue recipe.
    #[must_use]
    pub fn protection_kind(&self, catalogue: Option<&Catalogue>) -> ProtectionKind {
        catalogue
            .and_then(|catalogue| {
                let recipe = catalogue.recipe(self.recipe())?;
                Some(catalogue.protection_kind(recipe))
            })
            .unwrap_or(ProtectionKind::None)
    }

    /// Select the fix-layer banking mode from this cartridge's catalogue recipe.
    #[must_use]
    pub fn fix_bank(&self, catalogue: Option<&Catalogue>) -> FixBank {
        catalogue
            .and_then(|catalogue| {
                let recipe = catalogue.recipe(self.recipe())?;
                Some(catalogue.fix_bank(recipe))
            })
            .unwrap_or(FixBank::None)
    }

    /// Materialize the normalized regions and selected cartridge profile for
    /// `top-core`.
    #[must_use]
    pub fn to_core_cartridge(&self, catalogue: Option<&Catalogue>) -> CoreCartridge {
        CoreCartridge {
            p: Box::from(self.p()),
            s: Box::from(self.s()),
            m1: Box::from(self.m1()),
            va: Box::from(self.va()),
            vb: self.vb().map(Box::from),
            c: Box::from(self.c()),
            fix_bank: self.fix_bank(catalogue),
            protection: self.protection_kind(catalogue),
            link: self.link_profile(catalogue),
            cart_ram: self.cart_ram_profile(catalogue),
            ..CoreCartridge::default()
        }
    }

    fn required(&self, region: Region) -> &[u8] {
        self.image
            .region(region)
            .expect("from_image checked every required region")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic image: each region is a fill byte at a valid length.
    fn image() -> PreparedImage {
        let mut image = PreparedImage::new("synthetic-prep1-v1", 0).unwrap();
        image.set_region(Region::P, vec![0x11; 512]).unwrap();
        image.set_region(Region::S, vec![0x22; 64]).unwrap();
        image.set_region(Region::M1, vec![0x33; 100]).unwrap();
        image.set_region(Region::VA, vec![0x44; 7]).unwrap();
        image.set_region(Region::VB, vec![0x55; 5]).unwrap();
        image.set_region(Region::C, vec![0x66; 256]).unwrap();
        image
    }

    fn without(region: Region) -> PreparedImage {
        let full = image();
        let mut out = PreparedImage::new(full.recipe(), full.cart_ram_bytes()).unwrap();
        for r in Region::ALL {
            if r != region {
                out.set_region(r, full.region(r).unwrap().to_vec()).unwrap();
            }
        }
        out
    }

    #[test]
    fn a_synthetic_cartridge_loads_from_bytes_and_exposes_its_regions() {
        let encoded = image().encode();
        let cart = Cartridge::from_bytes(&encoded).unwrap();
        assert_eq!(cart.recipe(), "synthetic-prep1-v1");
        assert_eq!(cart.cart_ram_bytes(), 0);
        assert_eq!(cart.p(), vec![0x11; 512].as_slice());
        assert_eq!(cart.s(), vec![0x22; 64].as_slice());
        assert_eq!(cart.m1(), vec![0x33; 100].as_slice());
        assert_eq!(cart.va(), vec![0x44; 7].as_slice());
        assert_eq!(cart.vb(), Some(vec![0x55; 5].as_slice()));
        assert_eq!(cart.c(), vec![0x66; 256].as_slice());
        assert_eq!(cart.identity(), image().manifest().digest());
        assert_eq!(cart.image(), &image());
        assert_eq!(cart.into_image(), image());
    }

    #[test]
    fn an_absent_vb_differs_from_an_empty_one() {
        let absent = Cartridge::from_image(without(Region::VB)).unwrap();
        assert_eq!(absent.vb(), None);
        let mut empty = without(Region::VB);
        empty.set_region(Region::VB, Vec::new()).unwrap();
        let empty = Cartridge::from_image(empty).unwrap();
        assert_eq!(empty.vb(), Some(&[][..]));
        assert_ne!(absent.identity(), empty.identity());
    }

    #[test]
    fn every_required_region_is_required() {
        for region in REQUIRED_REGIONS {
            let error = Cartridge::from_image(without(region)).unwrap_err();
            assert!(
                matches!(error, LoadError::MissingRegion(r) if r == region),
                "{region:?}: {error}"
            );
        }
    }

    #[test]
    fn a_required_region_cannot_be_empty() {
        for region in REQUIRED_REGIONS {
            let mut empty = image();
            empty.set_region(region, Vec::new()).unwrap();
            let error = Cartridge::from_image(empty).unwrap_err();
            assert!(
                matches!(error, LoadError::EmptyRegion(r) if r == region),
                "{region:?}: {error}"
            );
        }
    }

    #[test]
    fn regions_must_be_whole_words_and_tiles() {
        for (region, len, unit) in [
            (Region::P, 511, 2),
            (Region::S, 63, 32),
            (Region::S, 33, 32),
            (Region::C, 255, 128),
            (Region::C, 129, 128),
        ] {
            let mut bad = image();
            bad.set_region(region, vec![0; len]).unwrap();
            let error = Cartridge::from_image(bad).unwrap_err();
            assert!(
                matches!(
                    error,
                    LoadError::BadRegionLength { region: r, len: l, unit: u }
                        if (r, l, u) == (region, len, unit)
                ),
                "{region:?} {len}: {error}"
            );
        }
        // M1 and V carry no unit, so odd lengths load (see the fixture image).
        assert!(Cartridge::from_image(image()).is_ok());
    }

    #[test]
    fn container_errors_pass_through_typed() {
        let good = image().encode();
        assert!(matches!(
            Cartridge::from_bytes(&good[..good.len() - 1]),
            Err(LoadError::Image(PreparedError::Truncated))
        ));
        let mut bad_magic = good.clone();
        bad_magic[0] ^= 0xFF;
        assert!(matches!(
            Cartridge::from_bytes(&bad_magic),
            Err(LoadError::Image(PreparedError::BadMagic))
        ));
        let mut flipped = good.clone();
        let last = flipped.len() - 1;
        flipped[last] ^= 0xFF;
        assert!(matches!(
            Cartridge::from_bytes(&flipped),
            Err(LoadError::Image(PreparedError::RegionHashMismatch(
                Region::C
            )))
        ));
        assert!(matches!(
            Cartridge::from_bytes(&[]),
            Err(LoadError::Image(PreparedError::Truncated))
        ));
        let mut trailing = good;
        trailing.push(0);
        assert!(matches!(
            Cartridge::from_bytes(&trailing),
            Err(LoadError::Image(PreparedError::TrailingBytes))
        ));
    }

    #[test]
    fn a_well_formed_image_with_a_missing_region_is_a_missing_region_from_bytes() {
        let encoded = without(Region::M1).encode();
        assert!(matches!(
            Cartridge::from_bytes(&encoded),
            Err(LoadError::MissingRegion(Region::M1))
        ));
    }

    #[test]
    fn the_expected_identity_is_enforced() {
        let cart = Cartridge::from_bytes(&image().encode()).unwrap();
        let identity = cart.identity();
        let cart = cart.expect_identity(&identity).unwrap();
        let mut other = identity;
        other[0] ^= 1;
        let error = cart.expect_identity(&other).unwrap_err();
        let LoadError::IdentityMismatch { expected, actual } = error else {
            panic!("expected an identity mismatch");
        };
        assert_eq!((expected, actual), (other, identity));
    }

    #[test]
    fn host_files_load_with_typed_io_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cart.tpi");
        std::fs::write(&path, image().encode()).unwrap();
        let cart = Cartridge::from_path(&path).unwrap();
        assert_eq!(cart.identity(), image().manifest().digest());

        let absent = dir.path().join("absent.tpi");
        assert!(matches!(
            Cartridge::from_path(&absent),
            Err(LoadError::Io(_))
        ));
        assert!(matches!(
            Cartridge::from_path(dir.path()),
            Err(LoadError::Io(_))
        ));

        let junk = dir.path().join("junk.tpi");
        std::fs::write(&junk, b"not an image").unwrap();
        assert!(matches!(
            Cartridge::from_path(&junk),
            Err(LoadError::Image(PreparedError::BadMagic))
        ));
    }

    #[test]
    fn oversize_input_is_refused_before_decoding() {
        // A sparse file is enough: the size check precedes any read.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.tpi");
        let big = File::create(&path).unwrap();
        big.set_len(MAX_IMAGE_BYTES + 1).unwrap();
        assert!(matches!(
            Cartridge::from_path(&path),
            Err(LoadError::TooLarge { len }) if len == MAX_IMAGE_BYTES + 1
        ));
    }

    #[test]
    fn errors_render_a_sentence_and_chain_their_source() {
        use std::error::Error as _;
        let text = LoadError::MissingRegion(Region::VA).to_string();
        assert_eq!(text, "cartridge has no VA region");
        let text = LoadError::BadRegionLength {
            region: Region::C,
            len: 129,
            unit: 128,
        }
        .to_string();
        assert!(text.contains("129") && text.contains("128"), "{text}");
        let error = LoadError::from(PreparedError::BadMagic);
        assert!(error.source().is_some());
        assert!(LoadError::EmptyRegion(Region::S).source().is_none());
    }

    #[test]
    fn link_profile_selects_from_the_program_header_or_the_catalogue_row() {
        use super::super::recipe::builtin;
        use top_cart::neogeo::{HEADER_MAGIC, HEADER_MAGIC_OFFSET, HEADER_NGH_OFFSET};

        // Plain synthetic image without a NEO-GEO header is not linkable.
        let plain = Cartridge::from_image(image()).unwrap();
        assert_eq!(plain.link_profile(None), LinkProfile::None);
        assert_eq!(plain.to_core_cartridge(None).link, LinkProfile::None);

        // Header NGH 0x0006 / 0x0019 / 0x0038 selects Linkable even without a catalogue.
        for ngh in [0x0006u16, 0x0019, 0x0038] {
            let mut img = image();
            let mut p = vec![0u8; 512];
            p[HEADER_MAGIC_OFFSET..HEADER_MAGIC_OFFSET + HEADER_MAGIC.len()]
                .copy_from_slice(&HEADER_MAGIC);
            p[HEADER_NGH_OFFSET..HEADER_NGH_OFFSET + 2].copy_from_slice(&ngh.to_be_bytes());
            img.set_region(Region::P, p).unwrap();
            let cart = Cartridge::from_image(img).unwrap();
            assert_eq!(cart.link_profile(None), LinkProfile::Linkable, "{ngh:#06x}");
            assert_eq!(
                cart.to_core_cartridge(None).link,
                LinkProfile::Linkable,
                "{ngh:#06x}"
            );
        }

        // A catalogue row for ridhero / lbowling / trally selects Linkable even if P has no header.
        let catalogue = builtin().unwrap();
        for recipe_id in [
            "neogeo.ridhero.r1",
            "neogeo.lbowling.r1",
            "neogeo.trally.r1",
        ] {
            let mut img = PreparedImage::new(recipe_id, 0).unwrap();
            img.set_region(Region::P, vec![0x11; 512]).unwrap();
            img.set_region(Region::S, vec![0x22; 64]).unwrap();
            img.set_region(Region::M1, vec![0x33; 100]).unwrap();
            img.set_region(Region::VA, vec![0x44; 7]).unwrap();
            img.set_region(Region::C, vec![0x66; 256]).unwrap();
            let cart = Cartridge::from_image(img).unwrap();
            assert_eq!(cart.link_profile(None), LinkProfile::None);
            assert_eq!(
                cart.link_profile(Some(catalogue)),
                LinkProfile::Linkable,
                "{recipe_id}"
            );
        }

        // A non-linkable catalogue row stays None.
        let mut img = PreparedImage::new("neogeo.kof98.r1", 0).unwrap();
        img.set_region(Region::P, vec![0x11; 512]).unwrap();
        img.set_region(Region::S, vec![0x22; 64]).unwrap();
        img.set_region(Region::M1, vec![0x33; 100]).unwrap();
        img.set_region(Region::VA, vec![0x44; 7]).unwrap();
        img.set_region(Region::C, vec![0x66; 256]).unwrap();
        let cart = Cartridge::from_image(img).unwrap();
        assert_eq!(cart.link_profile(Some(catalogue)), LinkProfile::None);
    }

    #[test]
    fn core_cartridge_uses_catalogue_protection_and_fix_bank() {
        let text = "R\tsynthetic-prep1-v1\tsynthetic\t\t\trunnable\tfix-bank-2\t0\t\t\t\tpvc\t\treviewed:test";
        let catalogue = Catalogue::parse(text).unwrap();
        let cart = Cartridge::from_image(image()).unwrap();
        let core = cart.to_core_cartridge(Some(&catalogue));
        assert_eq!(core.protection, ProtectionKind::Pvc);
        assert_eq!(core.fix_bank, FixBank::PerTile);

        let unrelated = Catalogue::parse(&text.replace(cart.recipe(), "other-prep1-v1")).unwrap();
        for catalogue in [None, Some(&unrelated)] {
            let core = cart.to_core_cartridge(catalogue);
            assert_eq!(core.protection, ProtectionKind::None);
            assert_eq!(core.fix_bank, FixBank::None);
        }
    }

    #[test]
    fn cart_ram_profile_selects_from_catalogue_row_or_prepared_size() {
        use super::super::recipe::{Catalogue, builtin};

        let plain = Cartridge::from_image(image()).unwrap();
        assert_eq!(plain.cart_ram_profile(None), CartRamProfile::None);
        assert_eq!(plain.to_core_cartridge(None).cart_ram, CartRamProfile::None);

        let with_ram = |recipe_id: &str, bytes: u32| {
            let mut img = PreparedImage::new(recipe_id, bytes).unwrap();
            img.set_region(Region::P, vec![0x11; 512]).unwrap();
            img.set_region(Region::S, vec![0x22; 64]).unwrap();
            img.set_region(Region::M1, vec![0x33; 100]).unwrap();
            img.set_region(Region::VA, vec![0x44; 7]).unwrap();
            img.set_region(Region::C, vec![0x66; 256]).unwrap();
            Cartridge::from_image(img).unwrap()
        };

        // Prepared manifest declaring 8 KiB RAM selects Ram8K without a catalogue.
        let sized = with_ram("synthetic-ram8k", 8192);
        assert_eq!(sized.cart_ram_profile(None), CartRamProfile::Ram8K);
        assert_eq!(
            sized.to_core_cartridge(None).cart_ram,
            CartRamProfile::Ram8K
        );

        // Builtin Jockey GP rows select Ram8K via catalogue even when draft cart_ram is 0.
        let catalogue = builtin().unwrap();
        for id in ["neogeo.jockeygp.r1", "neogeo.jockeygpa.r1"] {
            let cart = with_ram(id, 0);
            assert_eq!(
                cart.cart_ram_profile(Some(catalogue)),
                CartRamProfile::Ram8K,
                "{id}"
            );
            assert_eq!(
                cart.to_core_cartridge(Some(catalogue)).cart_ram,
                CartRamProfile::Ram8K,
                "{id}"
            );
        }

        // A recipe carrying the vliner-io device token selects Ram8KVlinerIo.
        let custom_tsv = "\
R\tneogeo.vliner.r1\tvliner\t\t\tlisted-only\tstandard\t8192\t\t\t\tvliner-io,cart-ram-8k\t\treviewed:test\n";
        let custom = Catalogue::parse(custom_tsv).unwrap();
        let vliner = with_ram("neogeo.vliner.r1", 8192);
        assert_eq!(
            vliner.cart_ram_profile(Some(&custom)),
            CartRamProfile::Ram8KVlinerIo
        );
        assert_eq!(
            vliner.to_core_cartridge(Some(&custom)).cart_ram,
            CartRamProfile::Ram8KVlinerIo
        );
    }
}
