// SPDX-License-Identifier: MPL-2.0
//! The typed manifest of format 1.

/// The format this build reads.
pub const FORMAT: u64 = 1;

/// A checked `pack.toml`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub authors: Vec<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub games: Vec<Game>,
    pub body: Body,
}

/// One `[[game]]` table.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Game {
    /// A label for people, never compared.
    pub title: Option<String>,
    pub identity: GameIdentity,
    pub line: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GameIdentity {
    /// `rom-sha1`: SHA-1 of the image as the hacks library hashes it.
    RomSha1([u8; 20]),
    /// `disc`: the `disc-canon-v1` fingerprint.
    Disc([u8; 32]),
}

/// What follows the common part, selected by `kind`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Body {
    Graphics(Graphics),
    Overlay(Overlay),
}

/// A file of the pack that the manifest names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Asset {
    /// The path exactly as the manifest writes it.
    pub path: String,
    pub line: u32,
}

/// `[graphics]` and its `[[replace]]` rules, in file order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Graphics {
    pub system: GraphicsSystem,
    /// 1 to 4.
    pub scale: u32,
    pub rules: Vec<Rule>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GraphicsSystem {
    MegaDrive,
}

/// Where a picture's colours come from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Colours {
    /// The game's palette: an indexed picture.
    Game,
    /// The picture's own: an RGBA picture.
    Own,
}

/// One `[[replace]]` table.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rule {
    pub image: Asset,
    pub grid: Grid,
    pub matching: Matching,
    /// The rule's own `colours`, or the one of `[graphics]`.
    pub colours: Colours,
    pub conditions: Conditions,
    pub line: u32,
}

/// The cells one picture covers, row by row from the top left.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Grid {
    pub columns: u32,
    pub rows: u32,
    /// `columns × rows` entries. `None` is `"-"`, no cell here.
    pub cells: Vec<Option<CellKey>>,
}

/// The 64-bit key of a cell's bytes.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CellKey(pub u64);

impl CellKey {
    /// `"blank"`: the key of the all-transparent cell.
    pub const BLANK: Self = Self(0xf6e9_be5d_7063_2cf5);
}

/// The 64-bit key of the colours a cell uses.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PaletteKey(pub u64);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Matching {
    /// Every cell on its own.
    #[default]
    Cell,
    /// A cell only among its neighbours in the grid.
    Group,
}

/// The optional conditions of a rule. `None` always holds.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Conditions {
    /// Any of these layers.
    pub layers: Option<Vec<Layer>>,
    pub priority: Option<bool>,
    /// 0 to 3.
    pub palette_line: Option<u8>,
    pub palette: Option<PaletteKey>,
    pub flip: Option<Flip>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layer {
    PlaneA,
    PlaneB,
    Window,
    Sprite,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Flip {
    None,
    Horizontal,
    Vertical,
    Both,
}

/// `[overlay]` with the tables of its form, in file order. `result` is the
/// identity the author requires of the result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Overlay {
    Files {
        volume: Volume,
        files: Vec<FileReplacement>,
        result: Option<[u8; 32]>,
    },
    Sectors {
        ranges: Vec<SectorRange>,
        result: Option<[u8; 32]>,
    },
    Bytes {
        ranges: Vec<ByteRange>,
        /// Ranges may end past the end of the image.
        grow: bool,
        /// `md-checksum = "fix"`.
        fix_md_checksum: bool,
        result: Option<[u8; 20]>,
    },
    Patch {
        patch: Asset,
        result: Option<[u8; 20]>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Volume {
    Iso9660,
}

/// One `[[file]]` table.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileReplacement {
    /// The path in the disc's volume, as written.
    pub path: String,
    pub with: Asset,
    pub place: Place,
    pub line: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Place {
    #[default]
    Auto,
    InPlace,
}

/// One `[[sectors]]` table.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SectorRange {
    /// The first sector, counted from the start of the program area.
    pub lba: u32,
    pub mode: SectorMode,
    pub file: Asset,
    pub line: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectorMode {
    /// 2,048 user bytes per sector.
    Mode1,
    /// 2,352 bytes per sector.
    Raw,
}

/// One `[[bytes]]` table.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ByteRange {
    pub at: u64,
    pub file: Asset,
    pub line: u32,
}
