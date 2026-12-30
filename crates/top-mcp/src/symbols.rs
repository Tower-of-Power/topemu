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
    inspect::write_file,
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
    "Current mapping with producer, store, logical_start, physical_start, physical_end (exclusive), segment and ordinal. Requires cpu. MD MLB also accepts just {store} without cpu.",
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
    let mlb = args.text("space").map(str::to_owned);
    session.probe(move |probe| {
        if let Some(md) = probe.md_ext() {
            if let Some(space) = mlb {
                top_probe::mlb::md::check(label_key(md, span.store)?, &space).map_err(ToolError)?;
            }
        }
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

fn label_key(md: &dyn top_host_api::MdProbeExt, store: StoreId) -> Result<StoreId> {
    if md.md_uses_cd_dictionary() {
        return top_probe::mlb::md::mega_cd_key(store)
            .ok_or_else(|| ToolError::new("Invalid standalone Mega CD store."));
    }
    Ok(store)
}

/// A store alone is a physical annotation, never authority to name a CPU
/// address. All other scopes must pass the existing live mapping check.
fn physical_mlb(session: &mut Session, args: &Args, input: Option<&str>) -> Result<Option<Output>> {
    let Some(scope) = args.any("scope").and_then(serde_json::Value::as_object) else {
        return Ok(None);
    };
    if scope.len() != 1 || !scope.contains_key("store") {
        return Ok(None);
    }
    if args.has("cpu") || args.has("origin") {
        return Err(ToolError::new(
            "Physical MD labels take neither cpu nor origin.",
        ));
    }
    let store = StoreId(
        scope["store"]
            .as_u64()
            .and_then(|v| u16::try_from(v).ok())
            .ok_or_else(|| ToolError::new("Invalid physical store id."))?,
    );
    let space = mlb_space(args)?;
    let (store, len) = session.probe(move |probe| {
        let missing = || ToolError::new("MD store unavailable on this machine.");
        let md = probe.md_ext().ok_or_else(missing)?;
        let key = label_key(md, store)?;
        let len = md
            .md_store_len(store)
            .filter(|&n| n != 0)
            .ok_or_else(missing)?;
        Ok((key, len))
    })?;
    let result = if let Some(text) = input {
        let (loaded, skipped) = session
            .md_labels
            .load(store, space, len, text)
            .map_err(ToolError)?;
        json!({"loaded":loaded, "skipped":skipped, "scope":scope})
    } else {
        let (text, rows) = session
            .md_labels
            .export(store, space, len)
            .map_err(ToolError)?;
        json!({"format":"mlb","text":text,"rows":rows,"omitted":0,"scope":scope})
    };
    Ok(Some(result.into()))
}

fn mlb_space(args: &Args) -> Result<&str> {
    args.text("space")
        .ok_or_else(|| ToolError::new("Format mlb requires a space, such as NesPrgRom."))
}

/// Text that `symbols.load` accepts in the same format.
pub(crate) fn export(server: &mut Server, args: &Args) -> Result<Output> {
    match args.text("format") {
        None | Some("json") => export_json(server, args),
        Some("mlb") => export_mlb(server, args),
        Some(_) => Err(ToolError::new("Expected format json or mlb.")),
    }
}

fn export_json(server: &mut Server, args: &Args) -> Result<Output> {
    if args.has("space") {
        return Err(ToolError::new("Only format mlb takes a space."));
    }
    let session = server.session()?;
    let (scope, cpu) = checked_scope(session, args)?;
    let document = session.symbols.export_json(scope).map_err(ToolError)?;
    let mut value = json!({
        "format": "json", "omitted": session.symbols.mlb_only_rows(scope),
        "cpu": cpu, "scope": args.any("scope"),
    });
    if let Some(path) = args.text("path") {
        write_file(path, document.as_bytes())?;
        value["path"] = path.into();
    } else {
        value["document"] = document.into();
    }
    Ok(value.into())
}

fn export_mlb(server: &mut Server, args: &Args) -> Result<Output> {
    if args.has("path") {
        return Err(ToolError::new("Only format json takes a path."));
    }
    let space = mlb_space(args)?;
    let session = server.session()?;
    if let Some(output) = physical_mlb(session, args, None)? {
        return Ok(output);
    }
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

enum Import {
    Rows(SymbolFormat),
    Json,
    Mlb,
}

pub(crate) fn load(server: &mut Server, args: &Args) -> Result<Output> {
    let format = match args.text("format") {
        Some("map") => Import::Rows(SymbolFormat::Map),
        Some("nm") => Import::Rows(SymbolFormat::Nm),
        Some("ld") => Import::Rows(SymbolFormat::Ld),
        Some("json") => Import::Json,
        Some("mlb") => Import::Mlb,
        _ => {
            return Err(ToolError::new("Expected format map, nm, ld, mlb or json."));
        }
    };
    if !matches!(format, Import::Mlb) && args.has("space") {
        return Err(ToolError::new("Only format mlb takes a space."));
    }
    if matches!(format, Import::Json) && args.has("origin") {
        return Err(ToolError::new("Each JSON symbol carries its own origin."));
    }
    let input = args
        .text("input")
        .ok_or_else(|| ToolError::new("Missing symbol input."))?;
    let origin = args.text("origin").unwrap_or("inline");
    let session = server.session()?;
    if matches!(format, Import::Mlb) {
        if let Some(output) = physical_mlb(session, args, Some(input))? {
            return Ok(output);
        }
    }
    let (scope, cpu) = checked_scope(session, args)?;
    let rows = match format {
        Import::Rows(format) => session.symbols.load(scope, format, origin, input),
        Import::Json => session.symbols.load_json(scope, input),
        Import::Mlb => {
            let result = session
                .symbols
                .load_mlb(scope, mlb_space(args)?, origin, input)
                .map_err(ToolError)?;
            return Ok(json!({
                "loaded": result.loaded, "skipped": result.skipped,
                "cpu": cpu, "scope": args.any("scope"),
            })
            .into());
        }
    }
    .map_err(ToolError)?;
    Ok(json!({"loaded": rows, "cpu": cpu, "scope": args.any("scope")}).into())
}
