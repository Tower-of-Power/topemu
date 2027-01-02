// SPDX-License-Identifier: MPL-2.0
//! What the desktop knows about each console, one file per system (ADR-0064).
//!
//! `src/family/<name>.rs` declares a system that has a [`Family`]: it exports
//! `SYSTEM`, a [`SystemDecl`], and `FAMILY`, a [`FamilyDecl`]. The build script
//! finds the file, so a new console edits nothing here. The variant of
//! [`Family`] and [`System`] is the file name in `CamelCase`: `pc_engine.rs`
//! gives `PcEngine`.
//!
//! `src/listed/<name>.rs` exports `SYSTEM` only: a library row whose games carry
//! the family of another file, or none. It is closed. A new console goes in
//! `src/family/`, whether it starts from a cartridge, a disc, a package or
//! nothing.
//!
//! A console added after ADR-0064 has one name: the file name, [`FamilyDecl::key`],
//! `schemas/<name>.lock` and `locales/<lang>/<name>.ftl` are equal.
//!
//! This crate holds names and other data about systems, and no behaviour.
#![no_std]
#![forbid(unsafe_code)]
#![allow(
    clippy::needless_update,
    reason = "a file ends with `..BASE` even when it sets every field, so a new field does not edit it"
)]

/// Qualified choices in order of decreasing cost (ADR-0076 §1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeclaredProfile {
    Exact,
    Play,
    Fast,
}

const fn valid_profiles(profiles: &[DeclaredProfile]) -> bool {
    use DeclaredProfile::{Exact, Fast, Play};
    matches!(
        profiles,
        [Exact] | [Exact, Play | Fast] | [Exact, Play, Fast]
    )
}

/// One row of the library.
#[derive(Debug)]
pub struct SystemDecl {
    /// Permanent text of the system, such as `tiger.gamecom`. Settings files
    /// hold it.
    pub key: &'static str,
    /// Name in the sidebar. The visible order sorts by it.
    pub label: &'static str,
    /// Name where there is little room.
    pub short: &'static str,
    /// A few letters for the round badge.
    pub mark: &'static str,
    pub colour: Colour,
    /// Whether it has a settings page and stands in the pickers.
    pub settings: bool,
    /// Qualified profiles in order. A board may omit an unqualified Play.
    pub execution_profiles: &'static [DeclaredProfile],
    /// Name of its files in the public game database, such as `a2600`. Set it
    /// only where that name is not [`FamilyDecl::key`]. [`System::database`]
    /// reads it.
    pub database: &'static str,
}

impl SystemDecl {
    /// The defaults. A file ends with `..SystemDecl::BASE`, so a new field
    /// edits no file that does not need it. Empty texts do not compile.
    pub const BASE: Self = Self {
        key: "",
        label: "",
        short: "",
        mark: "",
        colour: Colour::Text,
        settings: true,
        execution_profiles: &[DeclaredProfile::Exact],
        database: "",
    };
}

/// Fixed bytes at an offset near the start of a cartridge image (ADR-0064 §5.1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mark {
    pub at: usize,
    pub bytes: &'static [u8],
}

/// What a declared family's extension is worth against the mark of another
/// system (ADR-0064 §5.1).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Name {
    /// Another system's mark outranks the extension (the default).
    #[default]
    Yields,
    /// The extension still selects the family when another system has a mark.
    /// Kept only for Game.com until its follow-up pull request (ADR-0064 §11 Q4).
    Holds,
}

/// How a declared family claims a cartridge file (ADR-0064 §5.1).
#[derive(Clone, Copy, Debug)]
pub struct Claims {
    /// Extensions that name this system and no other.
    pub extensions: &'static [&'static str],
    /// Extensions that another declared family also uses.
    pub shared_extensions: &'static [&'static str],
    /// Bytes at fixed offsets near the start. One match is enough.
    pub marks: &'static [Mark],
    /// For evidence that is not bytes at an offset, such as a checksum.
    pub evidence: Option<fn(head: &[u8], len: u64) -> bool>,
    /// What an extension is worth against the mark of another system.
    pub name: Name,
    /// Whether a match in the cartridge database selects the family.
    pub database: bool,
}

impl Claims {
    /// No claims: the family uses a legacy resolver or does not start from a
    /// cartridge file.
    pub const BASE: Self = Self {
        extensions: &[],
        shared_extensions: &[],
        marks: &[],
        evidence: None,
        name: Name::Yields,
        database: false,
    };

