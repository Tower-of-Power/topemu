// SPDX-License-Identifier: MPL-2.0
//! The debug info file `ld65 --dbgfile` writes (version 2): segments, spans,
//! source lines, scopes and symbols of a ca65/ld65 or cc65 program.

use super::source::MAX_ROWS;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_SYMBOLS: usize = 65_536;

/// A CPU address and optional offset into the linked output file.
pub(crate) type Location = (u16, Option<u32>);

pub(crate) struct Row {
    pub file: String,
    pub line: u32,
    pub location: Location,
    pub len: u32,
}
use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};

pub(crate) fn is_debug_info(text: &str) -> bool {
    text.trim_start().starts_with("version\t")
}

pub(crate) struct Parsed {
    pub symbols: Vec<(String, Location)>,
    pub rows: Vec<Row>,
    /// Symbols whose value is not a 16-bit address.
    pub skipped: usize,
    pub pce_vectors: Option<u32>,
}

/// `key=value` pairs of one record. A quoted value may contain commas.
fn fields(rest: &str) -> Vec<(&str, &str)> {
    let mut pairs = Vec::new();
    let (mut start, mut quoted) = (0, false);
    for (index, byte) in rest.bytes().enumerate() {
        match byte {
            b'"' => quoted = !quoted,
            b',' if !quoted => {
                pairs.extend(rest[start..index].split_once('='));
                start = index + 1;
            }
            _ => {}
        }
    }
    pairs.extend(rest[start..].split_once('='));
    pairs
}

fn get<'a>(pairs: &[(&'a str, &'a str)], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find_map(|&(name, value)| (name == key).then_some(value))
}

/// The optional executable header in the stock Atari 7800 linker config.
pub(crate) fn has_a78_header(input: &str) -> bool {
    input
        .lines()
        .filter_map(|line| line.strip_prefix("seg\t"))
        .any(|record| {
            let pairs = fields(record);
            get(&pairs, "name").and_then(text) == Some("EXEHDR")
                && get_number(&pairs, "ooffs") == Some(0)
                && get_number(&pairs, "size") == Some(128)
        })
}

/// Check that a cartridge import can interpret segment offsets in one file.
pub(crate) fn check_cart_output(input: &str) -> Result<(), String> {
    let mut output = None;
    for (index, record) in input.lines().enumerate() {
        let Some(segment) = record.strip_prefix("seg\t") else {
            continue;
        };
        let pairs = fields(segment);
        let Some(offset) = get(&pairs, "ooffs") else {
            continue;
        };
        let line = index + 1;
        if number_of(offset).is_none() {
            return Err(format!("line {line}: invalid segment output offset"));
        }
        if let Some(name) = get(&pairs, "oname") {
            let name =
                text(name).ok_or_else(|| format!("line {line}: invalid segment output name"))?;
            if output
                .replace(name)
                .is_some_and(|previous| previous != name)
            {
                return Err(format!(
                    "line {line}: debug info describes multiple output files"
                ));
            }
        }
    }
    Ok(())
}

fn number_of(value: &str) -> Option<u32> {
    match value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => value.parse().ok(),
    }
}

fn get_number(pairs: &[(&str, &str)], key: &str) -> Option<u32> {
    number_of(get(pairs, key)?)
}

fn text(value: &str) -> Option<&str> {
    value.strip_prefix('"')?.strip_suffix('"')
}

struct Segment {
    start: u32,
    /// Offset of the segment's first byte in the output file.
    image: Option<u32>,
}

struct Span {
    segment: u32,
    start: u32,
    size: u32,
}

struct Scope {
    name: String,
    parent: Option<u32>,
}

struct Label {
    name: String,
    value: u32,
    segment: Option<u32>,
    scope: Option<u32>,
    parent: Option<u32>,
}

impl Span {
    fn end(&self) -> u32 {
        self.start.saturating_add(self.size)
    }
}

/// Sorted, disjoint C ranges in one segment.
#[derive(Default)]
struct Coverage(Vec<core::ops::Range<u32>>);

impl Coverage {
    fn insert_sorted(&mut self, start: u32, end: u32) {
        if let Some(last) = self.0.last_mut()
            && last.end >= start
        {
            last.end = last.end.max(end);
        } else {
            self.0.push(start..end);
        }
    }

