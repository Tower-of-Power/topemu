// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge export: write a resolved cartridge as a `.neo` file (F-NG-NEO).
//!
//! Export is the inverse of `.neo` import ([`super::import`], `Importer::import_neo`).
//! The container and the writer are specified in [`super::neo_format`] (quirk 10);
//! this header records which cartridges may be written and why the others are
//! refused. It reads no file and holds no ROM data.
//!
//! # Used in
//!
//! Writing a cartridge for a flash cart or for another emulator, and the
//! Geolith oracle runs (Geolith plays only `.neo`, so a `.neo` we export is how
//! it sees our cartridge; it confirms reproduction, never decryption; the
//! CLEAN-ROOM Neo Geo AES / MVS row).
//!
//! # Overview
//!
//! ```text
//! Exporter::export   Cartridge (+ catalogue recipe) -> .neo bytes, or a typed refusal
//! ```
//!
//! A `.neo` holds the six normalized regions, an NGH number and display text.
//! It does not hold a recipe, a running device, cartridge RAM or a board
//! profile (neo quirk 6). A cartridge whose behaviour depends on any of those
//! would run differently from the file, so the exporter refuses it instead of
//! writing a file that plays the wrong game (plan decision D6, ADR-0021 content
//! section).
//!
//! # Behaviour and quirks
//!
//! 1. **Refusal is typed and names the missing capability.** Every refusal is an
//!    [`ExportError`] that carries the recipe id and the thing the format cannot
//!    hold ([`Needs`] or a region fault). Nothing is written and nothing is
//!    approximated.
//!    [`ExportError`] is the "export refused" error of ADR-0021's error table.
//! 2. **A recipe is needed to judge a cartridge.** The recipe id of the
//!    cartridge is looked up in the catalogue. An id that is not there is
//!    [`ExportError::UnknownRecipe`]. The one exception is
//!    [`UNIDENTIFIED_RECIPE`], the plain cartridge an unidentified `.neo`
//!    imports as: it has no device, no cartridge RAM and no extra region by
//!    construction, so it is written from its regions alone. A recipe that is
//!    not `runnable` is [`ExportError::NotRunnable`], because the review that
//!    would vouch for its capabilities has not happened.
//! 3. **What a `.neo` cannot represent** ([`Needs`]): a running device (the
//!    recipe lists any), cartridge RAM (the recipe or the cartridge says a
//!    non-zero size), a protection input region (`M1-crypt`, `MCU`, `PLD`
//!    carrying steps) and a board profile other than `standard`. Static
//!    transforms are not refused: the cartridge already holds the transformed
//!    bytes, and the file stores decrypted data (neo quirk 6).
//! 4. **Every region must be fully determined by its stored bytes.** The
//!    cartridge's regions must be the regions the recipe declares: the same
//!    set, each with exactly the declared length and, when the recipe pins a
//!    SHA-256, that hash. A recipe with steps whose highest written byte is
//!    below the declared size has an *unfilled tail*, which a `.neo` P or C
//!    cannot say (neo quirk 6), so it is [`RegionFault::UnfilledTail`]. A
//!    recipe with no steps (a pin-only recipe such as a `.neo` identification)
//!    has no such tail. An empty V-B is [`RegionFault::EmptyVb`]. A required region of
//!    zero length cannot occur, because [`Cartridge`] already refuses it at load. An absent
//!    V-B writes V2 size zero, which a reader treats as "shared" (neo quirk 4).
//! 5. **NGH.** The recipe's NGH is the file's NGH. A recipe that carries none
//!    takes [`NeoMetadata::ngh`], and without either the export is
//!    [`ExportError::MissingNgh`]: writing zero would hand a flash cart a game
//!    id that is wrong.
//! 6. **Metadata is display data and never identity.** Name, manufacturer and
//!    year come from [`NeoMetadata`] first, then from layer 1 of the catalogue
//!    (the inventory row of the recipe's set, first source in file order whose
//!    year parses), then empty or zero. Genre and screenshot are zero when the
//!    caller gives none, since the catalogue has no such column. The writer
//!    applies the text rules of neo quirk 10.
//! 7. **Round trip.** Importing the bytes of an export gives the same normalized
//!    regions and, when the recipe pins them, the same recipe (neo quirk 9).
//!    The file hash may differ from a third-party file because reserved header
//!    bytes are written as zero.
//! 8. **Deterministic and bounded.** The same cartridge, catalogue and metadata
//!    give the same bytes. The work is linear in the region sizes, which the
//!    loader bounded by `MAX_IMAGE_BYTES`.
//!
//! # Known unknowns
//!
//! - U-2425: name encoding, trailing bytes and reserved-byte use in other tools'
//!   writers (see [`super::neo_format`]). The writer's choice is the most
//!   conservative one: ASCII text, zero reserved bytes, exact length.
//!
//! # References
//!
//! Designed for this project from [`super::neo_format`] (quirks 6, 8, 9 and 10),
//! [`super::recipe`], ADR-0021 "Content, catalogue and transforms" and plan
//! decision D6. No other emulator's writer or source was consulted. Confidence:
//! project design.

