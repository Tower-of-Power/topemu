// SPDX-License-Identifier: MPL-2.0
//! Neo Geo catalogue layer 2 in code: recipes, the alias table and name resolution (I-NG-CAT1).
//!
//! This is the parser and the lookup for the recipe file that
//! `tools/neogeo_catalogue.py` writes (`data/neogeo/recipes.tsv`). The schema
//! and the resolution rules are specified in [`super::catalogue`]. This header
//! records the file format and the checks the parser makes. The importer that
//! uses a [`Recipe`] is [`super::import`].
//!
//! # Used in
//!
//! The library scan and launch path of the Neo Geo cartridge family (M-NG). A
//! recipe is the only description of a cartridge that the importer trusts.
//!
//! # Overview
//!
//! A [`Catalogue`] holds recipes sorted by id and an alias table. A recipe names
//! the members of its cartridge by SHA-1 and says how to place them in the six
//! normalized regions ([`super::layout`], "Load operations"). A recipe never
//! holds ROM bytes.
//!
//! # File format
//!
//! Tab-separated text, one record per line. Lines that are empty or start with
//! `#` are skipped. The first field is the record tag. An empty field is
//! absent.
//!
//! ```text
//! A  alias, set                       an extra name for the recipe of <set>
//! R  id, set, parent, bios, support, board, cart_ram, ngh, alias_of,
//!    transforms, devices, notes, provenance, qual_status, qual_evidence_sha256
//! G  region, declared size, normalized SHA-256     starts a region of the last R
//! L  sha1, size, crc32, name, flags, op            one step of the last G
//! ```
//!
//! `support` is `runnable`, `listed-only` or `refused`. `qual_status` is
//! `identified-by-catalogue` or `supported` (I-NG-QUAL, plan D13);
//! `qual_evidence_sha256` is `-` or the 64-digit lowercase hex SHA-256 of the
//! qualification evidence record. Minimal synthetic test lines may omit the
//! trailing two columns (14 fields), defaulting to `identified-by-catalogue`
//! and `-`. `transforms`, `devices`
//! and `notes` are comma-separated tokens. `op` is a comma-separated list of
//! chunks: `Copy|WordSwap|Lane2|Lane4|WordLane4:offset:length` starts a member
//! and picks its interleave, `Continue:offset:length` takes the next bytes of
//! the same member with the same interleave, `Reload:offset:length` takes the
//! member again from its first byte, `Skip:length` reads bytes and stores
//! nothing and `Fill:offset:length:value` stores a constant (a step with no
//! member). Numbers are decimal.
//!
//! # Behaviour and quirks
//!
//! 1. **Strict, bounded parse.** The parser refuses a text over
//!    [`MAX_CATALOGUE_BYTES`], more than [`MAX_RECIPES`] recipes, a duplicate id
//!    or set name, a parent, `alias_of` or alias target that does not exist, a
//!    parent or `alias_of` cycle, a recipe id outside the prepared-image grammar,
//!    a region declared above [`MAX_REGION_BYTES`] and a duplicate region. Every
//!    failure is a [`CatalogueError`] that names the line.
//! 2. **A step must account for its member.** The chunks of a member that
//!    consume bytes (`Copy` or another interleave, `Continue`, `Skip`) add up to
//!    the member size. A `Reload` is at most the member size.
//! 3. **The extent is checked at parse time.** The highest byte a chunk writes
//!    is below the declared size of its region, so the importer cannot write out
//!    of range. `WordSwap` and `WordLane4` chunks have an even length.
//! 4. **Name resolution has four steps** (catalogue quirk 6): an exact id, an
//!    exact set name, the alias table, then a unique match by member hashes in
//!    [`super::import`]. [`Catalogue::resolve_name`] does the first three. Names
//!    compare bytewise after ASCII lowercase. Two recipes at the same step are
//!    [`NameError::Ambiguous`] with the candidates sorted by id. Nothing picks
//!    the first.
//! 5. **`alias_of`.** A recipe that names another recipe in `alias_of` is the
//!    same cartridge identity (catalogue quirk 7). A name that selects it returns
//!    the target, so two names for one cartridge are never ambiguous.
//! 6. **Support is data.** A recipe with no review line is `listed-only`. The
//!    parser never raises support and the importer refuses anything that is not
//!    `runnable` (catalogue quirk 9).
//!
//! # Known unknowns
//!
//! None for the format. Which sets are `runnable` is decided per line by review
//! (I-NG-QUAL).
//!
//! # References
//!
//! Designed for this project from [`super::catalogue`] and
//! [`super::layout`]. No other format or emulator source was consulted.
//! Confidence: project design.

use super::prepared::{PreparedImage, Region};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::OnceLock;
use top_cart::neogeo::{
    CART_RAM_8K_BYTES, CartRamProfile, FixBank, LinkProfile, ProtectionKind, is_linkable_ngh,
};

/// The four MAME software-list set names of the three linkable Neo Geo titles
/// (S-NG-MVS quirk 21): Riding Hero (`ridhero`, `ridheroh`), League Bowling
/// (`lbowling`) and Thrash Rally (`trally`).
pub const LINKABLE_SETS: [&str; 4] = ["ridhero", "ridheroh", "lbowling", "trally"];
/// Board profile token for a reviewed linkable cartridge recipe.
pub const LINKABLE_BOARD: &str = "linkable";
/// Running-device token for a reviewed linkable cartridge recipe.
pub const LINK_DEVICE_TOKEN: &str = "link";
/// The two `BrezzaSoft` Jockey Grand Prix sets with 8 KiB battery RAM (S-NG-PROT R6).
pub const JOCKEYGP_SETS: [&str; 2] = ["jockeygp", "jockeygpa"];
/// The five V-Liner sets with 8 KiB battery RAM and V-Liner I/O (S-NG-PROT R6).
pub const VLINER_SETS: [&str; 5] = ["vliner", "vliner7e", "vliner6e", "vliner54", "vliner53"];
/// Running-device token for the 8 KiB `BrezzaSoft` cartridge battery RAM (S-NG-PROT R6).
pub const CART_RAM_8K_DEVICE_TOKEN: &str = "cart-ram-8k";
/// Running-device token for the V-Liner `$280000` / `$2C0000` input ports (S-NG-PROT R6).
pub const VLINER_IO_DEVICE_TOKEN: &str = "vliner-io";

/// The largest catalogue text the parser accepts (16 MiB).
pub const MAX_CATALOGUE_BYTES: usize = 16 * 1024 * 1024;
/// The most recipes one catalogue may hold.
pub const MAX_RECIPES: usize = 4096;
/// The largest declared region size (128 MiB), above the 64 MiB C of the list.
pub const MAX_REGION_BYTES: u64 = 128 * 1024 * 1024;

const MAX_STEPS_PER_REGION: usize = 1024;
const MAX_CHUNKS_PER_STEP: usize = 64;
const MAX_CHAIN: usize = 64;

/// The recipe text that ships with the crate.
const BUILTIN_RECIPES: &str = include_str!("../../data/neogeo/recipes.tsv");

/// A region a recipe describes. The first six are the prepared-image regions.
/// The other three are inputs of a transform or a device.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum PlanRegion {
    /// One of the six regions the core consumes.
    Cart(Region),
    /// The encrypted Z80 member that a protection step turns into M1.
    M1Crypt,
    /// A microcontroller member of a multi-play board.
    Mcu,
    /// A programmable-logic member.
    Pld,
}

