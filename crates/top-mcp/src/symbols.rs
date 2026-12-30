// SPDX-License-Identifier: MPL-2.0
//! Session-local import and inspection of names at a stopped cut (ADR-0086).

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use std::{borrow::Cow, collections::BTreeMap, io::Read, path::Path, sync::Arc};
use top_host_api::evidence::{
    ContinuitySegment, InstructionMapping, LocationScope, OccurrenceId, PhysicalSpan, ProducerId,
    StoreId,
};
use top_probe::symbols::{ProgramFormat, QualifiedSymbols, SymbolFormat, sh2::Sh2Elf};

use crate::{
    Result, Server, ToolError,
    args::{Args, Kind, Param},
    catalog,
    inspect::write_file,
    neo_symbols,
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
    "Mapping with producer, store, logical_start, physical_start, physical_end (exclusive), segment and ordinal. Neo Geo also accepts BANK:ADDR, P:OFFSET, M1:OFFSET, BIOS:OFFSET, SM1:OFFSET, WORK:OFFSET, CART:OFFSET, PVC:OFFSET, PRG:OFFSET or Z80RAM:OFFSET. Requires cpu. MD MLB also accepts just {store} without cpu.",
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

#[derive(Clone, Default)]
pub(crate) struct Table {
    pub names: QualifiedSymbols,
    pub revision: u64,
    // A selector can change without moving a byte on a mirrored cartridge.
    pub windows: BTreeMap<LocationScope, InstructionMapping>,
}

impl Table {
    pub fn accepts(&self, mapping: &InstructionMapping) -> bool {
        self.windows.get(&mapping.scope) == Some(mapping)
    }
}

pub(crate) struct Binding {
    pub scope: LocationScope,
    pub mapping: Option<InstructionMapping>,
    cpu: String,
    mask: u64,
}

struct Claim {
    producer: ProducerId,
    first: u64,
    span: PhysicalSpan,
    occurrence: OccurrenceId,
}

impl Claim {
    fn matches(&self, scope: LocationScope) -> bool {
        self.producer == scope.plane().producer
            && self.first == scope.logical().start
            && self.span.store == scope.plane().store
            && self.span.start == scope.physical_start()
            && self.span.end == physical_end(scope)
            && self.occurrence == scope.occurrence()
    }
}

fn claim(args: &Args) -> Result<Claim> {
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
    Ok(Claim {
        producer,
        first,
        span,
        occurrence,
    })
}

/// Check both the dictionary and the actual window at this cut.
pub(crate) fn checked_scope(session: &mut Session, args: &Args) -> Result<Binding> {
    let want = args
        .text("cpu")
        .ok_or_else(|| ToolError::new("A scope requires an explicit CPU."))?
        .to_owned();
    let spec = args.text("scope").map(str::to_owned);
    let request = spec.is_none().then(|| claim(args)).transpose()?;
    let selected = crate::ngcd::selection(args)?;
    let mlb = args.text("space").map(str::to_owned);
    session.probe(move |probe| {
        let cpu = catalog::find_cpu(probe, Some(&want))?;
        if probe.neogeo_ext().is_some() || probe.ngcd_ext().is_some() {
            let occurrence = if probe.ngcd_ext().is_some() {
                Some(
                    selected
                        .or_else(|| request.as_ref().map(|r| r.occurrence))
                        .ok_or_else(|| {
                            ToolError::new("CD symbol scopes require segment and generation.")
                        })?,
                )
            } else {
                selected
            };
            let windows = neo_symbols::Windows::read(probe, occurrence)?;
            let mapping = if let Some(text) = spec {
                windows.resolve(cpu.source, &text)?.0.mapping
            } else {
                windows
                    .rows
                    .iter()
                    .find(|row| {
                        row.mapping.scope.cpu() == Some(cpu.source)
                            && request
                                .as_ref()
                                .is_some_and(|r| r.matches(row.mapping.scope))
                    })
                    .ok_or_else(|| ToolError::new("Unknown or stale Neo Geo mapping."))?
                    .mapping
            };
            return Ok(Binding {
                scope: mapping.scope,
                mapping: Some(mapping),
                cpu: cpu.id,
                mask: cpu.mask,
            });
        }
        if selected.is_some() {
            return Err(ToolError::new("Generation selectors require Neo Geo CD."));
        }
        if let Some(md) = probe.md_ext() {
            let claim = request.ok_or_else(|| ToolError::new("Expected an MD mapping object."))?;
            return checked_md_scope(md, cpu, &claim, mlb.as_deref());
        }
        let Claim {
            producer,
            first,
            span,
            occurrence,
        } = request.ok_or_else(|| ToolError::new("Expected a mapping object in scope."))?;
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
        Ok(Binding {
            scope,
            cpu: cpu.id,
            mask: cpu.mask,
            mapping: None,
        })
    })
}

fn checked_md_scope(
    md: &dyn top_host_api::MdProbeExt,
    cpu: catalog::Cpu,
    claim: &Claim,
    mlb: Option<&str>,
) -> Result<Binding> {
    let pc = u32::try_from(claim.first).map_err(|_| ToolError::new("Invalid address."))?;
    let scope = md.md_symbol_scope(cpu.source, pc)?;
    if !claim.matches(scope)
        || scope.cpu() != Some(cpu.source)
        || scope.space() != cpu.space
        || scope.logical().end - 1 > cpu.mask
    {
        return Err(ToolError::new(
            "The MD mapping is stale or belongs to another CPU.",
        ));
    }
    if let Some(space) = mlb {
        check_mapped_mlb(md, scope.plane().store, space)?;
    }
    Ok(Binding {
        scope,
        cpu: cpu.id,
        mask: cpu.mask,
        mapping: None,
    })
}

fn label_key(md: &dyn top_host_api::MdProbeExt, store: StoreId) -> Result<StoreId> {
    md.md_label_key(store)
        .ok_or_else(|| ToolError::new("Invalid physical store for this MD board."))
}

fn check_mapped_mlb(md: &dyn top_host_api::MdProbeExt, store: StoreId, space: &str) -> Result<()> {
    // The verified CPU window already binds logical addresses to this store.
    if top_probe::mlb::space_name(space).is_some_and(top_probe::mlb::is_bus) {
        return Ok(());
    }
    top_probe::mlb::md::check(label_key(md, store)?, space).map_err(ToolError)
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
    if args.has("segment") || args.has("generation") {
        return Err(ToolError::new("Generation selectors require Neo Geo CD."));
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

fn physical_end(scope: LocationScope) -> u64 {
    let range = scope.logical();
    scope.physical_start() + (range.end - range.start) * u64::from(scope.unit().get())
}

pub(crate) fn discover(server: &mut Server, args: &Args) -> Result<Output> {
    let session = server.session()?;
    let want = args.text("cpu").map(str::to_owned);
    let address = args
        .address("address")
        .ok_or_else(|| ToolError::new("Missing address."))?;
    let annotations = args.flag("md_annotations", false);
    let (cpu, pc, scope, flat, builtin) = session.probe(move |probe| {
        let cpu = catalog::find_cpu(probe, want.as_deref())?;
        let pc = u32::try_from(catalog::resolve(probe, cpu.space, &address)?)
            .map_err(|_| ToolError::new("Invalid address."))?;
        let md = probe
            .md_ext()
            .ok_or_else(|| ToolError::new("Expected an MD session."))?;
        let scope = md.md_symbol_scope(cpu.source, pc)?;
        let builtin = if annotations {
            crate::md_annotations::board(probe)?
                .name(crate::md_annotations::processor(cpu.source)?, pc)
        } else {
            None
        };
        let flat = probe
            .symbol_at(cpu.source, pc, None)
            .and_then(|(name, off)| (off == 0).then_some(name));
        Ok((cpu.id, pc, scope, flat, builtin))
    })?;
    let source = session
        .symbols
        .names
        .source_lines(scope)
        .and_then(|lines| lines.line_for(pc))
        .map(|(file, line)| json!({"file": file, "line": line}));
    let mut result = json!({"cpu":cpu, "unit":scope.unit().get(),"scope":{
        "producer":scope.plane().producer.0, "store":scope.plane().store.0,
        "logical_start":scope.logical().start,"physical_start":scope.physical_start(),
        "physical_end":physical_end(scope),"segment":scope.occurrence().segment.0,
        "ordinal":scope.occurrence().ordinal
    }});
    if annotations {
        result["annotations"] = crate::md_annotations::annotations(
            &session.symbols.names,
            &[crate::md_annotations::Reference {
                site: "memory",
                address: pc,
                scope: Some(scope),
                flat,
                builtin,
            }],
        );
        if let Some(source) = source {
            result["source"] = source;
        }
    }
    Ok(result.into())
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
    let Binding {
        scope,
        cpu,
        mapping,
        ..
    } = checked_scope(session, args)?;
    if mapping.is_some_and(|m| !session.symbols.accepts(&m)) {
        return Err(ToolError::new("No symbols for this selector."));
    }
    let document = session
        .symbols
        .names
        .export_json_with_bank(scope, mapping.and_then(|m| m.bank))
        .map_err(ToolError)?;
    let mut value = json!({
        "format": "json", "omitted": session.symbols.names.mlb_only_rows(scope),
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
    let Binding {
        scope,
        cpu,
        mapping,
        ..
    } = checked_scope(session, args)?;
    if mapping.is_some_and(|m| !session.symbols.accepts(&m)) {
        return Err(ToolError::new("No symbols for this selector."));
    }
    let result = session
        .symbols
        .names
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
    Program(ProgramFormat),
    Json,
    Mlb,
}

/// The bytes of a whole-program symbol file. A binary one arrives as base64,
/// and encoders may wrap its lines.
fn contents(format: ProgramFormat, input: &str) -> Result<Cow<'_, [u8]>> {
    if format != ProgramFormat::ConvSymDeb2 {
        return Ok(input.as_bytes().into());
    }
    let digits = || input.bytes().filter(|byte| !byte.is_ascii_whitespace());
    // Refuse before the copy. `load_program` checks the exact size.
    if digits().count() > QualifiedSymbols::MAX_PROGRAM_BYTES.div_ceil(3) * 4 {
        return Err(ToolError::new("symbol input exceeds 64 MiB"));
    }
    STANDARD
        .decode(digits().collect::<Vec<u8>>())
        .map(Cow::Owned)
        .map_err(|error| ToolError(format!("Expected base64 input: {error}")))
}

/// The bytes of an ELF, from a local file or base64 text.
fn elf_bytes(args: &Args) -> Result<Vec<u8>> {
    use top_probe::symbols::sh2::MAX_ELF_BYTES;
    let too_large = || ToolError::new("The ELF exceeds 16 MiB.");
    match (args.text("path"), args.text("input")) {
        (Some(path), None) => {
            // Opening a pipe could wait forever.
            if !std::fs::metadata(path)?.is_file() {
                return Err(ToolError::new("The ELF path is not a regular file."));
            }
            let mut bytes = Vec::new();
            std::fs::File::open(path)?
                .take(MAX_ELF_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > MAX_ELF_BYTES {
                return Err(too_large());
            }
            Ok(bytes)
        }
        (None, Some(text)) => {
            // Encoders wrap lines at 76 or 64 characters.
            let text: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
            if text.len() > MAX_ELF_BYTES.div_ceil(3) * 4 {
                return Err(too_large());
            }
            STANDARD
                .decode(text)
                .map_err(|_| ToolError::new("Format elf takes base64 input."))
        }
        _ => Err(ToolError::new(
            "Format elf takes either a local path or base64 input.",
        )),
    }
}

/// Bind one linked file to every window of the CPU that shows its storage, or
/// only to the window in `scope`.
fn load_elf(server: &mut Server, args: &Args) -> Result<Output> {
    if crate::ngcd::selection(args)?.is_some() {
        return Err(ToolError::new("Generation selectors require Neo Geo CD."));
    }
    let want = args
        .text("cpu")
        .ok_or_else(|| ToolError::new("Format elf requires an explicit CPU."))?
        .to_owned();
    let name = args
        .text("path")
        .and_then(|path| Path::new(path).file_name()?.to_str());
    let origin = args.text("origin").or(name).unwrap_or("inline");
    let session = server.session()?;
    let elf = Sh2Elf::parse(&elf_bytes(args)?).map_err(ToolError)?;
    let only = if args.has("scope") {
        Some(checked_scope(session, args)?.scope)
    } else {
        None
    };
    let (cpu, elf, windows) = session.probe(move |probe| {
        let cpu = catalog::find_cpu(probe, Some(&want))?;
        let sh2 = matches!(cpu.source, top_session::SH_MASTER | top_session::SH_SLAVE);
        let md = probe
            .md_ext()
            .filter(|_| sh2)
            .ok_or_else(|| ToolError::new("Format elf requires an SH-2 of a 32X session."))?;
        let windows = elf
            .windows(only, |pc| {
                md.md_symbol_scope(cpu.source, pc)
                    .ok()
                    .filter(|scope| scope.logical().end - 1 <= cpu.mask)
            })
            .map_err(ToolError)?;
        Ok((cpu.id, elf, windows))
    })?;
    let table = Arc::make_mut(&mut session.symbols);
    let result = table
        .names
        .load_elf(&windows, origin, &elf)
        .map_err(ToolError)?;
    table.revision = table.revision.wrapping_add(1);
    Ok(json!({
        "loaded": result.loaded, "skipped": result.skipped, "windows": result.windows,
        "source_rows": result.source_rows, "warnings": elf.warnings(),
        "cpu": cpu, "scope": args.any("scope"),
    })
    .into())
}

pub(crate) fn load(server: &mut Server, args: &Args) -> Result<Output> {
    if args.has("path") && args.text("format") != Some("elf") {
        return Err(ToolError::new("Only format elf takes a path."));
    }
    let format = match args.text("format") {
        Some("map") => Import::Rows(SymbolFormat::Map),
        Some("nm") => Import::Rows(SymbolFormat::Nm),
        Some("ld") => Import::Rows(SymbolFormat::Ld),
        Some("as_lst") => Import::Program(ProgramFormat::AsListing),
        Some("convsym_log") => Import::Program(ProgramFormat::ConvSymLog),
        Some("convsym_deb2") => Import::Program(ProgramFormat::ConvSymDeb2),
        Some("json") => Import::Json,
        Some("mlb") => Import::Mlb,
        Some("elf") if !args.has("space") => return load_elf(server, args),
        Some("elf") => return Err(ToolError::new("Only format mlb takes a space.")),
        _ => {
            return Err(ToolError::new(
                "Expected format map, nm, ld, as_lst, convsym_log, convsym_deb2, mlb, json or elf.",
            ));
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
    let Binding {
        scope,
        cpu,
        mapping,
        mask,
    } = checked_scope(session, args)?;
    let table = Arc::make_mut(&mut session.symbols);
    let mut skipped = None;
    let rows = match format {
        Import::Rows(mut format) => {
            if let (SymbolFormat::Map, Some(window)) = (format, mapping) {
                let store =
                    neo_symbols::store(&window).ok_or_else(|| ToolError::new("Unknown CPU."))?;
                format = SymbolFormat::NeoMap {
                    store,
                    bank: window.bank,
                };
            }
            table.names.load(scope, format, origin, input)
        }
        Import::Program(format) => table
            .names
            .load_program(scope, format, mask, origin, &contents(format, input)?)
            .map(|result| {
                skipped = Some(result.skipped);
                result.loaded
            }),
        Import::Json => table
            .names
            .load_json_with_bank(scope, mapping.and_then(|m| m.bank), input),
        Import::Mlb => table
            .names
            .load_mlb(scope, mlb_space(args)?, origin, input)
            .map(|result| {
                skipped = Some(result.skipped);
                result.loaded
            }),
    }
    .map_err(ToolError)?;
    table.revision = table.revision.wrapping_add(1);
    if let Some(window) = mapping {
        table.windows.insert(scope, window);
    }
    let mut value = json!({"loaded": rows, "cpu": cpu, "scope": args.any("scope")});
    if let Some(count) = skipped {
        value["skipped"] = count.into();
    }
    Ok(value.into())
}