    /// Whether the family participates in declared cartridge detection.
    #[must_use]
    pub const fn is_declared(&self) -> bool {
        !self.extensions.is_empty()
            || !self.shared_extensions.is_empty()
            || !self.marks.is_empty()
            || self.evidence.is_some()
    }

    /// Whether the bytes carry any mark or evidence of this family.
    #[must_use]
    pub fn has_mark(&self, head: &[u8], len: u64) -> bool {
        self.marks.iter().any(|mark| {
            mark.at
                .checked_add(mark.bytes.len())
                .and_then(|end| head.get(mark.at..end))
                == Some(mark.bytes)
        }) || self.evidence.is_some_and(|check| check(head, len))
    }

    /// Whether `extension` is listed in `extensions`.
    #[must_use]
    pub fn has_extension(&self, extension: &str) -> bool {
        self.extensions
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    }

    /// Whether `extension` is listed in `shared_extensions`.
    #[must_use]
    pub fn has_shared_extension(&self, extension: &str) -> bool {
        self.shared_extensions
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    }
}

/// What the desktop knows about a family that has its own files.
#[derive(Debug)]
pub struct FamilyDecl {
    /// The family's short word, such as `gamecom`: its choice in the system
    /// picker, and the start of its file names and settings.
    pub key: &'static str,
    /// Name in messages, in the system picker and in a movie.
    pub label: &'static str,
    /// ADR-0005 frame-cut convention as amended by ADR-0020, ADR-0025 and
    /// ADR-0027.
    pub frame_cut: u8,
    /// Whether one file can be a game of the family, so that the system picker
    /// offers it. A family of discs says no, as its discs are recognised, and so
    /// does one whose titles are in the build.
    pub single_file: bool,
    /// The evidence that selects the family for a cartridge file (ADR-0064 §5).
    pub claims: Claims,
}

impl FamilyDecl {
    /// The defaults, as [`SystemDecl::BASE`].
    pub const BASE: Self = Self {
        key: "",
        label: "",
        frame_cut: 1,
        single_file: true,
        claims: Claims::BASE,
    };
}

/// The colour of a system's badge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Colour {
    Rgb(u8, u8, u8),
    // The slots of the theme. A new system uses `Rgb`.
    MegaDrive,
    MegaCd,
    S32x,
    MasterSystem,
    GameGear,
    Sg1000,
    /// The colour of plain text.
    Text,
}

include!(concat!(env!("OUT_DIR"), "/families.rs"));

/// [`System::All`] has no file: it is not a system.
const ALL_GAMES: SystemDecl = SystemDecl {
    key: "all",
    label: "All Games",
    short: "All Games",
    settings: false,
    ..SystemDecl::BASE
};

/// [`System::ROWS`] as an array.
const ROWS: [System; SYSTEMS.len()] = {
    let mut rows = [System::All; SYSTEMS.len()];
    let mut len = 1;
    // Insert each system before the first that has a later label.
    while len < rows.len() {
        let mut at = len;
        while at > 1 && label_is_before(SYSTEMS[len], rows[at - 1]) {
            rows[at] = rows[at - 1];
            at -= 1;
        }
        rows[at] = SYSTEMS[len];
        len += 1;
    }
    rows
};

/// [`System::CATALOG`] as an array.
const CATALOG: [System; with_settings()] = {
    let mut catalog = [System::All; with_settings()];
    let (mut row, mut len) = (0, 0);
    while row < ROWS.len() {
        if ROWS[row].info().settings {
            catalog[len] = ROWS[row];
            len += 1;
        }
        row += 1;
    }
    catalog
};

const fn with_settings() -> usize {
    let (mut row, mut count) = (0, 0);
    while row < SYSTEMS.len() {
        count += SYSTEMS[row].info().settings as usize;
        row += 1;
    }
    count
}

const fn label_is_before(left: System, right: System) -> bool {
    let (left, right) = (left.info().label.as_bytes(), right.info().label.as_bytes());
    let mut at = 0;
    while at < left.len() && at < right.len() {
        let (a, b) = (
            left[at].to_ascii_lowercase(),
            right[at].to_ascii_lowercase(),
        );
        if a != b {
            return a < b;
        }
        at += 1;
    }
    left.len() < right.len()
}

