// SPDX-License-Identifier: MPL-2.0
//! Export a `TopSound` Neo Geo cartridge song as a `.neo` homebrew image.
//!
//! Bridges `top-music::rom::neogeo` (which compiles the 14-channel song and
//! builds the normalized `P`, `S`, `M1`, `V-A`, optional `V-B`, and `C`
//! regions) with [`super::prepared::PreparedImage`], [`super::load::Cartridge`],
//! and [`super::export::Exporter`] / [`super::neo_format::NeoFile::encode`].
//!
//! Every exported homebrew uses recipe id [`UNIDENTIFIED_RECIPE`] with zero
//! cartridge RAM and no running protection device, so [`Exporter::export`]
//! checks the regions and encodes the `.neo` container directly and
//! [`super::import::Importer::import_neo`] imports it back with the exact same
//! normalized regions and manifest digest.

use std::fmt;

use top_music::{RenderProfile, Song, compiler, rom::neogeo::NeoGeoCartridge};

use super::{
    export::{ExportError, Exporter, NeoMetadata},
    import::UNIDENTIFIED_RECIPE,
    load::{Cartridge, LoadError},
    prepared::{PreparedError, PreparedImage, Region},
    recipe::Catalogue,
};

/// Why a Neo Geo music `.neo` export failed.
#[derive(Debug)]
pub enum MusicExportError {
    /// Compiling or packing the music regions failed.
    Music(top_music::rom::Error),
    /// Building the prepared image failed.
    Prepared(PreparedError),
    /// The built regions failed cartridge validation.
    Load(LoadError),
    /// Encoding the `.neo` container failed.
    Export(ExportError),
}

impl fmt::Display for MusicExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Music(error) => error.fmt(f),
            Self::Prepared(error) => error.fmt(f),
            Self::Load(error) => error.fmt(f),
            Self::Export(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for MusicExportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Music(error) => Some(error),
            Self::Prepared(error) => Some(error),
            Self::Load(error) => Some(error),
            Self::Export(error) => Some(error),
        }
    }
}

impl From<top_music::rom::Error> for MusicExportError {
    fn from(error: top_music::rom::Error) -> Self {
        Self::Music(error)
    }
}

impl From<PreparedError> for MusicExportError {
    fn from(error: PreparedError) -> Self {
        Self::Prepared(error)
    }
}

impl From<LoadError> for MusicExportError {
    fn from(error: LoadError) -> Self {
        Self::Load(error)
    }
}

impl From<ExportError> for MusicExportError {
    fn from(error: ExportError) -> Self {
        Self::Export(error)
    }
}

/// Convert a built [`NeoGeoCartridge`] into a checked [`Cartridge`] and its
/// `.neo` [`NeoMetadata`].
///
/// # Errors
/// Returns [`MusicExportError::Prepared`] or [`MusicExportError::Load`] if any
/// region fails prepared-image or cartridge validation.
pub fn cartridge_from_music(
    built: NeoGeoCartridge,
) -> Result<(Cartridge, NeoMetadata), MusicExportError> {
    let mut image = PreparedImage::new(UNIDENTIFIED_RECIPE, 0)?;
    image.set_region(Region::P, built.p)?;
    image.set_region(Region::S, built.s)?;
    image.set_region(Region::M1, built.m1)?;
    image.set_region(Region::VA, built.va)?;
    if let Some(vb) = built.vb {
        image.set_region(Region::VB, vb)?;
    }
    image.set_region(Region::C, built.c)?;
    let cartridge = Cartridge::from_image(image)?;
    let metadata = NeoMetadata {
        ngh: Some(built.ngh),
        name: Some(built.name),
        manufacturer: Some(built.manufacturer),
        year: Some(built.year),
        genre: Some(0),
        screenshot: Some(0),
    };
    Ok((cartridge, metadata))
}

/// Compile one Neo Geo cartridge subsong into a checked [`Cartridge`] and its
/// `.neo` display metadata.
///
/// # Errors
/// Propagates music compilation/packing and cartridge validation errors.
pub fn music_cartridge(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
) -> Result<(Cartridge, NeoMetadata), MusicExportError> {
    let built = top_music::rom::neogeo::build(song, subsong, region, compiler::Options::default())?;
    cartridge_from_music(built)
}

fn empty_catalogue() -> Catalogue {
    Catalogue::parse("").expect("empty catalogue is valid")
}

/// Export a built [`NeoGeoCartridge`] as `.neo` bytes through [`Exporter`] and
/// [`super::neo_format::NeoFile::encode`], returning the checked [`Cartridge`]
/// alongside the encoded `.neo` container.
///
/// # Errors
/// Propagates cartridge validation and `.neo` export errors.
pub fn export_music_cartridge(
    built: NeoGeoCartridge,
) -> Result<(Cartridge, Vec<u8>), MusicExportError> {
    let (cartridge, metadata) = cartridge_from_music(built)?;
    let catalogue = empty_catalogue();
    let bytes = Exporter::new(&catalogue).export(&cartridge, &metadata)?;
    Ok((cartridge, bytes))
}

/// Compile one Neo Geo cartridge subsong and export it as `.neo` bytes through
/// [`Exporter`] and [`super::neo_format::NeoFile::encode`].
///
/// # Errors
/// Propagates music compilation/packing, cartridge validation, and `.neo`
/// export errors.
pub fn export_music_neo(
    song: &Song,
    subsong: usize,
    region: Option<RenderProfile>,
) -> Result<Vec<u8>, MusicExportError> {
    let built = top_music::rom::neogeo::build(song, subsong, region, compiler::Options::default())?;
    let (_, bytes) = export_music_cartridge(built)?;
    Ok(bytes)
}