    fn subtract(
        &self,
        span: &Span,
        mut emit: impl FnMut(u32, u32) -> Result<(), String>,
    ) -> Result<(), String> {
        let end = span.end();
        let first = self.0.partition_point(|range| range.end <= span.start);
        let mut start = span.start;
        for range in self.0[first..].iter().take_while(|range| range.start < end) {
            if start < range.start {
                emit(start, range.start)?;
            }
            start = range.end;
        }
        if start < end {
            emit(start, end)?;
        }
        Ok(())
    }
}

/// A source line record.
struct Line {
    file: u32,
    number: u32,
    /// Lines the C compiler passed through (`type=1`) win over the assembly
    /// it generated.
    c_source: bool,
    spans: Vec<u32>,
}

/// Everything the records say.
#[derive(Default)]
struct Info {
    files: BTreeMap<u32, String>,
    segments: BTreeMap<u32, Segment>,
    spans: BTreeMap<u32, Span>,
    scopes: BTreeMap<u32, Scope>,
    labels: BTreeMap<u32, Label>,
    lines: Vec<Line>,
    pce_vectors: Option<u32>,
}

fn read(text_in: &str) -> Result<Info, String> {
    let mut info = Info::default();
    let mut versioned = false;
    for (index, record) in text_in.lines().enumerate() {
        let Some((kind, rest)) = record.split_once('\t') else {
            continue;
        };
        let pairs = fields(rest);
        let result = if kind == "version" {
            versioned = true;
            if get_number(&pairs, "major") == Some(2) {
                Ok(())
            } else {
                Err("unsupported debug info version")
            }
        } else {
            info.record(kind, &pairs)
        };
        result.map_err(|message| format!("line {}: {message}", index + 1))?;
    }
    if versioned {
        Ok(info)
    } else {
        Err("missing debug info version record".to_string())
    }
}