impl PlanRegion {
    /// The name layer 1 and the recipe file use.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Cart(region) => region.name(),
            Self::M1Crypt => "M1-crypt",
            Self::Mcu => "MCU",
            Self::Pld => "PLD",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "M1-crypt" => Some(Self::M1Crypt),
            "MCU" => Some(Self::Mcu),
            "PLD" => Some(Self::Pld),
            other => Region::ALL
                .into_iter()
                .find(|region| region.name() == other)
                .map(Self::Cart),
        }
    }

    /// The prepared-image region, when this is one of the six.
    #[must_use]
    pub fn cart(self) -> Option<Region> {
        match self {
            Self::Cart(region) => Some(region),
            _ => None,
        }
    }
}

/// How well a recipe is supported. It is a per-recipe decision (catalogue quirk 9).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Support {
    /// The importer builds the cartridge.
    Runnable,
    /// The hashes are known and the cartridge is not supported.
    ListedOnly,
    /// The importer refuses the set on purpose.
    Refused,
}

impl Support {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "runnable" => Some(Self::Runnable),
            "listed-only" => Some(Self::ListedOnly),
            "refused" => Some(Self::Refused),
            _ => None,
        }
    }

    /// The word the recipe file uses.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Runnable => "runnable",
            Self::ListedOnly => "listed-only",
            Self::Refused => "refused",
        }
    }
}

/// Per-revision qualification status recorded in the catalogue (I-NG-QUAL,
/// plan D13).
///
/// Every row starts as [`Self::IdentifiedByCatalogue`]. A row rises to
/// [`Self::Supported`] only after passing its content, boot and device checks
/// with a recorded evidence SHA-256.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum QualStatus {
    /// Known to the catalogue; not yet promoted by qualification runs.
    #[default]
    IdentifiedByCatalogue,
    /// Passed content, boot and applicable device checks with pinned evidence.
    Supported,
}

impl QualStatus {
    /// Parse the catalogue/matrix qualification status string.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "identified-by-catalogue" => Some(Self::IdentifiedByCatalogue),
            "supported" => Some(Self::Supported),
            _ => None,
        }
    }

    /// Stable machine-readable key used in `recipes.tsv` and
    /// `docs/process/neogeo-qual-matrix.tsv`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::IdentifiedByCatalogue => "identified-by-catalogue",
            Self::Supported => "supported",
        }
    }
}

/// How the bytes of a member map to destination offsets ([`super::layout`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    /// Member byte `k` goes to `offset + k`.
    Copy,
    /// The two bytes of every 16-bit word are swapped.
    WordSwap,
    /// Stride 2: byte `k` goes to `offset + 2k`.
    Lane2,
    /// Stride 4: byte `k` goes to `offset + 4k`.
    Lane4,
    /// Stride 4 in words, bytes swapped.
    WordLane4,
}

impl Kind {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "Copy" => Some(Self::Copy),
            "WordSwap" => Some(Self::WordSwap),
            "Lane2" => Some(Self::Lane2),
            "Lane4" => Some(Self::Lane4),
            "WordLane4" => Some(Self::WordLane4),
            _ => None,
        }
    }

    /// The destination of byte `k` of a chunk that starts at `offset`.
    #[must_use]
    pub fn destination(self, offset: u64, k: u64) -> u64 {
        match self {
            Self::Copy => offset.saturating_add(k),
            Self::WordSwap => offset.saturating_add(k ^ 1),
            Self::Lane2 => offset.saturating_add(k.saturating_mul(2)),
            Self::Lane4 => offset.saturating_add(k.saturating_mul(4)),
            Self::WordLane4 => offset
                .saturating_add((k >> 1).saturating_mul(4))
                .saturating_add((k & 1) ^ 1),
        }
    }

    /// The highest destination of a chunk of `len` bytes (`len` above zero).
    pub(super) fn last_destination(self, offset: u64, len: u64) -> u64 {
        // A length above the region limit is refused by the caller's comparison anyway.
        let len = len.min(MAX_REGION_BYTES + 1);
        match self {
            Self::Copy | Self::WordSwap => offset.saturating_add(len - 1),
            Self::Lane2 => offset.saturating_add(2 * (len - 1)),
            Self::Lane4 => offset.saturating_add(4 * (len - 1)),
            Self::WordLane4 => offset.saturating_add(4 * (len / 2 - 1)).saturating_add(1),
        }
    }

    fn needs_even(self) -> bool {
        matches!(self, Self::WordSwap | Self::WordLane4)
    }
}

/// One operation of a step, in the recipe's own words ([`super::layout`]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Chunk {
    /// The first bytes of the member, with the interleave of `kind`.
    Load {
        /// Interleave.
        kind: Kind,
        /// Destination offset (the lane is part of it).
        offset: u64,
        /// Bytes taken from the member.
        len: u64,
    },
    /// The next bytes of the same member with the same interleave.
    Continue {
        /// Destination offset.
        offset: u64,
        /// Bytes taken.
        len: u64,
    },
    /// The same member again from its first byte, with the same interleave.
    Reload {
        /// Destination offset.
        offset: u64,
        /// Bytes taken.
        len: u64,
    },
    /// Bytes of the member that are read and not stored.
    Skip {
        /// Bytes skipped.
        len: u64,
    },
    /// A constant over a range, no member.
    Fill {
        /// Destination offset.
        offset: u64,
        /// Bytes written.
        len: u64,
        /// The value.
        value: u8,
    },
}

/// One member of a region and where its bytes go.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Step {
    /// The member's file name in the source. Provenance and diagnostics only.
    pub name: String,
    /// The member's size in bytes. For a fill step, the bytes filled.
    pub size: u64,
    /// CRC32 of the member, when the source gives one.
    pub crc32: Option<u32>,
    /// SHA-1 of the member. `None` for a fill step and for a no-dump member.
    pub sha1: Option<[u8; 20]>,
    /// The source flags the member as a bad dump. The recipe lists its SHA-1 and accepts it.
    pub bad_dump: bool,
    /// The source has no dump of the member. The range stays zero (catalogue quirk 10).
    pub no_dump: bool,
    /// Operations in order.
    pub chunks: Vec<Chunk>,
}

impl Step {
    /// A step that stores a constant and reads no member.
    #[must_use]
    pub fn is_fill(&self) -> bool {
        matches!(self.chunks.as_slice(), [Chunk::Fill { .. }])
    }

    /// The interleave the member's chunks use, from the first chunk.
    #[must_use]
    pub fn kind(&self) -> Option<Kind> {
        match self.chunks.first() {
            Some(Chunk::Load { kind, .. }) => Some(*kind),
            _ => None,
        }
    }
}

/// One region of a recipe.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegionPlan {
    /// The region.
    pub region: PlanRegion,
    /// Declared size in bytes: the normalized region has exactly this length.
    pub declared: u64,
    /// The pinned SHA-256 of the normalized region, once a review recorded it.
    pub norm_sha256: Option<[u8; 32]>,
    /// Steps in order. A later write replaces an earlier one.
    pub steps: Vec<Step>,
}

