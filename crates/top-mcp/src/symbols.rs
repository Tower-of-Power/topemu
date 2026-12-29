// SPDX-License-Identifier: MPL-2.0
//! Session-local import and inspection of names at a stopped cut (ADR-0086).

use serde_json::json;
use top_host_api::evidence::{
    ContinuitySegment, LocationScope, OccurrenceId, PhysicalSpan, ProducerId, StoreId,
};
use top_probe::symbols::SymbolFormat;

use crate::{
    Result, Server, ToolError,
    args::{Args, Kind, Param},
    catalog,
    server::{Output, Session},
};

pub(crate) const SPACE: Param = Param::new(
    "space",
    Kind::Text,
    "Mesen memory type of the mapped store, such as NesPrgRom. Required by format mlb. Types ending in Memory count CPU addresses, others count physical bytes.",
);

pub(crate) const SCOPE: Param = Param::new(
    "scope",
    Kind::Any,
    "Current mapping with producer, store, logical_start, physical_start, physical_end (exclusive), segment and ordinal. Requires cpu.",
);

const FIELDS: &[Param] = &[
    Param::new("producer", Kind::Integer, "CPU producer id.").required(),
    Param::new("store", Kind::Integer, "Physical store id.").required(),
    Param::new("logical_start", Kind::Integer, "First logical address.").required(),
    Param::new("physical_start", Kind::Integer, "First physical byte.").required(),
    Param::new("physical_end", Kind::Integer, "Exclusive physical end.").required(),
    Param::new("segment", Kind::Integer, "Continuity segment.").required(),
    Param::new("ordinal", Kind::Integer, "Installation ordinal.").required(),
];

/// Check the client's claim against both the dictionary and the current
/// mapping. Dictionary membership alone cannot authenticate an occurrence.
pub(crate) fn checked_scope(session: &mut Session, args: &Args) -> Result<(LocationScope, String)> {
    let want = args
        .text("cpu")
        .ok_or_else(|| ToolError::new("A scope requires an explicit CPU."))?
        .to_owned();
    let object = args
        .any("scope")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| ToolError::new("Expected a mapping object in `scope`."))?;
    let fields = Args::check("scope", FIELDS, object)?;
    if object.contains_key("session") {
        return Err(ToolError::new("Unexpected session inside scope."));
    }
    let field = |key| {
        fields
            .int(key)
            .ok_or_else(|| ToolError(format!("Missing {key}.")))
    };
    let id = |key| u16::try_from(field(key)?).map_err(|_| ToolError(format!("Invalid {key} id.")));
    let producer = ProducerId(id("producer")?);
    let first = field("logical_start")?;
    let span = PhysicalSpan {
        store: StoreId(id("store")?),
        start: field("physical_start")?,
        end: field("physical_end")?,
    };
    let occurrence = OccurrenceId {
        segment: ContinuitySegment(field("segment")?),
        ordinal: field("ordinal")?,
    };
    session.probe(move |probe| {
        let cpu = catalog::find_cpu(probe, Some(&want))?;
        let evidence = probe
            .physical_evidence()
            .ok_or_else(|| ToolError::new("This debugger cannot guard a symbol mapping."))?;
        let scope = evidence
            .read()?
            .location_scope(producer, first, span, occurrence)?;
        if scope.cpu() != Some(cpu.source)
            || scope.space() != cpu.space
            || scope.logical().end - 1 > cpu.mask
        {
            return Err(ToolError::new(
                "The mapping does not belong to this CPU and address space.",
            ));
        }
        if evidence.mapped_scope(cpu.source, first)? != scope {
            return Err(ToolError::new("The mapping or image generation is stale."));
        }
        Ok((scope, cpu.id))
    })
}

fn mlb_space(args: &Args) -> Result<&str> {
    args.text("space")
        .ok_or_else(|| ToolError::new("Format mlb requires a space, such as NesPrgRom."))
}

pub(crate) fn export(server: &mut Server, args: &Args) -> Result<Output> {
    if args.text("format") != Some("mlb") {
        return Err(ToolError::new("Expected format mlb."));
    }
    let space = mlb_space(args)?;
    let session = server.session()?;
    let (scope, cpu) = checked_scope(session, args)?;
    let result = session
        .symbols
        .export_mlb(scope, space)
        .map_err(ToolError)?;
    Ok(json!({
        "format": "mlb", "text": result.text, "rows": result.rows,
        "omitted": result.omitted, "cpu": cpu, "scope": args.any("scope"),
    })
    .into())
}

pub(crate) fn load(server: &mut Server, args: &Args) -> Result<Output> {
    let format = match args.text("format") {
        Some("map") => Some(SymbolFormat::Map),
        Some("nm") => Some(SymbolFormat::Nm),
        Some("ld") => Some(SymbolFormat::Ld),
        Some("mlb") => None,
        _ => return Err(ToolError::new("Expected format map, nm, ld or mlb.")),
    };
    if format.is_some() && args.has("space") {
        return Err(ToolError::new("Only format mlb takes a space."));
    }
    let input = args
        .text("input")
        .ok_or_else(|| ToolError::new("Missing symbol input."))?;
    let origin = args.text("origin").unwrap_or("inline");
    let session = server.session()?;
    let (scope, cpu) = checked_scope(session, args)?;
    let Some(format) = format else {
        let result = session
            .symbols
            .load_mlb(scope, mlb_space(args)?, origin, input)
            .map_err(ToolError)?;
        return Ok(json!({
            "loaded": result.loaded, "skipped": result.skipped,
            "cpu": cpu, "scope": args.any("scope"),
        })
        .into());
    };
    let rows = session
        .symbols
        .load(scope, format, origin, input)
        .map_err(ToolError)?;
    Ok(json!({"loaded": rows, "cpu": cpu, "scope": args.any("scope")}).into())
}
