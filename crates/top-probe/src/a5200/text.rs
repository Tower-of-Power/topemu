// SPDX-License-Identifier: MPL-2.0
//! The MADS, xasm and `ATasm` text outputs. The format rules are items 5 to 8
//! of the header of [`super`].

use super::{ErrorKind, ImportError, MAX_ROWS, MAX_SYMBOLS, Place, RawRow};
use alloc::{
    string::{String, ToString},
    vec::Vec,
};

const TABLE_HEADING: &str = "Label table:";

/// A fault and the line it is on.
#[derive(Debug)]
pub(super) struct Fault {
    line: Option<usize>,
    kind: ErrorKind,
}

impl Fault {
    fn at(index: usize, message: &'static str) -> Self {
        Self {
            line: Some(index + 1),
            kind: ErrorKind::Malformed(message),
        }
    }

    fn whole(kind: ErrorKind) -> Self {
        Self { line: None, kind }
    }

    pub fn in_file(self, file: &str) -> ImportError {
        ImportError {
            file: file.into(),
            line: self.line,
            kind: self.kind,
        }
    }
}

#[derive(Default)]
pub(super) struct Parsed {
    pub symbols: Vec<(String, Place)>,
    pub rows: Vec<RawRow>,
    /// Values that are not 16-bit addresses.
    pub skipped: usize,
}

impl Parsed {
    fn symbol(&mut self, name: &str, place: Place) -> Result<(), Fault> {
        if self.symbols.len() == MAX_SYMBOLS {
            return Err(Fault::whole(ErrorKind::TooMany("symbols")));
        }
        self.symbols.push((name.to_string(), place));
        Ok(())
    }
}

fn is_hex(field: &str) -> bool {
    !field.is_empty() && field.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The value of hexadecimal digits, saturating, so a long constant is only
/// too large.
fn hex(field: &str) -> Option<u32> {
    is_hex(field).then(|| u32::from_str_radix(field, 16).unwrap_or(u32::MAX))
}

/// A table heading among the first four lines that are not blank. A listing
/// that short, closed by its table, is classified as a label table; a host
/// that knows it is a listing calls the listing importer.
pub(super) fn is_label_table(text: &str) -> bool {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .take(4)
        .any(|line| line.trim() == TABLE_HEADING)
}

pub(super) fn is_listing(text: &str) -> bool {
    text.lines().take(64).any(|line| {
        let mut fields = line.split_whitespace();
        fields.next().is_some_and(is_line_number)
            && fields.next().is_some_and(|field| {
                field == "=" || field.ends_with('>') || address(field).is_some()
            })
    })
}

fn is_line_number(field: &str) -> bool {
    !field.is_empty() && field.bytes().all(|byte| byte.is_ascii_digit())
}

/// `[bank,]address` of a listing: four hexadecimal digits of address.
fn address(field: &str) -> Option<Place> {
    let (bank, address) = field.split_once(',').unwrap_or(("0", field));
    if address.len() != 4 || !is_hex(address) || !is_hex(bank) {
        return None;
    }
    Some(Place::banked(
        u16::from_str_radix(bank, 16).ok()?,
        u16::from_str_radix(address, 16).ok()?,
    ))
}

/// The rows of a label table, from the line after its heading. `first` is the
/// index of that line.
fn table_rows<'a>(
    lines: impl Iterator<Item = &'a str>,
    first: usize,
    out: &mut Parsed,
) -> Result<(), Fault> {
    for (index, line) in (first..).zip(lines) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [before @ .., value, name] = fields.as_slice() else {
            if fields.is_empty() {
                continue;
            }
            return Err(Fault::at(index, "expected a value and a name"));
        };
        // MADS writes a bank of at least two digits; xasm writes one-letter flags.
        let bank = match before {
            [bank] if bank.len() >= 2 => {
                Some(hex(bank).ok_or_else(|| Fault::at(index, "invalid bank"))?)
            }
            flags
                if flags.iter().all(|flag| {
                    flag.len() == 1 && flag.bytes().all(|b| b.is_ascii_alphabetic())
                }) =>
            {
                None
            }
            _ => return Err(Fault::at(index, "unexpected text before the value")),
        };
        let digits = value.strip_prefix('-').unwrap_or(value);
        let number = hex(digits).ok_or_else(|| Fault::at(index, "invalid value"))?;
        let bank = match bank {
            // No bank, or an array, structured data or procedure.
            None | Some(0xfffa | 0xfffb | 0xffff) => 0,
            // Parameter, SpartaDOS X symbol, macro and structure: no address.
            Some(0xfff9 | 0xfffc..=0xfffe) => continue,
            Some(bank) => u16::try_from(bank).map_err(|_| Fault::at(index, "invalid bank"))?,
        };
        match u16::try_from(number) {
            Ok(address) if digits.len() == value.len() => {
                out.symbol(name, Place::banked(bank, address))?;
            }
            _ => out.skipped += 1,
        }
    }
    Ok(())
}