/// One runnable cartridge identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recipe {
    /// Recipe id. It is the prepared-image recipe id and part of the identity.
    pub id: String,
    /// The set name the recipe selects.
    pub set: String,
    /// The direct parent's set name.
    pub parent: Option<String>,
    /// The BIOS set whose archive may hold members of this cartridge.
    pub bios: Option<String>,
    /// Support level.
    pub support: Support,
    /// Board profile token.
    pub board: String,
    /// Cartridge RAM in bytes.
    pub cart_ram: u32,
    /// NGH number of the `.neo` header, when a review recorded it.
    pub ngh: Option<u32>,
    /// The set this recipe is the same cartridge as.
    pub alias_of: Option<String>,
    /// Static transforms the recipe needs, in order.
    pub transforms: Vec<String>,
    /// Running devices the cartridge has.
    pub devices: Vec<String>,
    /// Facts the importer reports and does not act on.
    pub notes: Vec<String>,
    /// Where the recipe comes from and whether it was reviewed.
    pub provenance: String,
    /// Per-revision qualification status (I-NG-QUAL, plan D13).
    pub qual_status: QualStatus,
    /// SHA-256 of the canonical qualification evidence record, when recorded.
    pub qual_evidence_sha256: Option<[u8; 32]>,
    /// Regions in file order.
    pub regions: Vec<RegionPlan>,
}

impl Recipe {
    /// The plan of one region.
    #[must_use]
    pub fn region(&self, region: PlanRegion) -> Option<&RegionPlan> {
        self.regions.iter().find(|plan| plan.region == region)
    }

    /// The runtime protection device named by this recipe row.
    #[must_use]
    pub fn protection_kind(&self) -> ProtectionKind {
        self.devices
            .iter()
            .find_map(|device| {
                Some(match device.as_str() {
                    "pro-ct0" => ProtectionKind::ProCt0,
                    "kof98-overlay" => ProtectionKind::Kof98Overlay,
                    "mslugx-serial" => ProtectionKind::MslugxSerial,
                    "pvc" => ProtectionKind::Pvc,
                    "sma-kof99" => ProtectionKind::SmaKof99,
                    "sma-garou" => ProtectionKind::SmaGarou,
                    "sma-garouh" => ProtectionKind::SmaGarouh,
                    "sma-mslug3" => ProtectionKind::SmaMslug3,
                    "sma-mslug3a" => ProtectionKind::SmaMslug3a,
                    "sma-kof2000" => ProtectionKind::SmaKof2000,
                    _ => return None,
                })
            })
            .unwrap_or(ProtectionKind::None)
    }

    /// The fix-layer banking mode named by this recipe row's board token.
    #[must_use]
    pub fn fix_bank(&self) -> FixBank {
        match self.board.as_str() {
            "fix-bank-1" | "cmc-fix-1" => FixBank::PerLine,
            "fix-bank-2" | "cmc-fix-2" => FixBank::PerTile,
            _ => FixBank::None,
        }
    }

    /// The multi-play link profile implied by this recipe row (S-NG-MVS
    /// quirks 21 and 28).
    ///
    /// Selects [`LinkProfile::Linkable`] when the row names one of the three
    /// linkable titles (by set name, parent set, recorded NGH `0x0006` /
    /// `0x0019` / `0x0038`, board token [`LINKABLE_BOARD`] or device token
    /// [`LINK_DEVICE_TOKEN`]), and [`LinkProfile::None`] for every other row.
    #[must_use]
    pub fn link_profile(&self) -> LinkProfile {
        let by_set = LINKABLE_SETS.contains(&self.set.as_str())
            || self
                .parent
                .as_deref()
                .is_some_and(|parent| LINKABLE_SETS.contains(&parent));
        let by_ngh = self
            .ngh
            .and_then(|ngh| u16::try_from(ngh).ok())
            .is_some_and(is_linkable_ngh);
        let by_token =
            self.board == LINKABLE_BOARD || self.devices.iter().any(|dev| dev == LINK_DEVICE_TOKEN);
        if by_set || by_ngh || by_token {
            LinkProfile::Linkable
        } else {
            LinkProfile::None
        }
    }

    /// The `BrezzaSoft` cartridge battery RAM and V-Liner I/O profile implied
    /// by this recipe row (S-NG-PROT R6).
    #[must_use]
    pub fn cart_ram_profile(&self) -> CartRamProfile {
        let is_set = |list: &[&str]| {
            list.contains(&self.set.as_str())
                || self
                    .parent
                    .as_deref()
                    .is_some_and(|parent| list.contains(&parent))
        };
        let has_dev = |token: &str| self.devices.iter().any(|dev| dev == token);
        if is_set(&VLINER_SETS) || has_dev(VLINER_IO_DEVICE_TOKEN) {
            CartRamProfile::Ram8KVlinerIo
        } else if is_set(&JOCKEYGP_SETS)
            || has_dev(CART_RAM_8K_DEVICE_TOKEN)
            || self.cart_ram as usize == CART_RAM_8K_BYTES
        {
            CartRamProfile::Ram8K
        } else {
            CartRamProfile::None
        }
    }
}

/// A catalogue file (recipes or inventory) that failed a check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CatalogueError {
    /// The 1-based line, or 0 for a whole-file check.
    pub line: usize,
    /// What is wrong.
    pub reason: String,
}

impl fmt::Display for CatalogueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "catalogue: {}", self.reason)
        } else {
            write!(f, "catalogue line {}: {}", self.line, self.reason)
        }
    }
}

impl std::error::Error for CatalogueError {}

pub(super) fn fail<T>(line: usize, reason: impl Into<String>) -> Result<T, CatalogueError> {
    Err(CatalogueError {
        line,
        reason: reason.into(),
    })
}

/// Which step of name resolution produced a match (catalogue quirk 6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Via {
    /// An exact recipe id.
    Id,
    /// An exact set name.
    SetName,
    /// The alias table.
    Alias,
    /// A unique match by member hashes in the user's archives.
    MemberHash,
    /// A unique match by the hashes of the normalized regions (`.neo`).
    NormalizedHash,
}

/// A recipe selected by name.
#[derive(Clone, Copy, Debug)]
pub struct Resolved<'a> {
    /// The recipe, after following `alias_of`.
    pub recipe: &'a Recipe,
    /// The step that matched.
    pub via: Via,
}

/// Why a name selected no single recipe.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NameError {
    /// No recipe has this id, set name or alias.
    Unknown,
    /// Two recipes match at the same step. The ids are sorted.
    Ambiguous {
        /// The step.
        via: Via,
        /// Recipe ids.
        candidates: Vec<String>,
    },
}

/// The recipes and the alias table.
#[derive(Clone, Debug)]
pub struct Catalogue {
    recipes: Vec<Recipe>,
    by_id: HashMap<String, usize>,
    by_set: HashMap<String, usize>,
    aliases: BTreeMap<String, Vec<usize>>,
}

/// The recipe catalogue that ships with the crate.
///
/// # Errors
/// The [`CatalogueError`] of the embedded text. A test keeps it from happening.
pub fn builtin() -> Result<&'static Catalogue, &'static CatalogueError> {
    static CELL: OnceLock<Result<Catalogue, CatalogueError>> = OnceLock::new();
    CELL.get_or_init(|| Catalogue::parse(BUILTIN_RECIPES))
        .as_ref()
}

/// The name a user's file or archive stands for: the last path component in
/// ASCII lowercase, without one `.zip`, `.7z` or `.neo` extension.
#[must_use]
pub fn name_key(file_name: &str) -> String {
    let base = file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(file_name)
        .to_ascii_lowercase();
    for extension in [".zip", ".7z", ".neo"] {
        if let Some(stem) = base.strip_suffix(extension) {
            return stem.to_owned();
        }
    }
    base
}

