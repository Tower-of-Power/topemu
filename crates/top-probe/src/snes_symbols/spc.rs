// SPDX-License-Identifier: MPL-2.0
//! Standalone `SPC700` (16-bit ARAM) symbol and source-line importer.
//!
//! Keeps `SPC700` symbols strictly partitioned inside [`SnesCpu::Spc700`]
//! (`$0000..=$FFFF`) so they never alias 24-bit `S-CPU` symbols.
//!
//! Supported formats:
//! - `WLA-DX` `wla-spc700` / `wlalink -S [-A]` `.sym` files (pinned `wla-dx a8880e7`),
//!   including `[labels]`, `[definitions]`, `[source files]` / `[source files v2]`,
//!   and `[addr-to-line mapping]` / `[addr-to-line mapping v2]`.
//! - Flat 16-bit `NO$SNS` / `SPC700` symbol tables (`00:0200 label`, `0200 label`,
//!   `$0200 label`, or `spc700 0200 label`) with `;` or `#` comments.

use super::{
    ImportError, ImportErrorKind, MAX_BYTES, MAX_SYMBOLS, ParsedImport, RawSymbol, SnesCpu,
    SnesImporter, SnesSymbolKind, SymbolDiagnostic, SymbolDiagnosticKind, hex_u64, wla,
};
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

pub(super) fn parse(origin: &str, text: &str) -> Result<ParsedImport, ImportError> {
    if text.len() > MAX_BYTES {
        return Err(ImportError {
            importer: SnesImporter::Spc700,
            origin: origin.to_string(),
            kind: ImportErrorKind::TooLarge {
                len: text.len(),
                limit: MAX_BYTES,
            },
        });
    }
    if wla::is_wla_sym(text) {
        return wla::parse(origin, text, SnesCpu::Spc700, SnesImporter::Spc700);
    }
    parse_flat(origin, text)
}

fn parse_flat(origin: &str, text: &str) -> Result<ParsedImport, ImportError> {
    let mut symbols = Vec::new();
    let mut diagnostics = Vec::new();
    let mut saw_header = false;
    let mut active_section = true;

    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            saw_header = true;
            let lower = trimmed.to_ascii_lowercase();
            active_section = matches!(lower.as_str(), "[labels]" | "[symbols]");
            if !active_section && !matches!(lower.as_str(), "[comments]" | "[breakpoints]") {
                diagnostics.push(SymbolDiagnostic {
                    importer: SnesImporter::Spc700,
                    origin: origin.to_string(),
                    kind: SymbolDiagnosticKind::UnsupportedFeature {
                        detail: format!("skipping unsupported SPC700 section {trimmed}"),
                    },
                });
            }
            continue;
        }
        if !active_section {
            continue;
        }
        if let Some(symbol) = parse_flat_entry(origin, line_no, trimmed, &mut diagnostics) {
            if symbols.len() >= MAX_SYMBOLS {
                return Err(ImportError {
                    importer: SnesImporter::Spc700,
                    origin: origin.to_string(),
                    kind: ImportErrorKind::LimitExceeded {
                        detail: String::from("too many SPC700 symbols"),
                    },
                });
            }
            symbols.push(symbol);
        }
    }

    if symbols.is_empty() && !saw_header {
        return Err(ImportError {
            importer: SnesImporter::Spc700,
            origin: origin.to_string(),
            kind: ImportErrorKind::UnrecognizedFormat {
                detail: String::from("no recognised SPC700 symbol entries found"),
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

fn parse_flat_entry(
    origin: &str,
    line_no: usize,
    trimmed: &str,
    diagnostics: &mut Vec<SymbolDiagnostic>,
) -> Option<RawSymbol> {
    let body = trimmed.split([';', '#']).next().unwrap_or("").trim();
    let mut parts = body.split_whitespace();
    let first = parts.next()?;
    let (addr_tok, name_opt) =
        if first.eq_ignore_ascii_case("spc700") || first.eq_ignore_ascii_case("smp") {
            let Some(addr) = parts.next() else {
                diagnostics.push(SymbolDiagnostic {
                    importer: SnesImporter::Spc700,
                    origin: origin.to_string(),
                    kind: SymbolDiagnosticKind::MalformedRecord {
                        line: Some(line_no),
                        detail: String::from("missing SPC700 address"),
                    },
                });
                return None;
            };
            (addr, parts.next())
        } else {
            (first, parts.next())
        };
    let Some(name) = name_opt else {
        diagnostics.push(SymbolDiagnostic {
            importer: SnesImporter::Spc700,
            origin: origin.to_string(),
            kind: SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("missing SPC700 label name"),
            },
        });
        return None;
    };
    if parts.next().is_some() {
        diagnostics.push(SymbolDiagnostic {
            importer: SnesImporter::Spc700,
            origin: origin.to_string(),
            kind: SymbolDiagnosticKind::MalformedRecord {
                line: Some(line_no),
                detail: String::from("unexpected trailing tokens after SPC700 label"),
            },
        });
        return None;
    }
    let address = match parse_spc_address(addr_tok) {
        Ok(addr) => addr,
        Err(SpcAddrErr::Malformed) => {
            diagnostics.push(SymbolDiagnostic {
                importer: SnesImporter::Spc700,
                origin: origin.to_string(),
                kind: SymbolDiagnosticKind::MalformedRecord {
                    line: Some(line_no),
                    detail: format!("invalid SPC700 address '{addr_tok}'"),
                },
            });
            return None;
        }
        Err(SpcAddrErr::OutOfRange(raw_addr)) => {
            diagnostics.push(SymbolDiagnostic {
                importer: SnesImporter::Spc700,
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
        cpu: SnesCpu::Spc700,
        name: name.to_string(),
        address,
        size: None,
        rom_offset: None,
        kind: SnesSymbolKind::Label,
        rank: 0,
        importer: SnesImporter::Spc700,
        origin: origin.to_string(),
    })
}

enum SpcAddrErr {
    Malformed,
    OutOfRange(u64),
}

fn parse_spc_address(token: &str) -> Result<u32, SpcAddrErr> {
    if let Some((bank_tok, off_tok)) = token.split_once(':') {
        let bank = hex_u64(bank_tok).ok_or(SpcAddrErr::Malformed)?;
        let off = hex_u64(off_tok).ok_or(SpcAddrErr::Malformed)?;
        if bank != 0 || off > 0xffff {
            return Err(SpcAddrErr::OutOfRange(
                bank.saturating_mul(0x1_0000).saturating_add(off),
            ));
        }
        return u32::try_from(off).map_err(|_| SpcAddrErr::Malformed);
    }
    let stripped = token
        .strip_prefix('$')
        .or_else(|| token.strip_prefix("0x"))
        .or_else(|| token.strip_prefix("0X"))
        .unwrap_or(token);
    let raw = hex_u64(stripped).ok_or(SpcAddrErr::Malformed)?;
    if raw > u64::from(SnesCpu::Spc700.mask()) {
        return Err(SpcAddrErr::OutOfRange(raw));
    }
    u32::try_from(raw).map_err(|_| SpcAddrErr::Malformed)
}
