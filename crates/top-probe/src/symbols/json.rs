// SPDX-License-Identifier: MPL-2.0
//! `topemu.symbols/1`: the imported labels and source starts of one mapping
//! window (`docs/tools/symbols-v1.schema.json`).
//!
//! The document repeats the full identity of its window. Loading compares it
//! with the mapping the caller checked and never rebases a row. Rows sort by
//! address. Among rows at one address the first is displayed, so that order
//! survives a round trip. Following ADR-0085, wide integers are canonical
//! decimal strings.
//!
//! The reader accepts only the closed document shape, so it needs neither
//! recursion nor a value tree.

use super::{
    Provenance, QualifiedSymbols, SourceLines,
    qualified::{MAX_ALIASES, MAX_BYTES, MAX_ROWS, Pending, valid_origin},
};
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};
use core::fmt::{self, Write};
use top_host_api::evidence::LocationScope;

const SCHEMA: &str = "topemu.symbols/1";

/// Larger than the retained budget, which excludes the JSON syntax.
const MAX_DOCUMENT_BYTES: usize = 16 * 1024 * 1024;

const PROVENANCE: [(&str, Provenance); 4] = [
    ("observed", Provenance::Observed),
    ("inferred", Provenance::Inferred),
    ("user", Provenance::User),
    ("unknown", Provenance::Unknown),
];

#[derive(Debug, Default, Eq, PartialEq)]
struct Mapping {
    producer: u32,
    store: u32,
    space: u32,
    bytes_per_unit: u32,
    logical_start: u64,
    physical_start: u64,
    physical_end: u64,
    segment: u64,
    ordinal: u64,
    bank: Option<u64>,
}

impl From<LocationScope> for Mapping {
    fn from(scope: LocationScope) -> Self {
        let window = scope.logical();
        let unit = scope.unit().get();
        Self {
            producer: scope.plane().producer.0.into(),
            store: scope.plane().store.0.into(),
            space: scope.space().0,
            bytes_per_unit: unit.into(),
            logical_start: window.start,
            physical_start: scope.physical_start(),
            // Construction of the scope proved that this end fits.
            physical_end: scope.physical_start() + (window.end - window.start) * u64::from(unit),
            segment: scope.occurrence().segment.0,
            ordinal: scope.occurrence().ordinal,
            bank: None,
        }
    }
}

struct SymbolRow {
    address: u64,
    name: String,
    origin: String,
    provenance: Provenance,
}

struct SourceRow {
    address: u64,
    file: String,
    line: u32,
}

#[derive(Default)]
struct Document {
    mapping: Mapping,
    symbols: Vec<SymbolRow>,
    sources: Vec<SourceRow>,
}

impl QualifiedSymbols {
    /// Write this window's imported labels and source starts as
    /// `topemu.symbols/1`. Equal tables give equal bytes.
    ///
    /// # Errors
    /// No named label was imported for this exact window, or the document would
    /// exceed the size that [`Self::load_json`] accepts.
    pub fn export_json(&self, scope: LocationScope) -> Result<String, String> {
        self.export_json_with_bank(scope, None)
    }

    /// Include the observed selector when two banks can mirror the same span.
    ///
    /// # Errors
    /// As for [`Self::export_json`].
    pub fn export_json_with_bank(
        &self,
        scope: LocationScope,
        bank: Option<u64>,
    ) -> Result<String, String> {
        let lines = self
            .source_lines(scope)
            .ok_or("no symbols loaded for this mapping")?;
        if self.imported(scope).next().is_none() {
            return Err("this mapping has only unnamed rows".into());
        }
        let mut out = String::new();
        write_document(&mut out, self, scope, lines, bank)
            .map_err(|_| String::from("could not format the symbols"))?;
        if out.len() > MAX_DOCUMENT_BYTES {
            return Err("symbol document exceeds 16 MiB".into());
        }
        Ok(out)
    }