impl Catalogue {
    /// Parse recipe text.
    ///
    /// # Errors
    /// A [`CatalogueError`] for the first failed check in the module header.
    pub fn parse(text: &str) -> Result<Self, CatalogueError> {
        if text.len() > MAX_CATALOGUE_BYTES {
            return fail(0, "text is larger than the catalogue limit");
        }
        let mut recipes: Vec<Recipe> = Vec::new();
        let mut aliases: Vec<(usize, String, String)> = Vec::new();
        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            if raw.is_empty() || raw.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = raw.split('\t').collect();
            match fields[0] {
                "A" => {
                    if fields.len() != 3 || !token(fields[1]) || fields[2].is_empty() {
                        return fail(line, "an alias line has the fields alias and set");
                    }
                    aliases.push((line, fields[1].to_owned(), fields[2].to_owned()));
                }
                "R" => {
                    if recipes.len() >= MAX_RECIPES {
                        return fail(line, "more recipes than the catalogue limit");
                    }
                    recipes.push(parse_recipe(&fields, line)?);
                }
                "G" => {
                    let Some(recipe) = recipes.last_mut() else {
                        return fail(line, "a region line comes before any recipe");
                    };
                    let plan = parse_region(&fields, line)?;
                    if recipe.regions.iter().any(|r| r.region == plan.region) {
                        return fail(line, format!("region {} appears twice", plan.region.name()));
                    }
                    recipe.regions.push(plan);
                }
                "L" => {
                    let Some(plan) = recipes.last_mut().and_then(|r| r.regions.last_mut()) else {
                        return fail(line, "a step line comes before any region");
                    };
                    if plan.steps.len() >= MAX_STEPS_PER_REGION {
                        return fail(line, "more steps than the region limit");
                    }
                    let step = parse_step(&fields, line)?;
                    check_extent(&step, plan, line)?;
                    plan.steps.push(step);
                }
                other => return fail(line, format!("unknown record {other:?}")),
            }
        }
        Self::link(recipes, aliases)
    }

    fn link(
        mut recipes: Vec<Recipe>,
        aliases: Vec<(usize, String, String)>,
    ) -> Result<Self, CatalogueError> {
        recipes.sort_by(|a, b| a.id.cmp(&b.id));
        let mut by_id = HashMap::new();
        let mut by_set = HashMap::new();
        for (index, recipe) in recipes.iter().enumerate() {
            if by_id.insert(recipe.id.clone(), index).is_some() {
                return fail(0, format!("recipe id {} appears twice", recipe.id));
            }
            if by_set.insert(recipe.set.clone(), index).is_some() {
                return fail(0, format!("set {} has two recipes", recipe.set));
            }
        }
        for recipe in &recipes {
            if let Some(parent) = &recipe.parent
                && !by_set.contains_key(parent)
            {
                return fail(0, format!("{}: parent {parent} has no recipe", recipe.set));
            }
            if let Some(target) = &recipe.alias_of
                && !by_set.contains_key(target)
            {
                return fail(
                    0,
                    format!("{}: alias_of {target} has no recipe", recipe.set),
                );
            }
        }
        let mut table: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (line, alias, set) in aliases {
            let Some(&target) = by_set.get(&set) else {
                return fail(line, format!("alias {alias} names unknown set {set}"));
            };
            let list = table.entry(alias).or_default();
            if !list.contains(&target) {
                list.push(target);
            }
        }
        let catalogue = Self {
            recipes,
            by_id,
            by_set,
            aliases: table,
        };
        catalogue.check_links()?;
        Ok(catalogue)
    }

    /// Parent and `alias_of` chains end and stay short.
    fn check_links(&self) -> Result<(), CatalogueError> {
        for recipe in &self.recipes {
            let mut steps = 0;
            let mut walker = recipe;
            while let Some(parent) = &walker.parent {
                steps += 1;
                if steps > MAX_CHAIN || *parent == recipe.set {
                    return fail(0, format!("{}: parent chain does not end", recipe.set));
                }
                walker = &self.recipes[self.by_set[parent]];
            }
            let mut steps = 0;
            let mut walker = recipe;
            while let Some(target) = &walker.alias_of {
                steps += 1;
                if steps > MAX_CHAIN || *target == recipe.set {
                    return fail(0, format!("{}: alias_of chain does not end", recipe.set));
                }
                walker = &self.recipes[self.by_set[target]];
            }
        }
        Ok(())
    }

    /// All recipes, sorted by id.
    #[must_use]
    pub fn recipes(&self) -> &[Recipe] {
        &self.recipes
    }

    /// The recipe with this exact id.
    #[must_use]
    pub fn recipe(&self, id: &str) -> Option<&Recipe> {
        self.by_id.get(id).map(|&index| &self.recipes[index])
    }

    /// The recipe with this exact set name.
    #[must_use]
    pub fn by_set(&self, set: &str) -> Option<&Recipe> {
        self.by_set.get(set).map(|&index| &self.recipes[index])
    }

    /// The recipe that stands for `recipe` after following `alias_of`.
    #[must_use]
    pub fn canonical<'a>(&'a self, recipe: &'a Recipe) -> &'a Recipe {
        let mut walker = recipe;
        // `check_links` bounded the chain.
        for _ in 0..=MAX_CHAIN {
            match walker
                .alias_of
                .as_ref()
                .and_then(|target| self.by_set.get(target))
            {
                Some(&index) => walker = &self.recipes[index],
                None => break,
            }
        }
        walker
    }

    /// The direct parent, then its parent, and so on.
    #[must_use]
    pub fn parent_chain<'a>(&'a self, recipe: &'a Recipe) -> Vec<&'a Recipe> {
        let mut chain = Vec::new();
        let mut walker = recipe;
        while let Some(&index) = walker
            .parent
            .as_ref()
            .and_then(|parent| self.by_set.get(parent))
        {
            if chain.len() >= MAX_CHAIN {
                break;
            }
            walker = &self.recipes[index];
            chain.push(walker);
        }
        chain
    }

    /// The runtime protection device of `recipe`.
    #[must_use]
    pub fn protection_kind(&self, recipe: &Recipe) -> ProtectionKind {
        recipe.protection_kind()
    }

    /// The fix-layer banking mode of `recipe`.
    #[must_use]
    pub fn fix_bank(&self, recipe: &Recipe) -> FixBank {
        recipe.fix_bank()
    }

    /// The multi-play link profile of `recipe`, following `alias_of` and its
    /// parent chain (S-NG-MVS quirks 21 and 28).
    #[must_use]
    pub fn link_profile(&self, recipe: &Recipe) -> LinkProfile {
        let canonical = self.canonical(recipe);
        if canonical.link_profile().is_linkable()
            || self
                .parent_chain(canonical)
                .into_iter()
                .any(|ancestor| ancestor.link_profile().is_linkable())
        {
            LinkProfile::Linkable
        } else {
            LinkProfile::None
        }
    }

    /// The `BrezzaSoft` cartridge battery RAM and V-Liner I/O profile of
    /// `recipe`, following `alias_of` and its parent chain (S-NG-PROT R6).
    #[must_use]
    pub fn cart_ram_profile(&self, recipe: &Recipe) -> CartRamProfile {
        let canonical = self.canonical(recipe);
        let mut profile = canonical.cart_ram_profile();
        if profile == CartRamProfile::Ram8KVlinerIo {
            return profile;
        }
        for ancestor in self.parent_chain(canonical) {
            match ancestor.cart_ram_profile() {
                CartRamProfile::Ram8KVlinerIo => return CartRamProfile::Ram8KVlinerIo,
                CartRamProfile::Ram8K => profile = CartRamProfile::Ram8K,
                CartRamProfile::None => {}
            }
        }
        profile
    }

    /// Steps 1 to 3 of name resolution: id, set name, alias table.
    ///
    /// # Errors
    /// [`NameError::Unknown`], or [`NameError::Ambiguous`] when two recipes
    /// match at the alias step.
    pub fn resolve_name(&self, name: &str) -> Result<Resolved<'_>, NameError> {
        let key = name.to_ascii_lowercase();
        if let Some(&index) = self.by_id.get(&key) {
            return Ok(self.resolved(index, Via::Id));
        }
        if let Some(&index) = self.by_set.get(&key) {
            return Ok(self.resolved(index, Via::SetName));
        }
        if let Some(list) = self.aliases.get(&key) {
            let distinct: BTreeSet<usize> = list
                .iter()
                .map(|&index| self.by_set[&self.canonical(&self.recipes[index]).set])
                .collect();
            let mut found = distinct.into_iter();
            return match (found.next(), found.next()) {
                (Some(index), None) => Ok(self.resolved(index, Via::Alias)),
                (Some(first), Some(second)) => {
                    let mut candidates = vec![
                        self.recipes[first].id.clone(),
                        self.recipes[second].id.clone(),
                    ];
                    candidates.extend(found.map(|index| self.recipes[index].id.clone()));
                    Err(NameError::Ambiguous {
                        via: Via::Alias,
                        candidates,
                    })
                }
                _ => Err(NameError::Unknown),
            };
        }
        Err(NameError::Unknown)
    }

    fn resolved(&self, index: usize, via: Via) -> Resolved<'_> {
        Resolved {
            recipe: self.canonical(&self.recipes[index]),
            via,
        }
    }
}