impl Info {
    fn record(&mut self, kind: &str, pairs: &[(&str, &str)]) -> Result<(), &'static str> {
        let id = get_number(pairs, "id");
        match kind {
            "file" => {
                let name = get(pairs, "name").and_then(text);
                let (Some(id), Some(name)) = (id, name) else {
                    return Err("invalid file record");
                };
                self.files.insert(id, name.to_string());
            }
            "seg" => {
                let (Some(id), Some(start)) = (id, get_number(pairs, "start")) else {
                    return Err("invalid segment record");
                };
                if start == 0xfff6 && get(pairs, "name").and_then(text) == Some("VECTORS") {
                    self.pce_vectors = get_number(pairs, "ooffs");
                }
                self.segments.insert(
                    id,
                    Segment {
                        start,
                        image: get_number(pairs, "ooffs"),
                    },
                );
            }
            "span" => {
                let (Some(id), Some(segment), Some(start), Some(size)) = (
                    id,
                    get_number(pairs, "seg"),
                    get_number(pairs, "start"),
                    get_number(pairs, "size"),
                ) else {
                    return Err("invalid span record");
                };
                self.spans.insert(
                    id,
                    Span {
                        segment,
                        start,
                        size,
                    },
                );
            }
            "scope" => {
                let Some(id) = id else {
                    return Err("invalid scope record");
                };
                self.scopes.insert(
                    id,
                    Scope {
                        name: get(pairs, "name").and_then(text).unwrap_or("").to_string(),
                        parent: get_number(pairs, "parent"),
                    },
                );
            }
            "sym" => {
                // Only symbols that have a value are places: labels and
                // assignments. Imports have none.
                let Some(value) = get_number(pairs, "val") else {
                    return Ok(());
                };
                let (Some(id), Some(name)) = (id, get(pairs, "name").and_then(text)) else {
                    return Err("invalid symbol record");
                };
                if self.labels.len() == MAX_SYMBOLS {
                    return Err("too many symbols");
                }
                self.labels.insert(
                    id,
                    Label {
                        name: name.to_string(),
                        value,
                        segment: get_number(pairs, "seg"),
                        scope: get_number(pairs, "scope"),
                        parent: get_number(pairs, "parent"),
                    },
                );
            }
            "line" => {
                let (Some(file), Some(number)) =
                    (get_number(pairs, "file"), get_number(pairs, "line"))
                else {
                    return Err("invalid line record");
                };
                let spans = get(pairs, "span")
                    .map(|list| list.split('+').filter_map(number_of).collect())
                    .unwrap_or_default();
                self.lines.push(Line {
                    file,
                    number,
                    c_source: get_number(pairs, "type") == Some(1),
                    spans,
                });
            }
            _ => {}
        }
        Ok(())
    }

    /// The name of a symbol with its enclosing scopes, `outer::name`.
    fn qualified(&self, label: &Label) -> String {
        let mut chain = Vec::new();
        let mut scope = label.scope;
        for _ in 0..64 {
            let Some(found) = scope.and_then(|id| self.scopes.get(&id)) else {
                break;
            };
            if !found.name.is_empty() {
                chain.push(found.name.as_str());
            }
            scope = found.parent;
        }
        chain.reverse();
        chain.push(&label.name);
        chain.join("::")
    }

    fn symbols(&self) -> (Vec<(String, Location)>, usize) {
        let mut symbols = Vec::with_capacity(self.labels.len());
        let mut skipped = 0;
        for label in self.labels.values() {
            let Ok(address) = u16::try_from(label.value) else {
                skipped += 1;
                continue;
            };
            // A cheap local belongs to the label before it.
            let name = match label.parent.and_then(|id| self.labels.get(&id)) {
                Some(parent) => format!("{}:{}", self.qualified(parent), label.name),
                None => self.qualified(label),
            };
            let image = label
                .segment
                .and_then(|id| self.segments.get(&id))
                .and_then(|segment| {
                    let offset = label.value.checked_sub(segment.start)?;
                    segment.image?.checked_add(offset)
                });
            symbols.push((name, (address, image)));
        }
        (symbols, skipped)
    }

    /// Where the bytes of a span are. A span outside the output file (zero page
    /// and BSS reservations) holds no code.
    fn location(&self, segment: u32, start: u32) -> Option<Location> {
        let segment = self.segments.get(&segment)?;
        let loaded = segment.image?.checked_add(start)?;
        let address = segment.start.checked_add(start)?;
        Some((u16::try_from(address).ok()?, Some(loaded)))
    }

    /// ld65 can point many C and assembly line records at the same bytes.
    fn c_coverage(&self) -> BTreeMap<u32, Coverage> {
        let mut covered = BTreeMap::new();
        let mut spans: Vec<_> = self
            .lines
            .iter()
            .filter(|line| line.c_source)
            .flat_map(|line| line.spans.iter().filter_map(|id| self.spans.get(id)))
            .collect();
        spans.sort_unstable_by_key(|span| (span.segment, span.start));
        for span in spans {
            covered
                .entry(span.segment)
                .or_insert_with(Coverage::default)
                .insert_sorted(span.start, span.end());
        }
        covered
    }

    /// Assembly remains visible only where no original C line is available.
    fn rows(&self) -> Result<Vec<Row>, String> {
        let covered = self.c_coverage();
        let mut rows = Vec::new();
        for line in &self.lines {
            let Some(file) = self.files.get(&line.file) else {
                return Err(format!("line record names unknown file {}", line.file));
            };
            for span in line.spans.iter().filter_map(|id| self.spans.get(id)) {
                let mut emit = |start, end| {
                    if start != end
                        && let Some(location) = self.location(span.segment, start)
                    {
                        if rows.len() == MAX_ROWS {
                            return Err("too many ld65 source rows".into());
                        }
                        rows.push(Row {
                            file: file.clone(),
                            line: line.number,
                            location,
                            len: end - start,
                        });
                    }
                    Ok(())
                };
                if !line.c_source
                    && let Some(ranges) = covered.get(&span.segment)
                {
                    ranges.subtract(span, emit)?;
                } else {
                    emit(span.start, span.end())?;
                }
            }
        }
        Ok(rows)
    }
}

pub(crate) fn parse(input: &str) -> Result<Parsed, String> {
    if input.len() > MAX_BYTES {
        return Err("debug file exceeds the debugger's size limit".to_string());
    }
    let info = read(input)?;
    let (symbols, skipped) = info.symbols();
    Ok(Parsed {
        symbols,
        rows: info.rows()?,
        skipped,
        pce_vectors: info.pce_vectors,
    })
}