use super::import::UNIDENTIFIED_RECIPE;
use super::inventory::Inventory;
use super::load::Cartridge;
use super::neo_format::{NeoError, NeoFile};
use super::prepared::Region;
use super::recipe::{Catalogue, Chunk, Kind, PlanRegion, Recipe, RegionPlan, Step, Support};
use sha2::{Digest, Sha256};
use std::fmt;

/// The board profile token of a plain cartridge, the only one a `.neo` reproduces.
const STANDARD_BOARD: &str = "standard";

/// Display fields the caller may set. Every field is optional (quirk 6).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NeoMetadata {
    /// NGH number, used only when the recipe carries none (quirk 5).
    pub ngh: Option<u32>,
    /// Display name.
    pub name: Option<String>,
    /// Display manufacturer.
    pub manufacturer: Option<String>,
    /// Release year.
    pub year: Option<u32>,
    /// Genre code.
    pub genre: Option<u32>,
    /// Screenshot index.
    pub screenshot: Option<u32>,
}

/// What the cartridge needs and a `.neo` cannot hold (quirk 3).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Needs {
    /// A running device, by the recipe's token.
    Device(String),
    /// Cartridge RAM, in bytes.
    CartridgeRam(u32),
    /// A protection input region (`M1-crypt`, `MCU` or `PLD`).
    ProtectionInput(&'static str),
    /// A board profile other than the plain one.
    Board(String),
}

impl fmt::Display for Needs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Device(name) => write!(f, "the running device {name}"),
            Self::CartridgeRam(bytes) => write!(f, "{bytes} bytes of cartridge RAM"),
            Self::ProtectionInput(region) => write!(f, "the protection input region {region}"),
            Self::Board(board) => write!(f, "the board profile {board}"),
        }
    }
}

/// Why a region cannot be written as the recipe describes it (quirk 4).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegionFault {
    /// The recipe declares the region and the cartridge has none.
    Missing,
    /// The cartridge has the region and the recipe does not declare it.
    Unexpected,
    /// V-B is present and empty.
    EmptyVb,
    /// The cartridge's region has another length than the recipe declares.
    Size {
        /// Bytes the recipe declares.
        declared: u64,
        /// Bytes the cartridge holds.
        actual: u64,
    },
    /// The recipe's steps never write the last declared bytes.
    UnfilledTail {
        /// Bytes the recipe declares.
        declared: u64,
        /// Bytes up to the highest one a step writes.
        filled: u64,
    },
    /// The region's SHA-256 is not the one the recipe pins.
    Pin,
}

impl fmt::Display for RegionFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("the cartridge has no such region"),
            Self::Unexpected => f.write_str("the recipe does not declare such a region"),
            Self::EmptyVb => f.write_str("V-B is empty, and an empty V-B reads back as shared"),
            Self::Size { declared, actual } => {
                write!(
                    f,
                    "it has {actual} bytes and the recipe declares {declared}"
                )
            }
            Self::UnfilledTail { declared, filled } => write!(
                f,
                "the recipe fills {filled} of {declared} bytes and a .neo cannot store the unfilled tail"
            ),
            Self::Pin => f.write_str("its hash is not the one the recipe pins"),
        }
    }
}