pub(super) fn token(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 48
        && text.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        })
}

fn list(text: &str, line: usize, what: &str) -> Result<Vec<String>, CatalogueError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for item in text.split(',') {
        if !token(item) {
            return fail(line, format!("{what} has a bad token {item:?}"));
        }
        out.push(item.to_owned());
    }
    Ok(out)
}

pub(super) fn number(text: &str, line: usize, what: &str) -> Result<u64, CatalogueError> {
    // `parse` accepts a leading plus sign; the format does not.
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return fail(line, format!("{what} is not a decimal number"));
    }
    text.parse::<u64>()
        .or_else(|_| fail(line, format!("{what} is too large")))
}

pub(super) fn hex<const N: usize>(
    text: &str,
    line: usize,
    what: &str,
) -> Result<[u8; N], CatalogueError> {
    let bytes = text.as_bytes();
    if bytes.len() != N * 2 {
        return fail(line, format!("{what} is not {} hex digits", N * 2));
    }
    let mut out = [0_u8; N];
    for (slot, pair) in out.iter_mut().zip(bytes.as_chunks::<2>().0) {
        let digit = |b: u8| match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            _ => None,
        };
        match (digit(pair[0]), digit(pair[1])) {
            (Some(high), Some(low)) => *slot = (high << 4) | low,
            _ => return fail(line, format!("{what} is not lowercase hex")),
        }
    }
    Ok(out)
}

