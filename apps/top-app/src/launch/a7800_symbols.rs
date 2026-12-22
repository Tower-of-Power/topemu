// SPDX-License-Identifier: MPL-2.0
//! Bounded symbol and source sidecar discovery for Atari 7800 images.

use std::{io::ErrorKind, path::Path};
use top_session::a7800::debug::symbols::{A7800Symbols, Sidecar, detect};

const MAX_SIDECAR_BYTES: usize = 8 * 1024 * 1024;
const MAX_SOURCE_BYTES: usize = 1024 * 1024;
const MAX_TOTAL_SOURCE_BYTES: usize = 8 * 1024 * 1024;

pub(crate) fn discover(rom: &Path) -> (A7800Symbols, Vec<String>) {
    let mut symbols = A7800Symbols::default();
    let mut diagnostics = Vec::new();
    let stem = if rom
        .file_stem()
        .is_some_and(|name| Path::new(name).extension().is_some_and(|ext| ext == "bin"))
    {
        rom.with_extension("")
    } else {
        rom.to_owned()
    };
    let mut found = Vec::new();
    for extension in [
        "dbg",
        "sym",
        "symbol.txt",
        "lbl",
        "vice",
        "lst",
        "list.txt",
        "rep",
    ] {
        let path = stem.with_extension(extension);
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let data = match super::read_sidecar(&path, MAX_SIDECAR_BYTES) {
            Ok(data) => data,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => {
                diagnostics.push(format!("{name}: {error}"));
                continue;
            }
        };
        match String::from_utf8(data) {
            Ok(text) => found.push((name, detect(&text), text)),
            Err(error) => diagnostics.push(format!("{name}: {error}")),
        }
    }

    for (name, kind, text) in &found {
        let import = match kind {
            Some(Sidecar::Ca65DebugInfo) => symbols.add_ld65(name, text),
            Some(Sidecar::DasmSymbols | Sidecar::Labels) => {
                let listing = found
                    .iter()
                    .find(|(candidate, format, _)| match kind {
                        Some(Sidecar::DasmSymbols) => {
                            *format == Some(Sidecar::DasmListing)
                                && (name.ends_with(".symbol.txt")
                                    == candidate.ends_with(".list.txt"))
                        }
                        _ => matches!(format, Some(Sidecar::AcmeReport | Sidecar::TassListing)),
                    })
                    .map(|(name, _, text)| (name.as_str(), text.as_str()));
                if *kind == Some(Sidecar::DasmSymbols) {
                    symbols.add_dasm(name, text, listing)
                } else {
                    symbols.add_labels(name, text, listing)
                }
            }
            Some(Sidecar::DasmListing | Sidecar::AcmeReport | Sidecar::TassListing) => continue,
            None if Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lst"))
                || name.ends_with(".list.txt") =>
            {
                continue;
            }
            _ => Err(format!("{name}: unrecognized Atari 7800 symbol format")),
        };
        match import {
            Ok(warnings) => diagnostics.extend(warnings),
            Err(error) => diagnostics.push(error),
        }
    }

    let files: Vec<String> = symbols.source().files().map(str::to_owned).collect();
    let mut remaining = MAX_TOTAL_SOURCE_BYTES;
    for file in files {
        let text = if remaining == 0 {
            Err("Source files exceed the debugger's total size limit".into())
        } else {
            super::source::read_beside(rom, &file, remaining.min(MAX_SOURCE_BYTES))
        };
        if let Ok(text) = &text {
            remaining -= text.len();
        }
        symbols.source_mut().set_text(&file, text);
    }
    (symbols, diagnostics)
}
