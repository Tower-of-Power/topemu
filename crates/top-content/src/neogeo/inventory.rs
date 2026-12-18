// SPDX-License-Identifier: MPL-2.0
//! Neo Geo catalogue layer 1 in code: the inventory per source (I-NG-CAT1).
//!
//! This reads `data/neogeo/inventory.tsv`, which `tools/neogeo_catalogue.py`
//! writes from the pinned MAME software list and MAME arcade list. The schema
//! and the data policy are in [`super::catalogue`]. Layer 1 is evidence about
//! media. Nothing in it makes a set runnable. The importer uses it to say that
//! a set is *known but unsupported* when no recipe exists (catalogue quirk 9).
//!
//! # Used in
//!
//! The library scan, to name a set the user holds and the catalogue does not
//! support, and the catalogue tool's `fbneo` stage.
//!
//! # File format
//!
//! Tab-separated text. Lines that are empty or start with `#` are skipped. An
//! empty field is absent.
//!
//! ```text
//! S  source, rev, set, parent, bios_parent, title, year, manufacturer
//! M  name, size, crc32, sha1, region, offset, op, flags
//! ```
//!
//! An `M` line belongs to the last `S` line. `region` is one of `P S M1
//! M1-crypt VA VB C MCU PLD BIOS-P BIOS-M1 BIOS-S BIOS-ZOOM`. `op` is the
//! recipe file's chunk list and is empty for the arcade source, whose list has
//! no load flags. `flags` is `bad-dump` or `no-dump`.
//!
//! # Behaviour and quirks
//!
//! 1. **Bounded and strict.** The parser refuses a text over
//!    [`MAX_INVENTORY_BYTES`], a record before its set, a malformed hash or
//!    number and an unknown flag. A failure names the line.
//! 2. **Two sources may hold the same set.** The software list and the arcade
//!    list both name most sets. [`Inventory::sets`] returns every source's row
//!    in file order, which sorts by source then set.
//! 3. **No decision.** A row has no support level. Support is a recipe field.
//!
//! # Known unknowns
//!
//! None for the format.
//!
//! # References
//!
//! Designed for this project from [`super::catalogue`] and the data policy in
//! `docs/process/CLEAN-ROOM.md`. Confidence: project design.

use super::recipe::{CatalogueError, fail, hex, number, token};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The largest inventory text the parser accepts (32 MiB).
pub const MAX_INVENTORY_BYTES: usize = 32 * 1024 * 1024;
const MAX_MEMBERS_PER_SET: usize = 4096;

const BUILTIN_INVENTORY: &str = include_str!("../../data/neogeo/inventory.tsv");

const REGIONS: [&str; 13] = [
    "P",
    "S",
    "M1",
    "M1-crypt",
    "VA",
    "VB",
    "C",
    "MCU",
    "PLD",
    "BIOS-P",
    "BIOS-M1",
    "BIOS-S",
    "BIOS-ZOOM",
];

/// One member of a set as one source lists it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberInfo {
    /// File name in the source.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// CRC32, when the source gives one.
    pub crc32: Option<u32>,
    /// SHA-1, when the source gives one.
    pub sha1: Option<[u8; 20]>,
    /// Region name (see the module header).
    pub region: String,
    /// Offset inside the source region.
    pub offset: u64,
    /// The recipe-file chunk list, empty when the source has no load flags.
    pub op: String,
    /// The source flags the member as a bad dump.
    pub bad_dump: bool,
    /// The source has no dump of the member.
    pub no_dump: bool,
}

/// One set in one source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SetInfo {
    /// `mame-softlist` or `mame-arcade`.
    pub source: String,
    /// The pinned revision of the source.
    pub rev: String,
    /// Set name.
    pub set: String,
    /// Parent set name.
    pub parent: Option<String>,
    /// BIOS set name.
    pub bios_parent: Option<String>,
    /// Display title.
    pub title: String,
    /// Release year as the source gives it.
    pub year: String,
    /// Manufacturer as the source gives it.
    pub manufacturer: String,
    /// Members in file order.
    pub members: Vec<MemberInfo>,
}

/// Layer 1.
#[derive(Clone, Debug)]
pub struct Inventory {
    sets: Vec<SetInfo>,
    by_name: BTreeMap<String, Vec<usize>>,
}

/// The inventory that ships with the crate.
///
/// # Errors
/// The [`CatalogueError`] of the embedded text. A test keeps it from happening.
pub fn builtin() -> Result<&'static Inventory, &'static CatalogueError> {
    static CELL: OnceLock<Result<Inventory, CatalogueError>> = OnceLock::new();
    CELL.get_or_init(|| Inventory::parse(BUILTIN_INVENTORY))
        .as_ref()
}