fn optional(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

fn parse_recipe(fields: &[&str], line: usize) -> Result<Recipe, CatalogueError> {
    if fields.len() != 14 && fields.len() != 16 {
        return fail(line, "a recipe line has 13 or 15 fields");
    }
    let id = fields[1];
    if PreparedImage::new(id, 0).is_err() {
        return fail(line, "recipe id is outside the prepared-image grammar");
    }
    if !token(fields[2]) {
        return fail(line, "set name is not a token");
    }
    let support =
        Support::parse(fields[5]).map_or_else(|| fail(line, "unknown support level"), Ok)?;
    if !token(fields[6]) {
        return fail(line, "board is not a token");
    }
    let cart_ram = u32::try_from(number(fields[7], line, "cart_ram")?)
        .or_else(|_| fail(line, "cart_ram is too large"))?;
    let ngh = if fields[8].is_empty() {
        None
    } else {
        Some(
            u32::try_from(number(fields[8], line, "ngh")?)
                .or_else(|_| fail(line, "ngh is too large"))?,
        )
    };
    let (qual_status, qual_evidence_sha256) = if fields.len() == 16 {
        let qs = QualStatus::parse(fields[14])
            .map_or_else(|| fail(line, "unknown qualification status"), Ok)?;
        let evidence = if fields[15] == "-" {
            None
        } else {
            Some(hex::<32>(fields[15], line, "qualification evidence")?)
        };
        if qs == QualStatus::Supported && evidence.is_none() {
            return fail(
                line,
                "supported row requires a qualification evidence SHA-256",
            );
        }
        if qs == QualStatus::Supported && support != Support::Runnable {
            return fail(line, "supported row must have support level runnable");
        }
        (qs, evidence)
    } else {
        (QualStatus::IdentifiedByCatalogue, None)
    };
    Ok(Recipe {
        id: id.to_owned(),
        set: fields[2].to_owned(),
        parent: optional(fields[3]),
        bios: optional(fields[4]),
        support,
        board: fields[6].to_owned(),
        cart_ram,
        ngh,
        alias_of: optional(fields[9]),
        transforms: list(fields[10], line, "transforms")?,
        devices: list(fields[11], line, "devices")?,
        notes: list(fields[12], line, "notes")?,
        provenance: fields[13].to_owned(),
        qual_status,
        qual_evidence_sha256,
        regions: Vec::new(),
    })
}

fn parse_region(fields: &[&str], line: usize) -> Result<RegionPlan, CatalogueError> {
    if fields.len() != 4 {
        return fail(line, "a region line has 3 fields");
    }
    let Some(region) = PlanRegion::parse(fields[1]) else {
        return fail(line, format!("unknown region {:?}", fields[1]));
    };
    let declared = number(fields[2], line, "declared size")?;
    if declared > MAX_REGION_BYTES {
        return fail(line, "declared size is above the region limit");
    }
    let norm_sha256 = if fields[3].is_empty() {
        None
    } else {
        Some(hex::<32>(fields[3], line, "normalized hash")?)
    };
    Ok(RegionPlan {
        region,
        declared,
        norm_sha256,
        steps: Vec::new(),
    })
}

fn parse_step(fields: &[&str], line: usize) -> Result<Step, CatalogueError> {
    if fields.len() != 7 {
        return fail(line, "a step line has 6 fields");
    }
    let size = number(fields[2], line, "size")?;
    if size > MAX_REGION_BYTES {
        return fail(line, "size is above the region limit");
    }
    let sha1 = if fields[1].is_empty() {
        None
    } else {
        Some(hex::<20>(fields[1], line, "sha1")?)
    };
    let crc32 = if fields[3].is_empty() {
        None
    } else {
        Some(u32::from_be_bytes(hex::<4>(fields[3], line, "crc32")?))
    };
    let mut bad_dump = false;
    let mut no_dump = false;
    for flag in list(fields[5], line, "flags")? {
        match flag.as_str() {
            "bad-dump" => bad_dump = true,
            "no-dump" => no_dump = true,
            other => return fail(line, format!("unknown flag {other:?}")),
        }
    }
    let chunks = parse_chunks(fields[6], line)?;
    let step = Step {
        name: fields[4].to_owned(),
        size,
        crc32,
        sha1,
        bad_dump,
        no_dump,
        chunks,
    };
    check_step(&step, line)?;
    Ok(step)
}

fn parse_chunks(text: &str, line: usize) -> Result<Vec<Chunk>, CatalogueError> {
    let mut chunks = Vec::new();
    for item in text.split(',') {
        if chunks.len() >= MAX_CHUNKS_PER_STEP {
            return fail(line, "more chunks than the step limit");
        }
        let parts: Vec<&str> = item.split(':').collect();
        let chunk = match parts.as_slice() {
            [word, offset, len] if Kind::parse(word).is_some() => Chunk::Load {
                kind: Kind::parse(word).unwrap_or(Kind::Copy),
                offset: number(offset, line, "offset")?,
                len: number(len, line, "length")?,
            },
            ["Continue", offset, len] => Chunk::Continue {
                offset: number(offset, line, "offset")?,
                len: number(len, line, "length")?,
            },
            ["Reload", offset, len] => Chunk::Reload {
                offset: number(offset, line, "offset")?,
                len: number(len, line, "length")?,
            },
            ["Skip", len] => Chunk::Skip {
                len: number(len, line, "length")?,
            },
            ["Fill", offset, len, value] => Chunk::Fill {
                offset: number(offset, line, "offset")?,
                len: number(len, line, "length")?,
                value: u8::try_from(number(value, line, "fill value")?)
                    .or_else(|_| fail(line, "fill value is above 255"))?,
            },
            _ => return fail(line, format!("cannot read the operation {item:?}")),
        };
        chunks.push(chunk);
    }
    Ok(chunks)
}

/// Quirk 2: the shape of a step and the bytes it consumes.
fn check_step(step: &Step, line: usize) -> Result<(), CatalogueError> {
    if step.is_fill() {
        if step.sha1.is_some() || step.crc32.is_some() || !step.name.is_empty() {
            return fail(line, "a fill step has no member");
        }
        if let [Chunk::Fill { len, .. }] = step.chunks.as_slice()
            && *len != step.size
        {
            return fail(line, "a fill step's size is the bytes it fills");
        }
        return Ok(());
    }
    if step.name.is_empty() {
        return fail(line, "a member step needs a name");
    }
    if step.sha1.is_none() && !step.no_dump {
        return fail(line, "a member step needs a SHA-1 unless it is a no-dump");
    }
    let Some(Chunk::Load { .. }) = step.chunks.first() else {
        return fail(line, "a member step starts with its interleave");
    };
    let mut consumed: u64 = 0;
    for (index, chunk) in step.chunks.iter().enumerate() {
        let len = match *chunk {
            Chunk::Load { len, .. } => {
                if index != 0 {
                    return fail(line, "only the first operation names the interleave");
                }
                len
            }
            Chunk::Continue { len, .. } | Chunk::Skip { len } => len,
            Chunk::Reload { len, .. } => {
                if len > step.size {
                    return fail(line, "a reload is longer than the member");
                }
                continue;
            }
            Chunk::Fill { .. } => return fail(line, "a fill cannot follow a member"),
        };
        consumed = consumed
            .checked_add(len)
            .map_or_else(|| fail(line, "operation lengths overflow"), Ok)?;
    }
    if consumed != step.size {
        return fail(line, "the operations do not account for the member size");
    }
    Ok(())
}

/// Quirk 3: no chunk writes outside the declared region.
fn check_extent(step: &Step, plan: &RegionPlan, line: usize) -> Result<(), CatalogueError> {
    let kind = step.kind().unwrap_or(Kind::Copy);
    for chunk in &step.chunks {
        let (offset, len, kind) = match *chunk {
            Chunk::Load { kind, offset, len } => (offset, len, kind),
            Chunk::Continue { offset, len } | Chunk::Reload { offset, len } => (offset, len, kind),
            Chunk::Fill { offset, len, .. } => (offset, len, Kind::Copy),
            Chunk::Skip { .. } => continue,
        };
        if len == 0 {
            continue;
        }
        if kind.needs_even() && len % 2 != 0 {
            return fail(line, "a word operation has an odd length");
        }
        if kind.last_destination(offset, len) >= plan.declared {
            return fail(line, "an operation writes past the declared region size");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA_A: &str = "0000000000000000000000000000000000000001";
    const SHA_B: &str = "0000000000000000000000000000000000000002";

    fn recipe_line(id: &str, set: &str, parent: &str, alias_of: &str, support: &str) -> String {
        format!("R\t{id}\t{set}\t{parent}\t\t{support}\tstandard\t0\t\t{alias_of}\t\t\t\tdraft")
    }

    fn sample() -> String {
        [
            "# comment".to_owned(),
            "A\tgame-b\tgame".to_owned(),
            recipe_line("neogeo.game.r1", "game", "", "", "runnable"),
            "G\tP\t16\t".to_owned(),
            format!("L\t{SHA_A}\t8\t00000001\tp1.p1\t\tWordSwap:0:8,Skip:0"),
            "G\tC\t64\t".to_owned(),
            format!("L\t{SHA_B}\t16\t\tc1.c1\t\tLane2:0:8,Continue:32:8"),
            "L\t\t4\t\t\t\tFill:60:4:255".to_owned(),
            recipe_line("neogeo.gamea.r1", "gamea", "game", "", "listed-only"),
            recipe_line("neogeo.gameb.r1", "gameb", "game", "game", "listed-only"),
        ]
        .join("\n")
    }

    #[test]
    fn a_sample_parses_into_recipes_in_id_order() {
        let catalogue = Catalogue::parse(&sample()).unwrap();
        let ids: Vec<&str> = catalogue.recipes().iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            ["neogeo.game.r1", "neogeo.gamea.r1", "neogeo.gameb.r1"]
        );
        let game = catalogue.by_set("game").unwrap();
        assert_eq!(game.support, Support::Runnable);
        assert_eq!(game.regions.len(), 2);
        let p = game.region(PlanRegion::Cart(Region::P)).unwrap();
        assert_eq!(p.declared, 16);
        assert_eq!(p.steps[0].kind(), Some(Kind::WordSwap));
        assert_eq!(p.steps[0].crc32, Some(1));
        let c = game.region(PlanRegion::Cart(Region::C)).unwrap();
        assert!(c.steps[1].is_fill());
        assert_eq!(
            catalogue
                .parent_chain(catalogue.by_set("gamea").unwrap())
                .len(),
            1
        );
    }

    #[test]
    fn name_resolution_follows_the_four_step_order() {
        let catalogue = Catalogue::parse(&sample()).unwrap();
        let by_id = catalogue.resolve_name("NEOGEO.GAME.R1").unwrap();
        assert_eq!((by_id.recipe.set.as_str(), by_id.via), ("game", Via::Id));
        let by_set = catalogue.resolve_name("GameA").unwrap();
        assert_eq!(
            (by_set.recipe.set.as_str(), by_set.via),
            ("gamea", Via::SetName)
        );
        let by_alias = catalogue.resolve_name("game-b").unwrap();
        assert_eq!(
            (by_alias.recipe.set.as_str(), by_alias.via),
            ("game", Via::Alias)
        );
        assert_eq!(
            catalogue.resolve_name("nothing").unwrap_err(),
            NameError::Unknown
        );
    }

    #[test]
    fn an_alias_of_link_resolves_to_the_target() {
        let catalogue = Catalogue::parse(&sample()).unwrap();
        let resolved = catalogue.resolve_name("gameb").unwrap();
        assert_eq!(resolved.recipe.set, "game");
        assert_eq!(resolved.via, Via::SetName);
    }

    #[test]
    fn two_recipes_at_the_alias_step_are_ambiguous_and_sorted() {
        let text = [
            "A\tshared\tzeta".to_owned(),
            "A\tshared\talpha".to_owned(),
            recipe_line("neogeo.zeta.r1", "zeta", "", "", "listed-only"),
            recipe_line("neogeo.alpha.r1", "alpha", "", "", "listed-only"),
        ]
        .join("\n");
        let catalogue = Catalogue::parse(&text).unwrap();
        assert_eq!(
            catalogue.resolve_name("shared").unwrap_err(),
            NameError::Ambiguous {
                via: Via::Alias,
                candidates: vec!["neogeo.alpha.r1".to_owned(), "neogeo.zeta.r1".to_owned()],
            }
        );
    }

    #[test]
    fn two_aliases_of_one_cartridge_are_not_ambiguous() {
        let text = [
            "A\tname\tgame".to_owned(),
            "A\tname\tgameb".to_owned(),
            recipe_line("neogeo.game.r1", "game", "", "", "listed-only"),
            recipe_line("neogeo.gameb.r1", "gameb", "", "game", "listed-only"),
        ]
        .join("\n");
        let catalogue = Catalogue::parse(&text).unwrap();
        assert_eq!(catalogue.resolve_name("name").unwrap().recipe.set, "game");
    }

    #[test]
    fn file_names_become_lowercase_keys() {
        assert_eq!(name_key("/roms/KoF98.ZIP"), "kof98");
        assert_eq!(name_key("C:\\roms\\mslug.7z"), "mslug");
        assert_eq!(name_key("cart.neo"), "cart");
        assert_eq!(name_key("plain"), "plain");
    }

    #[test]
    fn the_extent_formulas_match_a_byte_by_byte_walk() {
        for kind in [
            Kind::Copy,
            Kind::WordSwap,
            Kind::Lane2,
            Kind::Lane4,
            Kind::WordLane4,
        ] {
            for len in [2_u64, 4, 6, 8, 30] {
                let walked = (0..len).map(|k| kind.destination(10, k)).max().unwrap();
                assert_eq!(walked, kind.last_destination(10, len), "{kind:?} {len}");
            }
        }
    }

    #[test]
    fn hostile_offsets_are_errors_not_overflows() {
        let head = format!(
            "{}\nG\tP\t16\t\n",
            recipe_line("neogeo.game.r1", "game", "", "", "runnable")
        );
        for op in [
            "Copy:18446744073709551615:2",
            "Lane2:18446744073709551615:2",
            "Lane4:18446744073709551614:2",
            "WordLane4:18446744073709551615:2",
            "Copy:0:18446744073709551615",
        ] {
            let text = format!("{head}L\t{SHA_A}\t2\t\tp1.p1\t\t{op}");
            assert!(Catalogue::parse(&text).is_err(), "{op}");
        }
    }

    #[test]
    fn every_destination_of_a_chunk_is_distinct() {
        for kind in [
            Kind::Copy,
            Kind::WordSwap,
            Kind::Lane2,
            Kind::Lane4,
            Kind::WordLane4,
        ] {
            let mut seen = BTreeSet::new();
            for k in 0..64 {
                assert!(
                    seen.insert(kind.destination(0, k)),
                    "{kind:?} repeats at {k}"
                );
            }
        }
    }

    fn rejects(text: &str) -> CatalogueError {
        Catalogue::parse(text).unwrap_err()
    }

    #[test]
    fn malformed_text_is_refused_with_the_line() {
        let base = recipe_line("neogeo.game.r1", "game", "", "", "runnable");
        assert_eq!(rejects("X\t1").line, 1);
        assert_eq!(rejects("G\tP\t16\t").line, 1);
        assert_eq!(rejects("L\t1").line, 1);
        assert_eq!(rejects(&format!("{base}\nG\tP\t16\t\nG\tP\t16\t")).line, 3);
        assert_eq!(rejects(&format!("{base}\nG\tZZ\t16\t")).line, 2);
        assert_eq!(rejects(&format!("{base}\nG\tP\t999999999999\t")).line, 2);
        assert_eq!(
            rejects(&recipe_line("Bad Id", "game", "", "", "runnable")).line,
            1
        );
        assert_eq!(
            rejects(&recipe_line("neogeo.g.r1", "g", "", "", "maybe")).line,
            1
        );
    }

    #[test]
    fn step_arithmetic_is_checked() {
        let head = format!(
            "{}\nG\tP\t16\t\n",
            recipe_line("neogeo.game.r1", "game", "", "", "runnable")
        );
        // The operations account for 6 of 8 bytes.
        let short = format!("{head}L\t{SHA_A}\t8\t\tp1.p1\t\tCopy:0:6");
        assert_eq!(rejects(&short).line, 3);
        // The write goes past the declared size.
        let past = format!("{head}L\t{SHA_A}\t8\t\tp1.p1\t\tCopy:12:8");
        assert_eq!(rejects(&past).line, 3);
        // A word swap of odd length.
        let odd = format!("{head}L\t{SHA_A}\t7\t\tp1.p1\t\tWordSwap:0:7");
        assert_eq!(rejects(&odd).line, 3);
        // A member step with no hash and no no-dump flag.
        let no_hash = format!("{head}L\t\t8\t\tp1.p1\t\tCopy:0:8");
        assert_eq!(rejects(&no_hash).line, 3);
        // A no-dump member needs no hash.
        let no_dump = format!("{head}L\t\t8\t\tp1.p1\tno-dump\tCopy:0:8");
        assert!(Catalogue::parse(&no_dump).is_ok());
        // A hash is lowercase hex of the right length.
        let upper = format!(
            "{head}L\t{}\t8\t\tp1.p1\t\tCopy:0:8",
            SHA_A.to_uppercase().replace('0', "A")
        );
        assert_eq!(rejects(&upper).line, 3);
    }

    #[test]
    fn links_must_resolve_and_end() {
        let one = recipe_line("neogeo.a.r1", "a", "missing", "", "listed-only");
        assert_eq!(rejects(&one).line, 0);
        let loop_a = recipe_line("neogeo.a.r1", "a", "b", "", "listed-only");
        let loop_b = recipe_line("neogeo.b.r1", "b", "a", "", "listed-only");
        assert!(
            rejects(&format!("{loop_a}\n{loop_b}"))
                .reason
                .contains("does not end")
        );
        let alias_a = recipe_line("neogeo.a.r1", "a", "", "b", "listed-only");
        let alias_b = recipe_line("neogeo.b.r1", "b", "", "a", "listed-only");
        assert!(
            rejects(&format!("{alias_a}\n{alias_b}"))
                .reason
                .contains("does not end")
        );
        let twice = format!(
            "{}\n{}",
            recipe_line("neogeo.a.r1", "a", "", "", "listed-only"),
            recipe_line("neogeo.a.r1", "b", "", "", "listed-only")
        );
        assert!(rejects(&twice).reason.contains("appears twice"));
        assert!(rejects("A\tx\tnowhere").reason.contains("unknown set"));
    }

    #[test]
    fn four_v_roms_fill_one_shared_region_at_their_socket_offsets() {
        let catalogue = builtin().unwrap();
        for (set, id, sizes) in [
            ("kof98", "242", [4_u64, 4, 4, 4]),
            ("samsho2", "063", [2, 2, 2, 1]),
        ] {
            let recipe = catalogue.resolve_name(set).unwrap().recipe;
            let va = recipe.region(PlanRegion::Cart(Region::VA)).unwrap();
            assert!(recipe.region(PlanRegion::Cart(Region::VB)).is_none());
            assert_eq!(va.steps.len(), sizes.len());
            let mut offset = 0;
            for (index, (step, size)) in va.steps.iter().zip(sizes).enumerate() {
                let socket = index + 1;
                let len = size << 20;
                assert_eq!(step.name, format!("{id}-v{socket}.v{socket}"));
                assert!(step.sha1.is_some() && !step.no_dump);
                assert_eq!(step.size, len);
                assert_eq!(
                    step.chunks,
                    [Chunk::Load {
                        kind: Kind::Copy,
                        offset,
                        len,
                    }]
                );
                offset += len;
            }
            assert_eq!(va.declared, offset);
        }
    }

    #[test]
    fn the_shipped_catalogue_parses_and_enforces_review_and_qual_invariants() {
        let catalogue = builtin().expect("the embedded recipes parse");
        assert!(catalogue.recipes().len() > 300);
        assert!(
            catalogue
                .recipes()
                .iter()
                .all(|r| r.support != Support::Runnable || r.provenance.starts_with("reviewed:"))
        );
        let kof98 = catalogue.resolve_name("kof98").unwrap();
        assert_eq!(kof98.recipe.id, "neogeo.kof98.r1");
        assert!(!kof98.recipe.regions.is_empty());
        for r in catalogue.recipes() {
            match r.qual_status {
                QualStatus::Supported => {
                    assert_eq!(r.support, Support::Runnable);
                    assert!(r.provenance.starts_with("reviewed:"));
                    assert!(r.qual_evidence_sha256.is_some());
                }
                QualStatus::IdentifiedByCatalogue => {
                    assert!(r.qual_evidence_sha256.is_none());
                }
            }
        }
    }

    #[test]
    fn qual_status_columns_parse_and_enforce_invariants() {
        let ev = "ab".repeat(32);
        let ok_supported = format!(
            "R\tneogeo.s.r1\ts\t\t\trunnable\tstandard\t0\t\t\t\t\t\treviewed:t:2026-12-19\tsupported\t{ev}"
        );
        let cat = Catalogue::parse(&ok_supported).unwrap();
        let r = cat.by_set("s").unwrap();
        assert_eq!(r.qual_status, QualStatus::Supported);
        assert_eq!(r.qual_evidence_sha256, Some([0xab; 32]));

        let no_ev = "R\tneogeo.s.r1\ts\t\t\trunnable\tstandard\t0\t\t\t\t\t\treviewed:t:2026-12-19\tsupported\t-";
        assert!(Catalogue::parse(no_ev).is_err());

        let not_runnable = format!(
            "R\tneogeo.s.r1\ts\t\t\tlisted-only\tstandard\t0\t\t\t\t\t\tdraft\tsupported\t{ev}"
        );
        assert!(Catalogue::parse(&not_runnable).is_err());

        let bad_status =
            "R\tneogeo.s.r1\ts\t\t\tlisted-only\tstandard\t0\t\t\t\t\t\tdraft\tunknown\t-";
        assert!(Catalogue::parse(bad_status).is_err());

        let bad_count = "R\tneogeo.s.r1\ts\t\t\tlisted-only\tstandard\t0\t\t\t\t\t\tdraft\tidentified-by-catalogue";
        assert!(Catalogue::parse(bad_count).is_err());
    }

    #[test]
    fn protection_kind_selects_from_device_tokens() {
        let catalogue = Catalogue::parse(&sample()).unwrap();
        let mut recipe = catalogue.by_set("game").unwrap().clone();
        assert_eq!(recipe.protection_kind(), ProtectionKind::None);

        recipe.devices.push("link".to_owned());
        assert_eq!(recipe.protection_kind(), ProtectionKind::None);

        for (token, expected) in [
            ("pro-ct0", ProtectionKind::ProCt0),
            ("kof98-overlay", ProtectionKind::Kof98Overlay),
            ("mslugx-serial", ProtectionKind::MslugxSerial),
            ("pvc", ProtectionKind::Pvc),
            ("sma-kof99", ProtectionKind::SmaKof99),
            ("sma-garou", ProtectionKind::SmaGarou),
            ("sma-garouh", ProtectionKind::SmaGarouh),
            ("sma-mslug3", ProtectionKind::SmaMslug3),
            ("sma-mslug3a", ProtectionKind::SmaMslug3a),
            ("sma-kof2000", ProtectionKind::SmaKof2000),
        ] {
            recipe.devices = vec!["link".to_owned(), token.to_owned()];
            assert_eq!(recipe.protection_kind(), expected, "{token}");
        }
    }

    #[test]
    fn fix_bank_selects_from_board_tokens() {
        let catalogue = Catalogue::parse(&sample()).unwrap();
        let mut recipe = catalogue.by_set("game").unwrap().clone();
        for (token, expected) in [
            ("fix-bank-1", FixBank::PerLine),
            ("cmc-fix-1", FixBank::PerLine),
            ("fix-bank-2", FixBank::PerTile),
            ("cmc-fix-2", FixBank::PerTile),
            ("standard", FixBank::None),
        ] {
            recipe.board = token.to_owned();
            assert_eq!(recipe.fix_bank(), expected, "{token}");
        }
    }

    #[test]
    fn link_profile_selects_only_the_three_linkable_titles_in_the_catalogue() {
        let catalogue = builtin().expect("the embedded recipes parse");
        for set in LINKABLE_SETS {
            let recipe = catalogue
                .by_set(set)
                .unwrap_or_else(|| panic!("missing catalogue set {set}"));
            assert_eq!(
                catalogue.link_profile(recipe),
                LinkProfile::Linkable,
                "{set}"
            );
        }
        // Every other catalogued set stays plain.
        let linkable_count = catalogue
            .recipes()
            .iter()
            .filter(|recipe| catalogue.link_profile(recipe).is_linkable())
            .count();
        assert_eq!(linkable_count, LINKABLE_SETS.len());

        // Reviewed recipes can also select Linkable via recorded NGH, board or device token.
        let text = "\
R\tneogeo.byngh.r1\tbyngh\t\t\trunnable\tstandard\t0\t56\t\t\t\t\tdraft
R\tneogeo.byboard.r1\tbyboard\t\t\trunnable\tlinkable\t0\t\t\t\t\t\tdraft
R\tneogeo.bydev.r1\tbydev\t\t\trunnable\tstandard\t0\t\t\t\tlink\t\tdraft
R\tneogeo.plain.r1\tplain\t\t\trunnable\tstandard\t0\t578\t\t\t\t\tdraft
R\tneogeo.clone.r1\tclone\tbyngh\t\trunnable\tstandard\t0\t\t\t\t\t\tdraft
";
        let custom = Catalogue::parse(text).unwrap();
        assert_eq!(
            custom.link_profile(custom.by_set("byngh").unwrap()),
            LinkProfile::Linkable
        );
        assert_eq!(
            custom.link_profile(custom.by_set("byboard").unwrap()),
            LinkProfile::Linkable
        );
        assert_eq!(
            custom.link_profile(custom.by_set("bydev").unwrap()),
            LinkProfile::Linkable
        );
        assert_eq!(
            custom.link_profile(custom.by_set("clone").unwrap()),
            LinkProfile::Linkable
        );
        assert_eq!(
            custom.link_profile(custom.by_set("plain").unwrap()),
            LinkProfile::None
        );
    }
}