/// Why a cartridge was not exported.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExportError {
    /// The cartridge's recipe is not in the catalogue (quirk 2).
    UnknownRecipe(String),
    /// The recipe is not `runnable` (quirk 2).
    NotRunnable {
        /// The recipe id.
        recipe: String,
        /// Its support level.
        support: Support,
    },
    /// The cartridge needs something a `.neo` cannot hold (quirk 3).
    Unrepresentable {
        /// The recipe id.
        recipe: String,
        /// What is missing from the format.
        needs: Needs,
    },
    /// A region is not fully determined by its stored bytes (quirk 4).
    Region {
        /// The recipe id.
        recipe: String,
        /// The region name.
        region: &'static str,
        /// What is wrong.
        fault: RegionFault,
    },
    /// Neither the recipe nor the metadata has an NGH number (quirk 5).
    MissingNgh {
        /// The recipe id.
        recipe: String,
    },
    /// The container writer refused the regions.
    Neo(NeoError),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownRecipe(recipe) => write!(
                f,
                "cannot export: recipe {recipe} is not in the catalogue, so its behaviour is unknown"
            ),
            Self::NotRunnable { recipe, support } => write!(
                f,
                "cannot export: recipe {recipe} is {}, not runnable",
                support.name()
            ),
            Self::Unrepresentable { recipe, needs } => write!(
                f,
                "cannot export to .neo: {recipe} needs {needs}, which the format cannot represent"
            ),
            Self::Region {
                recipe,
                region,
                fault,
            } => write!(f, "cannot export {recipe}: region {region}: {fault}"),
            Self::MissingNgh { recipe } => write!(
                f,
                "cannot export {recipe}: no NGH number is known, so give one in the metadata"
            ),
            Self::Neo(error) => write!(f, "cannot write the .neo file: {error}"),
        }
    }
}

impl std::error::Error for ExportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Neo(error) => Some(error),
            _ => None,
        }
    }
}

impl From<NeoError> for ExportError {
    fn from(error: NeoError) -> Self {
        Self::Neo(error)
    }
}

/// Writes cartridges as `.neo` files against a catalogue.
pub struct Exporter<'c> {
    catalogue: &'c Catalogue,
    inventory: Option<&'c Inventory>,
}

impl<'c> Exporter<'c> {
    /// An exporter that takes display text from the caller only.
    #[must_use]
    pub fn new(catalogue: &'c Catalogue) -> Self {
        Self {
            catalogue,
            inventory: None,
        }
    }

    /// Fill display text the caller leaves out from catalogue layer 1 (quirk 6).
    #[must_use]
    pub fn with_inventory(mut self, inventory: &'c Inventory) -> Self {
        self.inventory = Some(inventory);
        self
    }

    /// Write `cartridge` as `.neo` bytes.
    ///
    /// # Errors
    /// An [`ExportError`] naming the first reason in the order of the module
    /// header: recipe, capabilities, regions, NGH, then the container.
    pub fn export(
        &self,
        cartridge: &Cartridge,
        metadata: &NeoMetadata,
    ) -> Result<Vec<u8>, ExportError> {
        let id = cartridge.recipe();
        let recipe = if id == UNIDENTIFIED_RECIPE {
            None
        } else {
            let found = self
                .catalogue
                .recipe(id)
                .ok_or_else(|| ExportError::UnknownRecipe(id.to_owned()))?;
            Some(self.catalogue.canonical(found))
        };
        if let Some(recipe) = recipe {
            check_recipe(recipe, id)?;
        }
        if cartridge.cart_ram_bytes() != 0 {
            return Err(ExportError::Unrepresentable {
                recipe: id.to_owned(),
                needs: Needs::CartridgeRam(cartridge.cart_ram_bytes()),
            });
        }
        check_regions(cartridge, recipe, id)?;
        let ngh =
            recipe
                .and_then(|r| r.ngh)
                .or(metadata.ngh)
                .ok_or_else(|| ExportError::MissingNgh {
                    recipe: id.to_owned(),
                })?;
        let (title, year, maker) = self.layer_one(recipe);
        let neo = NeoFile {
            ngh,
            year: metadata.year.or(year).unwrap_or(0),
            genre: metadata.genre.unwrap_or(0),
            screenshot: metadata.screenshot.unwrap_or(0),
            name: metadata.name.clone().or(title).unwrap_or_default(),
            manufacturer: metadata.manufacturer.clone().or(maker).unwrap_or_default(),
            p: cartridge.p().to_vec(),
            s: cartridge.s().to_vec(),
            m1: cartridge.m1().to_vec(),
            va: cartridge.va().to_vec(),
            vb: cartridge.vb().map(<[u8]>::to_vec),
            c: cartridge.c().to_vec(),
        };
        Ok(neo.encode()?)
    }

    /// Title, year and manufacturer of the recipe's set from the inventory.
    fn layer_one(&self, recipe: Option<&Recipe>) -> (Option<String>, Option<u32>, Option<String>) {
        let (Some(recipe), Some(inventory)) = (recipe, self.inventory) else {
            return (None, None, None);
        };
        let Some(row) = inventory
            .named(&recipe.set)
            .find(|row| row.year.parse::<u32>().is_ok())
            .or_else(|| inventory.named(&recipe.set).next())
        else {
            return (None, None, None);
        };
        (
            Some(row.title.clone()).filter(|t| !t.is_empty()),
            row.year.parse().ok(),
            Some(row.manufacturer.clone()).filter(|m| !m.is_empty()),
        )
    }
}

