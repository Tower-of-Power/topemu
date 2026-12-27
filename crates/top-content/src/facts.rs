// SPDX-License-Identifier: MPL-2.0
//! Hardware facts about one medium, looked up before power-on (ADR-0077).
//!
//! A reviewed table and a player's file use the same format. Each field
//! keeps its own evidence after resolution. Absence means unknown, even for
//! a boolean. Neither the files nor their provenance enter an identity.
//! Regional names stay in the published games database (ADR-0066 §2.14).

use std::collections::BTreeMap;
use std::io::{self, Read};

use serde::Deserialize;

mod coleco;
mod n64;
mod odyssey2;
mod psx;
mod tvboy;

pub use coleco::{COLECO_REVIEWED, ColecoController, ColecoFacts};
pub use n64::{Accessory, Expansion, N64Facts, N64Hardware};
pub use odyssey2::{
    ODYSSEY2_REVIEWED, Odyssey2Facts, Odyssey2Region, Odyssey2Release, VideopacPlus,
};
pub use psx::{DiscMembership, Pad, PsxFacts};

/// Evidence levels from the clean-room policy. Omit an unknown field.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Confidence {
    HwMeasured,
    Official,
    Consensus,
    SingleSource,
}

/// Where one resolved field came from. A user file cannot claim to be
/// reviewed, regardless of its confidence or source text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin<'a> {
    Reviewed {
        source: &'a str,
        confidence: Confidence,
    },
    User {
        source: &'a str,
        confidence: Confidence,
    },
    HomebrewHeader,
    BootCode,
    /// The family's PCB table, with its pinned software list revision.
    Pcb(&'static str),
}

/// The winning value and the evidence for that value alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fact<'a, T> {
    pub value: T,
    pub origin: Origin<'a>,
}

impl<'a> Origin<'a> {
    fn fact<T>(self, value: T) -> Fact<'a, T> {
        Fact {
            value,
            origin: self,
        }
    }
}

/// Two independently checked files. Either may be empty.
#[derive(Debug, Default)]
pub struct Catalogue {
    pub reviewed: Table,
    pub user: Table,
}

/// An indexed version 1 file. The section fixes the system and hash scheme.
#[derive(Debug, Default)]
pub struct Table {
    coleco: BTreeMap<[u8; 20], Row<coleco::Fields>>,
    n64: BTreeMap<[u8; 20], Row<n64::Fields>>,
    odyssey2: BTreeMap<[u8; 20], Row<odyssey2::Fields>>,
    psx: BTreeMap<[u8; 20], Row<psx::Fields>>,
    tvboy: BTreeMap<[u8; 20], Row<tvboy::Fields>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    #[serde(default)]
    coleco: Vec<Row<coleco::Fields>>,
    #[serde(default)]
    n64: Vec<Row<n64::Fields>>,
    #[serde(default)]
    odyssey2: Vec<Row<odyssey2::Fields>>,
    #[serde(default)]
    psx: Vec<Row<psx::Fields>>,
    #[serde(default)]
    tvboy: Vec<Row<tvboy::Fields>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row<T> {
    hash: String,
    source: String,
    confidence: Confidence,
    facts: T,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

impl Table {
    /// Read one complete TOML file, bounded to 4 MiB. No partial table is
    /// returned on a bad override.
    ///
    /// # Errors
    /// Reports I/O errors, unsupported versions, malformed or empty rows,
    /// duplicate hashes in a section and unknown fields or values.
    pub fn load(reader: impl Read) -> io::Result<Self> {
        const LIMIT: u64 = 4 * 1024 * 1024;
        let mut bytes = Vec::new();
        reader.take(LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid("content facts exceed 4 MiB"));
        }
        let text = std::str::from_utf8(&bytes).map_err(|error| invalid(error.to_string()))?;
        let file: File = toml::from_str(text).map_err(|error| invalid(error.to_string()))?;
        if file.version != 1 {
            return Err(invalid("unsupported content facts version"));
        }
        Ok(Self {
            coleco: index("coleco", file.coleco, coleco::Fields::validate)?,
            n64: index("n64", file.n64, n64::Fields::validate)?,
            odyssey2: index("odyssey2", file.odyssey2, odyssey2::Fields::validate)?,
            psx: index("psx", file.psx, psx::Fields::validate)?,
            tvboy: index("tvboy", file.tvboy, |_| Ok(()))?,
        })
    }
}

fn index<T>(
    section: &str,
    rows: Vec<Row<T>>,
    validate: fn(&T) -> Result<(), &'static str>,
) -> io::Result<BTreeMap<[u8; 20], Row<T>>> {
    let mut table = BTreeMap::new();
    for (i, row) in rows.into_iter().enumerate() {
        let error = |why: &str| invalid(format!("{section} row {}: {why}", i + 1));
        if row.source.trim().is_empty() {
            return Err(error("missing source"));
        }
        validate(&row.facts).map_err(error)?;
        if row.hash.len() != 40 || !row.hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(error("expected a 40-digit SHA-1"));
        }
        let mut hash = [0; 20];
        for (at, byte) in hash.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&row.hash[2 * at..2 * at + 2], 16)
                .map_err(|_| error("invalid hash"))?;
        }
        if table.insert(hash, row).is_some() {
            return Err(error("duplicate hash"));
        }
    }
    Ok(table)
}

/// Resolve one field at a time. Evidence already supplied by the family
/// takes precedence over a reviewed file. Only an explicit override wins
/// over both.
struct Rows<'a, T> {
    user: Option<&'a Row<T>>,
    reviewed: Option<&'a Row<T>>,
}

impl<'a, T> Rows<'a, T> {
    fn field<V>(
        &self,
        get: impl Fn(&'a T) -> Option<V>,
        family: Option<Fact<'a, V>>,
    ) -> Option<Fact<'a, V>> {
        if let Some(row) = self.user
            && let Some(value) = get(&row.facts)
        {
            return Some(
                Origin::User {
                    source: &row.source,
                    confidence: row.confidence,
                }
                .fact(value),
            );
        }
        family.or_else(|| {
            let row = self.reviewed?;
            Some(
                Origin::Reviewed {
                    source: &row.source,
                    confidence: row.confidence,
                }
                .fact(get(&row.facts)?),
            )
        })
    }
}