fn optional(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

impl Inventory {
    /// Parse inventory text.
    ///
    /// # Errors
    /// A [`CatalogueError`] naming the first bad line.
    pub fn parse(text: &str) -> Result<Self, CatalogueError> {
        if text.len() > MAX_INVENTORY_BYTES {
            return fail(0, "text is larger than the inventory limit");
        }
        let mut sets: Vec<SetInfo> = Vec::new();
        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            if raw.is_empty() || raw.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = raw.split('\t').collect();
            match fields[0] {
                "S" => sets.push(parse_set(&fields, line)?),
                "M" => {
                    let Some(set) = sets.last_mut() else {
                        return fail(line, "a member line comes before any set");
                    };
                    if set.members.len() >= MAX_MEMBERS_PER_SET {
                        return fail(line, "more members than the set limit");
                    }
                    set.members.push(parse_member(&fields, line)?);
                }
                other => return fail(line, format!("unknown record {other:?}")),
            }
        }
        let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, set) in sets.iter().enumerate() {
            by_name.entry(set.set.clone()).or_default().push(index);
        }
        Ok(Self { sets, by_name })
    }

    /// Every row, in file order.
    #[must_use]
    pub fn sets(&self) -> &[SetInfo] {
        &self.sets
    }

    /// The rows for a set name, one per source, compared bytewise after ASCII lowercase.
    pub fn named(&self, set: &str) -> impl Iterator<Item = &SetInfo> {
        self.by_name
            .get(&set.to_ascii_lowercase())
            .into_iter()
            .flatten()
            .map(|&index| &self.sets[index])
    }

    /// Whether any source lists a set of this name.
    #[must_use]
    pub fn knows(&self, set: &str) -> bool {
        self.by_name.contains_key(&set.to_ascii_lowercase())
    }
}

fn parse_set(fields: &[&str], line: usize) -> Result<SetInfo, CatalogueError> {
    if fields.len() != 9 {
        return fail(line, "a set line has 8 fields");
    }
    if !matches!(fields[1], "mame-softlist" | "mame-arcade") {
        return fail(line, "unknown source");
    }
    hex::<20>(fields[2], line, "revision")?;
    if !token(fields[3]) {
        return fail(line, "set name is not a token");
    }
    Ok(SetInfo {
        source: fields[1].to_owned(),
        rev: fields[2].to_owned(),
        set: fields[3].to_owned(),
        parent: optional(fields[4]),
        bios_parent: optional(fields[5]),
        title: fields[6].to_owned(),
        year: fields[7].to_owned(),
        manufacturer: fields[8].to_owned(),
        members: Vec::new(),
    })
}

fn parse_member(fields: &[&str], line: usize) -> Result<MemberInfo, CatalogueError> {
    if fields.len() != 9 {
        return fail(line, "a member line has 8 fields");
    }
    let crc32 = if fields[3].is_empty() {
        None
    } else {
        Some(u32::from_be_bytes(hex::<4>(fields[3], line, "crc32")?))
    };
    let sha1 = if fields[4].is_empty() {
        None
    } else {
        Some(hex::<20>(fields[4], line, "sha1")?)
    };
    if !REGIONS.contains(&fields[5]) {
        return fail(line, format!("unknown region {:?}", fields[5]));
    }
    let mut bad_dump = false;
    let mut no_dump = false;
    for flag in fields[8].split(',').filter(|f| !f.is_empty()) {
        match flag {
            "bad-dump" => bad_dump = true,
            "no-dump" => no_dump = true,
            other => return fail(line, format!("unknown flag {other:?}")),
        }
    }
    Ok(MemberInfo {
        name: fields[1].to_owned(),
        size: number(fields[2], line, "size")?,
        crc32,
        sha1,
        region: fields[5].to_owned(),
        offset: number(fields[6], line, "offset")?,
        op: fields[7].to_owned(),
        bad_dump,
        no_dump,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const REV: &str = "7713cf7196a5f412c206117ce2c0d01320e5379f";

    fn sample() -> String {
        format!(
            "# header\nS\tmame-arcade\t{REV}\tgame\t\tneogeo\tA Game\t1990\tSNK\n\
             M\tp1.p1\t8\t0000000a\t{sha}\tP\t0\t\t\n\
             M\tbad.bin\t4\t\t\tC\t0\t\tno-dump\n\
             S\tmame-softlist\t{REV}\tgame\t\t\tA Game\t1990\tSNK\n\
             M\ts1.s1\t4\t0000000b\t{sha}\tS\t0\tCopy:0:4\tbad-dump\n",
            sha = "00".repeat(20)
        )
    }

    #[test]
    fn rows_parse_and_group_by_set_name() {
        let inventory = Inventory::parse(&sample()).unwrap();
        assert_eq!(inventory.sets().len(), 2);
        assert!(inventory.knows("GAME"));
        assert!(!inventory.knows("other"));
        let rows: Vec<&SetInfo> = inventory.named("game").collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].bios_parent.as_deref(), Some("neogeo"));
        assert_eq!(rows[0].members[0].crc32, Some(10));
        assert!(rows[0].members[1].no_dump);
        assert!(rows[1].members[0].bad_dump);
    }

    #[test]
    fn malformed_rows_are_refused_with_the_line() {
        assert_eq!(Inventory::parse("M\tx").unwrap_err().line, 1);
        assert_eq!(Inventory::parse("Z\tx").unwrap_err().line, 1);
        let bad_region = sample().replace("\tP\t0", "\tQ\t0");
        assert_eq!(Inventory::parse(&bad_region).unwrap_err().line, 3);
        let bad_flag = sample().replace("no-dump", "weird");
        assert_eq!(Inventory::parse(&bad_flag).unwrap_err().line, 4);
        let bad_source = sample().replace("mame-arcade", "other");
        assert_eq!(Inventory::parse(&bad_source).unwrap_err().line, 2);
    }

    #[test]
    fn the_shipped_inventory_parses_and_covers_both_sources() {
        let inventory = builtin().expect("the embedded inventory parses");
        let soft = inventory
            .sets()
            .iter()
            .filter(|s| s.source == "mame-softlist")
            .count();
        let arcade = inventory
            .sets()
            .iter()
            .filter(|s| s.source == "mame-arcade")
            .count();
        assert_eq!(soft, 307);
        assert!(arcade > 250);
        assert!(inventory.knows("neogeo"));
    }
}