pub(super) fn label_table(text: &str) -> Result<Parsed, Fault> {
    let mut lines = text.lines();
    let heading = lines
        .position(|line| line.trim() == TABLE_HEADING)
        .ok_or_else(|| Fault::whole(ErrorKind::UnknownFormat))?;
    let mut out = Parsed::default();
    table_rows(lines, heading + 1, &mut out)?;
    Ok(out)
}

/// The name a listing's rows belong to when it names no source file.
fn default_source(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    alloc::format!("{stem}.asm")
}

pub(super) fn listing(file: &str, text: &str) -> Result<Parsed, Fault> {
    let mut out = Parsed::default();
    let mut source = default_source(file);
    let mut recognized = false;
    let mut lines = text.lines().enumerate();
    while let Some((index, raw)) = lines.next() {
        if raw.trim() == TABLE_HEADING {
            table_rows(lines.map(|(_, line)| line), index + 1, &mut out)?;
            break;
        }
        if let Some(path) = raw.trim().strip_prefix("Source: ") {
            source = path.trim().to_string();
            continue;
        }
        let (head, rest) = raw.split_once('\t').unwrap_or((raw, ""));
        let mut fields = head.split_whitespace().peekable();
        let Some(number) = fields.next().filter(|field| is_line_number(field)) else {
            continue;
        };
        let number: u32 = number
            .parse()
            .map_err(|_| Fault::at(index, "invalid line number"))?;
        let Some(mut field) = fields.next() else {
            continue;
        };
        if field == "=" {
            let value = fields
                .next()
                .ok_or_else(|| Fault::at(index, "assignment without a value"))?;
            let (bank, value) = value.split_once(',').unwrap_or(("0", value));
            let bank =
                u16::from_str_radix(bank, 16).map_err(|_| Fault::at(index, "invalid bank"))?;
            let value = hex(value).ok_or_else(|| Fault::at(index, "invalid value"))?;
            let name = fields.next().or_else(|| rest.split_whitespace().next());
            let name = name.ok_or_else(|| Fault::at(index, "assignment without a name"))?;
            match u16::try_from(value) {
                Ok(value) => out.symbol(name, Place::banked(bank, value))?,
                Err(_) => out.skipped += 1,
            }
            recognized = true;
            continue;
        }
        if field == "FFFF>" {
            let Some(next) = fields.next() else { continue };
            field = next;
        }
        // A block header `start-end>` stands where the address would.
        let start = match field.strip_suffix('>') {
            Some(range) => {
                let (start, _) = range
                    .split_once('-')
                    .filter(|(_, end)| is_hex(end))
                    .ok_or_else(|| Fault::at(index, "invalid block header"))?;
                Some(address(start).ok_or_else(|| Fault::at(index, "invalid block header"))?)
            }
            None => address(field),
        };
        let Some(place) = start else {
            if field.contains(',') {
                return Err(Fault::at(index, "invalid address"));
            }
            // A source line with no address.
            continue;
        };
        recognized = true;
        let len = fields
            .take_while(|byte| byte.len() == 2 && is_hex(byte))
            .fold(0_u32, |len, _| len.saturating_add(1));
        if len == 0 {
            continue;
        }
        if out.rows.len() == MAX_ROWS {
            return Err(Fault::whole(ErrorKind::TooMany("source rows")));
        }
        out.rows.push(RawRow {
            file: source.clone(),
            line: number,
            place,
            len,
        });
    }
    if recognized {
        Ok(out)
    } else {
        Err(Fault::whole(ErrorKind::UnknownFormat))
    }
}

pub(super) fn atasm_symbols(text: &str) -> Result<Parsed, Fault> {
    let mut out = Parsed::default();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || (line.ends_with(':') && !line.contains('=')) {
            continue;
        }
        let (name, value) = line
            .split_once('=')
            .or_else(|| line.split_once(':'))
            .ok_or_else(|| Fault::at(index, "expected a name and a value"))?;
        let (name, value) = (name.trim(), value.trim());
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(Fault::at(index, "invalid name"));
        }
        let value = hex(value.strip_prefix('$').unwrap_or(value))
            .ok_or_else(|| Fault::at(index, "invalid hexadecimal value"))?;
        match u16::try_from(value) {
            Ok(address) => out.symbol(name, Place::banked(0, address))?,
            Err(_) => out.skipped += 1,
        }
    }
    if out.symbols.is_empty() && out.skipped == 0 {
        return Err(Fault::whole(ErrorKind::UnknownFormat));
    }
    Ok(out)
}
