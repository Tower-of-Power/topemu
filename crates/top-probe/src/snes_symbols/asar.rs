// SPDX-License-Identifier: MPL-2.0
//! `asar` `.sym` importer supporting both `WLA-DX` (`--symbols=wla`) and
//! `NO$SNS` (`--symbols=nocash`) symbol outputs.

use super::{
    ImportError, ImportErrorKind, MAX_BYTES, MAX_SYMBOLS, ParsedImport, RawSymbol, SnesCpu,
    SnesImporter, SnesSymbolKind, SymbolDiagnostic, SymbolDiagnosticKind, hex_u64, wla,
};
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

/// Returns `true` if `text` looks like an `asar` `NO$SNS` flat symbol file
/// (`BB:OOOO label` or `BBOOOO label`, ignoring blank lines and `;` comments).
#[must_use]
pub(super) fn is_nocash_sym(text: &str) -> bool {
    let Some(first) = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with(';'))
    else {
        return false;
    };
    if first.starts_with('[') && first.ends_with(']') {
        return first.eq_ignore_ascii_case("[symbols]");
    }
    let body = first.split(';').next().unwrap_or("").trim();
    let mut parts = body.split_whitespace();
    let (Some(addr_tok), Some(_name), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    parse_nocash_addr_probe(addr_tok)
}

fn parse_nocash_addr_probe(token: &str) -> bool {
    if let Some((bank, off)) = token.split_once(':') {
        return !bank.is_empty()
            && bank.len() <= 2
            && !off.is_empty()
            && off.len() <= 4
            && bank.bytes().all(|b| b.is_ascii_hexdigit())
            && off.bytes().all(|b| b.is_ascii_hexdigit());
    }
    matches!(token.len(), 6 | 8) && token.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn parse(origin: &str, text: &str) -> Result<ParsedImport, ImportError> {
    if text.len() > MAX_BYTES {
        return Err(ImportError {
            importer: SnesImporter::Asar,
            origin: origin.to_string(),
            kind: ImportErrorKind::TooLarge {
                len: text.len(),
                limit: MAX_BYTES,
            },
        });
    }
    if wla::is_wla_sym(text) {
        return wla::parse(origin, text, SnesCpu::Scpu, SnesImporter::Asar);
    }
    parse_nocash(origin, text)
}

fn parse_nocash(origin: &str, text: &str) -> Result<ParsedImport, ImportError> {
    let mut symbols = Vec::new();
    let mut diagnostics = Vec::new();
    let mut saw_header = false;
    let mut active_section = true;

    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            saw_header = true;
            active_section = handle_section(origin, trimmed, &mut diagnostics);
            continue;
        }
        if !active_section {
            continue;
        }
        if let Some(symbol) = parse_nocash_entry(origin, line_no, trimmed, &mut diagnostics) {
            if symbols.len() >= MAX_SYMBOLS {
                return Err(ImportError {
                    importer: SnesImporter::Asar,
                    origin: origin.to_string(),
                    kind: ImportErrorKind::LimitExceeded {
                        detail: String::from("too many symbols"),
                    },
                });
            }
            symbols.push(symbol);
        }
    }

    if symbols.is_empty() && !saw_header {
        return Err(ImportError {
            importer: SnesImporter::Asar,
            origin: origin.to_string(),
            kind: ImportErrorKind::UnrecognizedFormat {
                detail: String::from("no recognised asar WLA or NO$SNS symbol entries found"),
            },
        });
    }

    Ok(ParsedImport {
        symbols,
        definitions: Vec::new(),
        source_files: Vec::new(),
        source_rows: Vec::new(),
        diagnostics,
    })
}

fn handle_section(origin: &str, header: &str, diagnostics: &mut Vec<SymbolDiagnostic>) -> bool {
    let lower = header.to_ascii_lowercase();
    let active = matches!(lower.as_str(), "[labels]" | "[symbols]");
    if !active && !matches!(lower.as_str(), "[comments]" | "[breakpoints]") {
        diagnostics.push(SymbolDiagnostic {
            importer: SnesImporter::Asar,
            origin: origin.to_string(),
            kind: SymbolDiagnosticKind::UnsupportedFeature {
                detail: format!("skipping unsupported asar section {header}"),
            },
        });
    }
    active
}

fn parse_nocash_entry(
    origin: &str,
    line_no: usize,
    trimmed: &str,
    diagnostics: &mut Vec<SymbolDiagnostic>,
) -> Option<RawSymbol> {
    let body = trimmed.split(';').next().unwrap_or("").trim();
    let mut parts = body.split_whitespace();
    let addr_tok = parts.next()?;
    let Some(name) = parts.next() else {
        diagnostics.push(SymbolDiagnostic {
            importer: SnesImporter::Asar,
            origin: origin.to_string(),
            kind: SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("missing label name in asar symbol entry"),
            },
        });
        return None;
    };
    if parts.next().is_some() {
        diagnostics.push(SymbolDiagnostic {
            importer: SnesImporter::Asar,
            origin: origin.to_string(),
            kind: SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("unexpected trailing tokens after label"),
            },
        });
        return None;
    }
    let address = match parse_snes_address(addr_tok) {
        Ok(addr) => addr,
        Err(AddrErr::Malformed) => {
            diagnostics.push(SymbolDiagnostic {
                importer: SnesImporter::Asar,
                origin: origin.to_string(),
                kind: SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: format!("invalid SNES address '{addr_tok}'"),
                },
            });
            return None;
        }
        Err(AddrErr::OutOfRange(raw_addr)) => {
            diagnostics.push(SymbolDiagnostic {
                importer: SnesImporter::Asar,
                origin: origin.to_string(),
                kind: SymbolDiagnosticKind::AddressOutOfRange {
                    line: Some(line_no),
                    name: Some(name.to_string()),
                    address: raw_addr,
                },
            });
            return None;
        }
    };
    Some(RawSymbol {
        cpu: SnesCpu::Scpu,
        name: name.to_string(),
        address,
        size: None,
        rom_offset: None,
        kind: SnesSymbolKind::Label,
        rank: 0,
        importer: SnesImporter::Asar,
        origin: origin.to_string(),
    })
}

enum AddrErr {
    Malformed,
    OutOfRange(u64),
}

fn parse_snes_address(token: &str) -> Result<u32, AddrErr> {
    if let Some((bank_tok, off_tok)) = token.split_once(':') {
        let bank = hex_u64(bank_tok).ok_or(AddrErr::Malformed)?;
        let off = hex_u64(off_tok).ok_or(AddrErr::Malformed)?;
        if bank > 0xff || off > 0xffff {
            return Err(AddrErr::OutOfRange(
                bank.saturating_mul(0x1_0000).saturating_add(off),
            ));
        }
        return u32::try_from((bank << 16) | off).map_err(|_| AddrErr::Malformed);
    }
    if !matches!(token.len(), 6 | 8) {
        return Err(AddrErr::Malformed);
    }
    let raw = hex_u64(token).ok_or(AddrErr::Malformed)?;
    if raw > u64::from(SnesCpu::Scpu.mask()) {
        return Err(AddrErr::OutOfRange(raw));
    }
    u32::try_from(raw).map_err(|_| AddrErr::Malformed)
}
