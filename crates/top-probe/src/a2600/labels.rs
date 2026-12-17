// SPDX-License-Identifier: MPL-2.0
//! The label files ACME (`--symbollist`, `--vicelabels`) and 64tass (`--labels`,
//! with or without `--vice-labels`) write.

use super::{MAX_BYTES, MAX_SYMBOLS, hex, listing::Named};
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Format {
    /// `name = $f000`, with ACME's trailing `; ?` or `; unused` tag.
    Assignments,
    /// `al C:f000 .name`
    Vice,
}

fn records(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().filter_map(|(index, line)| {
        let line = line.trim();
        (!line.is_empty() && !line.starts_with(';')).then_some((index + 1, line))
    })
}

pub(super) fn detect(text: &str) -> Option<Format> {
    let (_, line) = records(text).next()?;
    if line.starts_with("al ") {
        Some(Format::Vice)
    } else if line
        .split_once('=')
        .is_some_and(|(name, value)| !name.trim().is_empty() && !value.trim().is_empty())
    {
        Some(Format::Assignments)
    } else {
        None
    }
}

/// Symbols with their bus values, and the count of values that are not
/// 16-bit addresses.
pub(super) fn parse(text: &str, format: Format) -> Result<(Vec<Named>, usize), String> {
    if text.len() > MAX_BYTES {
        return Err("label file exceeds the debugger's size limit".to_string());
    }
    let mut named = Vec::new();
    let mut skipped = 0;
    for (line_no, line) in records(text) {
        let error = |message: &str| format!("line {line_no}: {message}");
        if named.len() + skipped == MAX_SYMBOLS {
            return Err(error("too many symbols"));
        }
        let (name, value) = match format {
            Format::Assignments => {
                let (name, value) = line
                    .split_once('=')
                    .ok_or_else(|| error("expected `name = $value`"))?;
                let value = value.split(';').next().unwrap_or("").trim();
                // Strings and floating-point constants are not addresses.
                let Some(value) = value.strip_prefix('$') else {
                    continue;
                };
                (name.trim(), value)
            }
            Format::Vice => {
                let mut fields = line.split_whitespace();
                let (Some("al"), Some(address), Some(name), None) =
                    (fields.next(), fields.next(), fields.next(), fields.next())
                else {
                    return Err(error("expected `al ADDRESS .name`"));
                };
                let address = address
                    .strip_prefix("C:")
                    .or_else(|| address.strip_prefix("c:"))
                    .unwrap_or(address);
                (name.strip_prefix('.').unwrap_or(name), address)
            }
        };
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(error("invalid symbol name"));
        }
        let value = hex(value).ok_or_else(|| error("invalid hexadecimal value"))?;
        if value > 0xffff {
            skipped += 1;
            continue;
        }
        // A 64tass local is `global:local`. The listing spells it `local`.
        let key = name.rsplit(':').next().unwrap_or(name);
        named.push(Named {
            name: name.to_string(),
            key: key.to_string(),
            bus: value,
        });
    }
    Ok((named, skipped))
}