    /// Replace scoped user bindings and source rows for one window from a
    /// `topemu.symbols/1` document. Returns the number of symbols.
    ///
    /// # Errors
    /// A malformed document, one for another mapping or occurrence, or any
    /// invalid row leaves every previous binding and source row intact.
    pub fn load_json(&mut self, scope: LocationScope, text: &str) -> Result<usize, String> {
        self.load_json_with_bank(scope, None, text)
    }

    /// Require the same selector, including its presence, before replacing names.
    ///
    /// # Errors
    /// As for [`Self::load_json`], also refusing a mismatched or missing bank.
    pub fn load_json_with_bank(
        &mut self,
        scope: LocationScope,
        bank: Option<u64>,
        text: &str,
    ) -> Result<usize, String> {
        if text.len() > MAX_DOCUMENT_BYTES {
            return Err("symbol document exceeds 16 MiB".into());
        }
        let document = Reader { text, at: 0 }.document()?;
        let expected = Mapping {
            bank,
            ..Mapping::from(scope)
        };
        if document.mapping != expected {
            return Err("the document describes another mapping or occurrence".into());
        }
        if document.symbols.is_empty() {
            return Err("no symbols".into());
        }
        let (rows, mut bytes) = self.retained_elsewhere(scope);
        if rows + document.symbols.len() > MAX_ROWS {
            return Err("too many symbols".into());
        }
        let elsewhere = bytes;
        let pending = check_symbols(scope, &document.symbols, &mut bytes)?;
        let lines = check_sources(scope, &document.sources, &mut bytes)?;
        if bytes > MAX_BYTES {
            return Err("symbol text exceeds 4 MiB".into());
        }
        self.replace(scope, &pending, bytes - elsewhere, lines)
    }
}

/// Every name that some import format accepts, including Mesen's `@`.
fn valid_name(name: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$' | '@');
    name.len() <= 1024
        && name != "."
        && name.starts_with(|c: char| !c.is_ascii_digit())
        && name.chars().all(word)
}

fn check_symbols<'a>(
    scope: LocationScope,
    rows: &'a [SymbolRow],
    bytes: &mut usize,
) -> Result<Vec<Pending<'a>>, String> {
    let mut pending = Vec::with_capacity(rows.len());
    let mut unique = BTreeSet::new();
    let mut origins = BTreeSet::new();
    let mut aliases = BTreeMap::new();
    for (index, row) in rows.iter().enumerate() {
        let error = |message: &str| format!("symbols[{index}]: {message}");
        let at = scope
            .at(row.address)
            .ok_or_else(|| error("address outside mapping"))?;
        if !valid_name(&row.name) {
            return Err(error("invalid label"));
        }
        if !valid_origin(&row.origin) {
            return Err(error("invalid origin"));
        }
        if !unique.insert((at, &row.name, &row.origin, row.provenance)) {
            return Err(error("duplicate symbol"));
        }
        let count = aliases.entry(at).or_insert(0);
        *count += 1;
        if *count > MAX_ALIASES {
            return Err(error("too many aliases"));
        }
        *bytes += row.name.len();
        if origins.insert(&row.origin) {
            *bytes += row.origin.len();
        }
        pending.push(Pending {
            at,
            name: &row.name,
            origin: &row.origin,
            provenance: row.provenance,
        });
    }
    Ok(pending)
}

fn check_sources(
    scope: LocationScope,
    rows: &[SourceRow],
    bytes: &mut usize,
) -> Result<SourceLines, String> {
    let mut lines = SourceLines::linear();
    let mut unique = BTreeSet::new();
    // The table reports the last row added at an address, the document the
    // first one listed.
    for (index, row) in rows.iter().enumerate().rev() {
        let error = |message: &str| format!("sources[{index}]: {message}");
        let pc = u32::try_from(row.address)
            .ok()
            .filter(|pc| *pc < u32::MAX && scope.at(row.address).is_some())
            .ok_or_else(|| error("address outside mapping"))?;
        if row.file.chars().any(char::is_control) {
            return Err(error("invalid source path"));
        }
        if row.line == 0 {
            return Err(error("invalid line number"));
        }
        if !unique.insert((pc, &row.file, row.line)) {
            return Err(error("duplicate source row"));
        }
        *bytes += row.file.len();
        lines
            .add_listing_row(&row.file, row.line, pc, 1)
            .map_err(|why| error(&why))?;
    }
    Ok(lines)
}