const _: () = {
    let mut at = 1;
    while at < SYSTEM_DECLS.len() {
        let system = SYSTEM_DECLS[at];
        assert!(
            valid_profiles(system.execution_profiles),
            "execution profiles must start with Exact and follow cost order without repeats"
        );
        assert!(!system.key.is_empty(), "a system has no key");
        assert!(!system.label.is_empty(), "a system has no label");
        assert!(!system.short.is_empty(), "a system has no short name");
        assert!(!system.mark.is_empty(), "a system has no mark");
        at += 1;
    }
    at = 0;
    while at < FAMILY_DECLS.len() {
        assert!(!FAMILY_DECLS[at].key.is_empty(), "a family has no key");
        assert!(!FAMILY_DECLS[at].label.is_empty(), "a family has no label");
        at += 1;
    }
};

impl System {
    /// Every row in the order the player sees: [`Self::All`], then by label.
    pub const ROWS: &'static [Self] = &ROWS;

    /// Systems offered in pickers and settings, in the order of [`Self::ROWS`].
    pub const CATALOG: &'static [Self] = &CATALOG;

    #[must_use]
    pub const fn info(self) -> &'static SystemDecl {
        SYSTEM_DECLS[self as usize]
    }

    /// Maker group prefix from the library label (for example `"Sega"`).
    #[must_use]
    pub fn maker(self) -> &'static str {
        self.info()
            .label
            .split_once(" - ")
            .map_or("", |(vendor, _)| vendor)
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ROWS.iter().copied().find(|row| row.info().key == key)
    }

    /// Name of the row's files in the public game database: its own, else the
    /// key of its family. A row with neither has no files there.
    #[must_use]
    pub fn database(self) -> Option<&'static str> {
        let own = self.info().database;
        if own.is_empty() {
            self.family().map(Family::key)
        } else {
            Some(own)
        }
    }

    /// The family whose own games stand in this row. The rows of
    /// `src/listed/` and [`Self::All`] have none.
    #[must_use]
    pub fn family(self) -> Option<Family> {
        let mut families = Family::ALL.iter().copied();
        families.find(|family| family.system() == self)
    }
}

impl Family {
    /// Every family, by file name. No list that a player sees has this order.
    pub const ALL: &'static [Self] = FAMILIES;

    const fn decl(self) -> &'static FamilyDecl {
        FAMILY_DECLS[self as usize]
    }

    /// See [`FamilyDecl::key`].
    #[must_use]
    pub const fn key(self) -> &'static str {
        self.decl().key
    }

    /// See [`FamilyDecl::label`].
    #[must_use]
    pub const fn label(self) -> &'static str {
        self.decl().label
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|family| family.key() == key)
    }

    /// Name of the family's files in the public game database.
    /// See [`SystemDecl::database`].
    #[must_use]
    pub const fn database(self) -> &'static str {
        let own = self.system().info().database;
        if own.is_empty() { self.key() } else { own }
    }

    /// The library row of the family's own games.
    #[must_use]
    pub const fn system(self) -> System {
        FAMILY_SYSTEMS[self as usize]
    }

    /// See [`FamilyDecl::frame_cut`].
    #[must_use]
    pub const fn frame_cut(self) -> u8 {
        self.decl().frame_cut
    }

    /// See [`FamilyDecl::single_file`].
    #[must_use]
    pub const fn single_file(self) -> bool {
        self.decl().single_file
    }

    /// See [`FamilyDecl::claims`].
    #[must_use]
    pub const fn claims(self) -> &'static Claims {
        &self.decl().claims
    }

    /// Either `HuCard` row: one native family, one session.
    #[must_use]
    pub const fn is_pc_engine(self) -> bool {
        matches!(self, Self::PcEngine | Self::SuperGrafx)
    }

    /// Either NES / Famicom or Famicom Disk System row (ADR-0029 §1.3).
    #[must_use]
    pub const fn is_nes_family(self) -> bool {
        matches!(self, Self::Nes | Self::Fds)
    }

    /// Either Pocket row: one native family, one session.
    #[must_use]
    pub const fn is_pocket(self) -> bool {
        matches!(self, Self::NeoGeoPocket | Self::NeoGeoPocketColor)
    }

    /// Neo Geo AES / MVS cartridge family.
    #[must_use]
    pub const fn is_neogeo(self) -> bool {
        matches!(self, Self::NeoGeo)
    }

    /// Either Game Boy row: one native family, one session (ADR-0025 §7).
    #[must_use]
    pub const fn is_game_boy(self) -> bool {
        matches!(self, Self::GameBoy | Self::GameBoyColor)
    }
}

#[cfg(test)]
mod tests;
