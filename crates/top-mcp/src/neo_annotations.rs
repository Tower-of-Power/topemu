// SPDX-License-Identifier: MPL-2.0
//! Opt-in display metadata for Neo Geo logical and physical listings.

use std::{collections::BTreeMap, fmt::Write};

use serde_json::{Value, json};
use top_host_api::{ListingLine, Probe, SourceId, evidence::LocationScope};
use top_probe::{
    listing::{Cpu, ListingRow},
    neogeo::{Bases, Board, Name, Reference, Site, references},
    symbols::{LabelKind, Provenance, QualifiedSymbols},
};
use top_session::{NEO_M68K, NEO_Z80};

use crate::{Result, ToolError, args::Args};

pub(crate) fn options(args: &Args) -> Result<Option<Bases>> {
    let base = |key| {
        args.int(key)
            .map(|value| {
                u32::try_from(value).map_err(|_| ToolError::new("Expected a 32-bit base register."))
            })
            .transpose()
    };
    let bases = Bases {
        a5: base("a5")?,
        a6: base("a6")?,
    };
    if args.flag("neo_annotations", bases != Bases::default()) {
        Ok(Some(bases))
    } else if bases != Bases::default() {
        Err(ToolError::new(
            "Base registers require Neo Geo annotations.",
        ))
    } else {
        Ok(None)
    }
}

pub(crate) fn board(probe: &dyn Probe) -> Result<Board> {
    if probe.ngcd_ext().is_some() {
        return Ok(Board::Cd);
    }
    let cart = probe
        .neogeo_ext()
        .ok_or_else(|| ToolError::new("Annotations require a Neo Geo session."))?;
    Ok(if cart.neogeo_system_view()?.is_mvs {
        Board::Mvs
    } else {
        Board::Aes
    })
}

pub(crate) type RowReferences = Vec<(Reference, Option<String>)>;

/// Resolve flat sidecars in the same probe operation as the instruction
/// bytes. Scoped callers supply only their qualified names after the cut.
pub(crate) fn live(
    probe: &dyn Probe,
    source: SourceId,
    lines: &[ListingLine],
    bases: Bases,
    scoped: bool,
) -> Result<Vec<RowReferences>> {
    let board = board(probe)?;
    let cpu = match source {
        NEO_M68K => Cpu::M68k,
        NEO_Z80 if bases == Bases::default() => Cpu::Z80,
        _ => {
            return Err(ToolError::new(
                "Select the Neo Geo 68000 for base registers.",
            ));
        }
    };
    Ok(lines
        .iter()
        .map(|line| {
            references(board, cpu, Some(line.pc), &line.bytes, bases)
                .into_iter()
                .map(|reference| {
                    let name = if scoped || reference.site == Site::Port {
                        None
                    } else {
                        probe
                            .symbol_at(source, reference.address, None)
                            .and_then(|(name, offset)| (offset == 0).then_some(name))
                    };
                    (reference, name)
                })
                .collect()
        })
        .collect())
}

pub(crate) fn json_rows(
    refs: &[(Reference, Option<String>)],
    scope_at: impl Fn(u64) -> Option<LocationScope>,
    symbols: &QualifiedSymbols,
) -> Value {
    Value::Array(
        refs.iter()
            .filter_map(|(reference, flat)| {
                let scope = scope_at(u64::from(reference.address));
                let scoped = scope
                    .and_then(|window| window.at(u64::from(reference.address)))
                    .and_then(|at| symbols.aliases(at).first())
                    .filter(|label| {
                        matches!(label.kind, LabelKind::ScopedUser | LabelKind::FlatUser)
                    });
                let name = reference.resolve(|_| match scope {
                    Some(_) => scoped.map(|label| label.name.to_string()),
                    None => flat.clone(),
                })?;
                let site = match reference.site {
                    Site::Instruction => "instruction",
                    Site::Memory => "memory",
                    Site::Port => "port",
                };
                let mut row = json!({"site": site, "address": reference.address});
                match name {
                    Name::Builtin(name) => {
                        row["name"] = name.into();
                        row["origin"] = "builtin".into();
                    }
                    Name::User(name) => {
                        row["name"] = name.into();
                        row["origin"] = "user".into();
                        if let Some(label) = scoped {
                            let provenance = match label.provenance {
                                Provenance::Observed => "observed",
                                Provenance::Inferred => "inferred",
                                Provenance::User => "user",
                                Provenance::Unknown => "unknown",
                            };
                            row["symbol_provenance"] = provenance.into();
                        }
                    }
                    Name::Unnamed => {}
                }
                if let Some(reg) = reference.base {
                    row["base"] = format!("A{reg}").into();
                    row["resolution"] = "inferred".into();
                }
                Some(row)
            })
            .collect(),
    )
}

/// Freeze the display name at each logical 68000 address. A caller may
/// supply a different base on each export. Walking backwards by the nearest
/// label's delta visits each distinct name once, including address zero.
pub(crate) fn names(probe: &dyn Probe) -> BTreeMap<u32, String> {
    let mut names = BTreeMap::new();
    let mut end = Cpu::M68k.mask();
    while let Some((name, delta)) = probe.symbol_at(NEO_M68K, end, None) {
        let Some(address) = end.checked_sub(delta) else {
            break;
        };
        names.insert(address, name);
        let Some(previous) = address.checked_sub(1) else {
            break;
        };
        end = previous;
    }
    names
}

pub(crate) fn comment(
    out: &mut String,
    row: &ListingRow<'_>,
    board: Board,
    bases: Bases,
    symbols: &BTreeMap<u32, String>,
) {
    for reference in references(board, row.cpu, None, row.bytes, bases) {
        let Some(name) = reference.resolve(|address| symbols.get(&address).cloned()) else {
            continue;
        };
        out.push_str(" ; ");
        if let Some(reg) = reference.base {
            let _ = write!(out, "inferred A{reg} ");
        }
        if reference.site == Site::Port {
            let _ = write!(out, "port ${:02X}", reference.address);
        } else {
            let _ = write!(out, "${:06X}", reference.address);
        }
        match name {
            Name::Builtin(label) => {
                let _ = write!(out, " builtin {label}");
            }
            Name::User(label) => {
                let _ = write!(out, " user {}", label.escape_debug());
            }
            Name::Unnamed => {}
        }
    }
}
