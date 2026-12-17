// SPDX-License-Identifier: MPL-2.0
//! The debug info file `ld65 --dbgfile` writes (version 2): segments, spans,
//! source lines, scopes and symbols of a ca65/ld65 or cc65 program.

use super::{MAX_BYTES, MAX_SYMBOLS, Place, WINDOW, source::RawRow};
use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};

pub(super) fn is_debug_info(text: &str) -> bool {
    text.starts_with("version\t")
}

pub(super) struct Parsed {
    pub symbols: Vec<(String, Place)>,
    pub rows: Vec<RawRow>,
    /// Symbols whose value is not a 16-bit address.
    pub skipped: usize,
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
        while let Some(found) = scope.and_then(|id| self.scopes.get(&id)) {
            if !found.name.is_empty() {
                chain.push(found.name.as_str());
            }
            scope = found.parent;
            // A cycle in a hand-edited file ends here.
            if chain.len() > 64 {
                break;
            }
        }
        chain.reverse();
        chain.push(&label.name);
        chain.join("::")
    }

    fn symbols(&self) -> (Vec<(String, Place)>, usize) {
        let mut symbols = Vec::with_capacity(self.labels.len());
        let mut skipped = 0;
        for label in self.labels.values() {
            if label.value > 0xffff {
                skipped += 1;
                continue;
            }
            // A cheap local belongs to the label before it.
            let name = match label.parent.and_then(|id| self.labels.get(&id)) {
                Some(parent) => format!("{}:{}", self.qualified(parent), label.name),
                None => self.qualified(label),
            };
            let image = label
                .segment
                .and_then(|id| self.segments.get(&id))
                .filter(|_| label.value & WINDOW != 0)
                .and_then(|segment| {
                    let offset = label.value.checked_sub(segment.start)?;
                    segment.image?.checked_add(offset)
                });
            symbols.push((name, Place::new(label.value, image)));
        }
        (symbols, skipped)
    }

    /// Where the bytes of a span are. A span outside the output file (zero page
    /// and BSS reservations) holds no code.
    fn place(&self, span: &Span) -> Option<Place> {
        let segment = self.segments.get(&span.segment)?;
        let loaded = segment.image?.checked_add(span.start)?;
        let address = segment.start.checked_add(span.start)?;
        Some(Place::new(
            address,
            (address & WINDOW != 0).then_some(loaded),
        ))
    }

    /// Source rows. Spans of C lines come first, and the assembly the compiler
    /// generated for them does not hide them.
    fn rows(&self) -> Result<Vec<RawRow>, String> {
        let mut covered: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for line in self.lines.iter().filter(|line| line.c_source) {
            for span in line.spans.iter().filter_map(|id| self.spans.get(id)) {
                let end = covered.entry((span.segment, span.start)).or_insert(0);
                *end = (*end).max(span.start.saturating_add(span.size));
            }
        }
        let inside_c = |span: &Span| {
            covered
                .range(..=(span.segment, span.start))
                .next_back()
                .is_some_and(|(&(segment, _), &end)| {
                    segment == span.segment && span.start.saturating_add(span.size) <= end
                })
        };
        let mut rows = Vec::new();
        for pass in [true, false] {
            for line in self.lines.iter().filter(|line| line.c_source == pass) {
                let Some(file) = self.files.get(&line.file) else {
                    return Err(format!("line record names unknown file {}", line.file));
                };
                for span in line.spans.iter().filter_map(|id| self.spans.get(id)) {
                    if !pass && inside_c(span) {
                        continue;
                    }
                    if let Some(place) = self.place(span) {
                        rows.push(RawRow {
                            file: file.clone(),
                            line: line.number,
                            place,
                            len: span.size,
                        });
                    }
                }
            }
        }
        Ok(rows)
    }
}

pub(super) fn parse(input: &str) -> Result<Parsed, String> {
    if input.len() > MAX_BYTES {
        return Err("debug file exceeds the debugger's size limit".to_string());
    }
    let info = read(input)?;
    let (symbols, skipped) = info.symbols();
    Ok(Parsed {
        symbols,
        rows: info.rows()?,
        skipped,
    })
}