/// Quirks 2 and 3: support and the capabilities a `.neo` lacks.
fn check_recipe(recipe: &Recipe, id: &str) -> Result<(), ExportError> {
    let refuse = |needs| ExportError::Unrepresentable {
        recipe: id.to_owned(),
        needs,
    };
    if recipe.support != Support::Runnable {
        return Err(ExportError::NotRunnable {
            recipe: id.to_owned(),
            support: recipe.support,
        });
    }
    if let Some(device) = recipe.devices.first() {
        return Err(refuse(Needs::Device(device.clone())));
    }
    if recipe.cart_ram != 0 {
        return Err(refuse(Needs::CartridgeRam(recipe.cart_ram)));
    }
    for plan in &recipe.regions {
        if plan.region.cart().is_none() && !plan.steps.is_empty() {
            return Err(refuse(Needs::ProtectionInput(plan.region.name())));
        }
    }
    if recipe.board != STANDARD_BOARD {
        return Err(refuse(Needs::Board(recipe.board.clone())));
    }
    Ok(())
}

/// Quirk 4: the cartridge holds exactly what the recipe declares.
fn check_regions(
    cartridge: &Cartridge,
    recipe: Option<&Recipe>,
    id: &str,
) -> Result<(), ExportError> {
    let fault = |region: Region, kind| ExportError::Region {
        recipe: id.to_owned(),
        region: region.name(),
        fault: kind,
    };
    let image = cartridge.image();
    if image.region(Region::VB).is_some_and(<[u8]>::is_empty) {
        return Err(fault(Region::VB, RegionFault::EmptyVb));
    }
    let Some(recipe) = recipe else {
        return Ok(());
    };
    for region in Region::ALL {
        let plan = recipe.region(PlanRegion::Cart(region));
        let bytes = image.region(region);
        match (plan, bytes) {
            (None, None) => {}
            (Some(_), None) => return Err(fault(region, RegionFault::Missing)),
            (None, Some(_)) => return Err(fault(region, RegionFault::Unexpected)),
            (Some(plan), Some(bytes)) => {
                let actual = bytes.len() as u64;
                if actual != plan.declared {
                    return Err(fault(
                        region,
                        RegionFault::Size {
                            declared: plan.declared,
                            actual,
                        },
                    ));
                }
                if let Some(filled) = unfilled(plan) {
                    return Err(fault(
                        region,
                        RegionFault::UnfilledTail {
                            declared: plan.declared,
                            filled,
                        },
                    ));
                }
                if let Some(pinned) = plan.norm_sha256
                    && Sha256::digest(bytes)[..] != pinned[..]
                {
                    return Err(fault(region, RegionFault::Pin));
                }
            }
        }
    }
    Ok(())
}

/// `Some(filled)` when the steps never write the last declared byte. A region
/// with no steps has nothing to compare and is checked by length and pin only.
fn unfilled(plan: &RegionPlan) -> Option<u64> {
    if plan.steps.is_empty() {
        return None;
    }
    let filled = plan.steps.iter().map(step_extent).max().unwrap_or(0);
    (filled < plan.declared).then_some(filled)
}

/// One past the highest destination byte a step writes.
fn step_extent(step: &Step) -> u64 {
    let kind = step.kind().unwrap_or(Kind::Copy);
    step.chunks
        .iter()
        .map(|chunk| match *chunk {
            Chunk::Load { offset, len, .. }
            | Chunk::Continue { offset, len }
            | Chunk::Reload { offset, len } => end_of(kind, offset, len),
            Chunk::Fill { offset, len, .. } => offset.saturating_add(len),
            Chunk::Skip { .. } => 0,
        })
        .max()
        .unwrap_or(0)
}

fn end_of(kind: Kind, offset: u64, len: u64) -> u64 {
    if len == 0 {
        return 0;
    }
    // This mirrors `Kind::last_destination` in `recipe.rs` for every current kind.
    // Computing it from `destination` keeps it right if a mapping changes, but a
    // non-monotonic mapping would need the check revisited.
    // The word kinds place the last two bytes of a chunk in either order, so
    // the highest destination is the larger of the two.
    let last = kind.destination(offset, len - 1);
    let before = kind.destination(offset, len.saturating_sub(2));
    last.max(before).saturating_add(1)
}