struct Quoted<'a>(&'a str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_char('"')?;
        for c in self.0.chars() {
            match c {
                '"' | '\\' => write!(out, "\\{c}")?,
                c if c < ' ' => write!(out, "\\u{:04x}", u32::from(c))?,
                c => out.write_char(c)?,
            }
        }
        out.write_char('"')
    }
}

fn write_document(
    out: &mut String,
    symbols: &QualifiedSymbols,
    scope: LocationScope,
    lines: &SourceLines,
    bank: Option<u64>,
) -> fmt::Result {
    let mapping = Mapping::from(scope);
    write!(
        out,
        "{{\n  \"schema\": {},\n  \"mapping\": {{",
        Quoted(SCHEMA)
    )?;
    for (key, value) in [
        ("producer", mapping.producer),
        ("store", mapping.store),
        ("space", mapping.space),
        ("bytes_per_unit", mapping.bytes_per_unit),
    ] {
        write!(out, "\"{key}\": {value}, ")?;
    }
    for (index, (key, value)) in [
        ("logical_start", mapping.logical_start),
        ("physical_start", mapping.physical_start),
        ("physical_end", mapping.physical_end),
        ("segment", mapping.segment),
        ("ordinal", mapping.ordinal),
    ]
    .into_iter()
    .enumerate()
    {
        let comma = if index == 0 { "" } else { ", " };
        write!(out, "{comma}\"{key}\": \"{value}\"")?;
    }
    if let Some(selector) = bank {
        write!(out, ", \"bank\": \"{selector}\"")?;
    }
    out.write_str("},\n  \"symbols\": [")?;
    let mut comma = "";
    for (at, label) in symbols.imported(scope) {
        write!(
            out,
            "{comma}\n    {{\"address\": \"{}\", \"name\": {}, \"origin\": {}, \"provenance\": \"{}\"}}",
            at.logical(),
            Quoted(&label.name),
            Quoted(&label.origin),
            provenance_name(label.provenance),
        )?;
        comma = ",";
    }
    out.write_str("\n  ],\n  \"sources\": [")?;
    let mut rows: Vec<_> = lines.starts().collect();
    rows.reverse();
    rows.sort_by_key(|&(address, _, _)| address);
    let mut unique = BTreeSet::new();
    comma = "";
    for (address, file, line) in rows {
        // Two nm aliases can carry the same position.
        if unique.insert((address, file, line)) {
            write!(
                out,
                "{comma}\n    {{\"address\": \"{address}\", \"file\": {}, \"line\": {line}}}",
                Quoted(file),
            )?;
            comma = ",";
        }
    }
    out.write_str(if unique.is_empty() {
        "]\n}\n"
    } else {
        "\n  ]\n}\n"
    })
}

const fn provenance_name(provenance: Provenance) -> &'static str {
    match provenance {
        Provenance::Observed => PROVENANCE[0].0,
        Provenance::Inferred => PROVENANCE[1].0,
        Provenance::User => PROVENANCE[2].0,
        Provenance::Unknown => PROVENANCE[3].0,
    }
}

/// `at` always rests on a character boundary.
struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn error(&self, message: &str) -> String {
        format!("symbol JSON, byte {}: {message}", self.at)
    }

    /// The next byte after any whitespace.
    fn peek(&mut self) -> Option<u8> {
        let bytes = self.text.as_bytes();
        while matches!(bytes.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
        bytes.get(self.at).copied()
    }

    /// Consume one ASCII token if it comes next.
    fn eat(&mut self, token: u8) -> bool {
        let found = self.peek() == Some(token);
        self.at += usize::from(found);
        found
    }

    fn expect(&mut self, token: u8) -> Result<(), String> {
        if self.eat(token) {
            Ok(())
        } else {
            Err(self.error(&format!("expected `{}`", char::from(token))))
        }
    }

    /// An object with exactly these keys, each once and in any order.
    fn object<const N: usize>(
        &mut self,
        keys: [&'static str; N],
        field: impl FnMut(&mut Self, &'static str) -> Result<(), String>,
    ) -> Result<(), String> {
        self.fields(keys, None, field)
    }

    fn fields<const N: usize>(
        &mut self,
        keys: [&'static str; N],
        optional: Option<&str>,
        mut field: impl FnMut(&mut Self, &'static str) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut seen = [false; N];
        self.expect(b'{')?;
        if !self.eat(b'}') {
            loop {
                let key = self.string()?;
                let index = keys
                    .iter()
                    .position(|known| *known == key)
                    .ok_or_else(|| self.error("unknown field"))?;
                if core::mem::replace(&mut seen[index], true) {
                    return Err(self.error(&format!("duplicate field `{}`", keys[index])));
                }
                self.expect(b':')?;
                field(self, keys[index])?;
                if !self.eat(b',') {
                    break;
                }
            }
            self.expect(b'}')?;
        }
        match (0..N).find(|&i| !seen[i] && Some(keys[i]) != optional) {
            Some(index) => Err(self.error(&format!("missing field `{}`", keys[index]))),
            None => Ok(()),
        }
    }

    fn array<T>(
        &mut self,
        mut item: impl FnMut(&mut Self) -> Result<T, String>,
    ) -> Result<Vec<T>, String> {
        let mut items = Vec::new();
        self.expect(b'[')?;
        if self.eat(b']') {
            return Ok(items);
        }
        loop {
            if items.len() == MAX_ROWS {
                return Err(self.error("too many rows"));
            }
            items.push(item(self)?);
            if !self.eat(b',') {
                break;
            }
        }
        self.expect(b']')?;
        Ok(items)
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let rest = &self.text[self.at..];
            let end = rest
                .find(|c: char| matches!(c, '"' | '\\') || c < ' ')
                .ok_or_else(|| self.error("unterminated string"))?;
            out.push_str(&rest[..end]);
            self.at += end + 1;
            match rest.as_bytes()[end] {
                b'"' => return Ok(out),
                b'\\' => out.push(self.escape()?),
                _ => return Err(self.error("control character in string")),
            }
        }
    }

    fn escape(&mut self) -> Result<char, String> {
        let c = match self.text.as_bytes().get(self.at) {
            Some(b'"') => '"',
            Some(b'\\') => '\\',
            Some(b'/') => '/',
            Some(b'b') => '\u{8}',
            Some(b'f') => '\u{c}',
            Some(b'n') => '\n',
            Some(b'r') => '\r',
            Some(b't') => '\t',
            Some(b'u') => {
                self.at += 1;
                return self.unicode();
            }
            _ => return Err(self.error("invalid escape")),
        };
        self.at += 1;
        Ok(c)
    }

    fn unicode(&mut self) -> Result<char, String> {
        let mut code = self.code_unit()?;
        if (0xd800..0xdc00).contains(&code) {
            if !self.text[self.at..].starts_with("\\u") {
                return Err(self.error("unpaired surrogate"));
            }
            self.at += 2;
            let low = self.code_unit()?;
            if !(0xdc00..0xe000).contains(&low) {
                return Err(self.error("unpaired surrogate"));
            }
            code = 0x1_0000 + ((code - 0xd800) << 10) + (low - 0xdc00);
        }
        char::from_u32(code).ok_or_else(|| self.error("unpaired surrogate"))
    }

    fn code_unit(&mut self) -> Result<u32, String> {
        let code = self
            .text
            .get(self.at..self.at + 4)
            .filter(|digits| digits.bytes().all(|c| c.is_ascii_hexdigit()))
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
            .ok_or_else(|| self.error("invalid escape"))?;
        self.at += 4;
        Ok(code)
    }

    /// An unsigned JSON number without fraction or exponent.
    fn integer(&mut self) -> Result<u32, String> {
        self.peek();
        let rest = &self.text[self.at..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let value = canonical(&rest[..end])
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| self.error("expected a 32-bit unsigned integer"))?;
        self.at += end;
        Ok(value)
    }

    fn decimal(&mut self) -> Result<u64, String> {
        let text = self.string()?;
        canonical(&text).ok_or_else(|| self.error("expected an unsigned decimal string"))
    }

    fn document(mut self) -> Result<Document, String> {
        let mut document = Document::default();
        self.object(["schema", "mapping", "symbols", "sources"], |json, key| {
            match key {
                "schema" => {
                    if json.string()? != SCHEMA {
                        return Err(json.error("unsupported symbol schema"));
                    }
                }
                "mapping" => document.mapping = json.mapping()?,
                "symbols" => document.symbols = json.array(Self::symbol)?,
                _ => document.sources = json.array(Self::source)?,
            }
            Ok(())
        })?;
        if self.peek().is_some() {
            return Err(self.error("unexpected text after the document"));
        }
        Ok(document)
    }

    fn mapping(&mut self) -> Result<Mapping, String> {
        let mut mapping = Mapping::default();
        self.fields(
            [
                "producer",
                "store",
                "space",
                "bytes_per_unit",
                "logical_start",
                "physical_start",
                "physical_end",
                "segment",
                "ordinal",
                "bank",
            ],
            Some("bank"),
            |json, key| {
                match key {
                    "producer" => mapping.producer = json.integer()?,
                    "store" => mapping.store = json.integer()?,
                    "space" => mapping.space = json.integer()?,
                    "bytes_per_unit" => mapping.bytes_per_unit = json.integer()?,
                    "logical_start" => mapping.logical_start = json.decimal()?,
                    "physical_start" => mapping.physical_start = json.decimal()?,
                    "physical_end" => mapping.physical_end = json.decimal()?,
                    "segment" => mapping.segment = json.decimal()?,
                    "ordinal" => mapping.ordinal = json.decimal()?,
                    _ => mapping.bank = Some(json.decimal()?),
                }
                Ok(())
            },
        )?;
        Ok(mapping)
    }

    fn symbol(&mut self) -> Result<SymbolRow, String> {
        let mut row = SymbolRow {
            address: 0,
            name: String::new(),
            origin: String::new(),
            provenance: Provenance::Unknown,
        };
        self.object(["address", "name", "origin", "provenance"], |json, key| {
            match key {
                "address" => row.address = json.decimal()?,
                "name" => row.name = json.string()?,
                "origin" => row.origin = json.string()?,
                _ => {
                    let text = json.string()?;
                    row.provenance = PROVENANCE
                        .iter()
                        .find(|(name, _)| *name == text)
                        .ok_or_else(|| json.error("unknown provenance"))?
                        .1;
                }
            }
            Ok(())
        })?;
        Ok(row)
    }

    fn source(&mut self) -> Result<SourceRow, String> {
        let mut row = SourceRow {
            address: 0,
            file: String::new(),
            line: 0,
        };
        self.object(["address", "file", "line"], |json, key| {
            match key {
                "address" => row.address = json.decimal()?,
                "file" => row.file = json.string()?,
                _ => row.line = json.integer()?,
            }
            Ok(())
        })?;
        Ok(row)
    }
}

/// Digits only, without redundant leading zeroes.
fn canonical(text: &str) -> Option<u64> {
    let valid = text.bytes().all(|c| c.is_ascii_digit()) && (text == "0" || !text.starts_with('0'));
    valid.then(|| text.parse().ok()).flatten()
}
