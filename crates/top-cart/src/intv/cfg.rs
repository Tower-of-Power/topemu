// SPDX-License-Identifier: MPL-2.0
//! The text description that accompanies a plain Intellivision image.
//!
//! ```text
//! [mapping]                     ; image words, hexadecimal, `$` optional
//! $0000 - $1FFF = $5000         ; words 0..=1FFF at address 5000
//! $2000 - $2FFF = $F000 PAGE 1  ; page 1 of the page-switched segment F
//! [memattr]
//! $D000 - $D3FF = RAM 8         ; also ROM and WOM, 8 or 16 bits
//! [vars]
//! name = value
//! ```
//!
//! `;` starts a comment. Unknown sections are skipped: other programs keep
//! their settings there. `[preload]` and `[bankswitch]` describe Intellicart
//! programs, which need the `.rom` form; they are refused rather than
//! ignored.

use alloc::{string::String, vec::Vec};

use super::{
    JLP_MAX_FLASH_SECTORS, JlpConfig, JlpMode, MapDescription, RamRange, RomSegment, Width,
};

/// Longest description accepted, in bytes.
pub const MAX_BYTES: usize = 1 << 18;
/// Most ranges and variables accepted.
pub const MAX_ENTRIES: usize = 1024;

/// A description read from text.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Cfg {
    /// The map, with JLP board variables from `[vars]` applied to its
    /// [`super::Features`].
    pub map: MapDescription,
    /// The `[vars]` section, names and values as written.
    pub vars: Vec<(String, String)>,
}

/// Why a description is refused. Lines count from 1.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum CfgError {
    /// Longer than [`MAX_BYTES`] or more than [`MAX_ENTRIES`] entries.
    TooLarge,
    /// The line does not follow the form of its section.
    Malformed { line: usize },
    /// The range ends before it starts or leaves the address space.
    BadRange { line: usize },
    /// `[preload]` or `[bankswitch]` with content.
    Unsupported { line: usize },
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Mapping,
    Attributes,
    Variables,
    Intellicart,
    Other,
}

fn section(name: &str) -> Section {
    let is = |known: &str| name.eq_ignore_ascii_case(known);
    if is("mapping") {
        Section::Mapping
    } else if is("memattr") {
        Section::Attributes
    } else if is("vars") {
        Section::Variables
    } else if is("preload") || is("bankswitch") {
        Section::Intellicart
    } else {
        Section::Other
    }
}

/// Reads a description. The caller still checks the map against the image
/// ([`MapDescription::validate`]).
///
/// # Errors
/// Returns the first [`CfgError`] found.
pub fn parse(bytes: &[u8]) -> Result<Cfg, CfgError> {
    if bytes.len() > MAX_BYTES {
        return Err(CfgError::TooLarge);
    }
    let mut cfg = Cfg::default();
    let mut current = Section::Other;
    let mut entries = 0;
    let mut jlp_mode: Option<JlpMode> = None;
    let mut jlp_flash: u16 = 0;
    for (index, raw) in bytes.split(|byte| *byte == b'\n').enumerate() {
        let line = index + 1;
        let content = raw.split(|byte| *byte == b';').next().unwrap_or(&[]);
        let text = String::from_utf8_lossy(content);
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        if let Some(rest) = text.strip_prefix('[') {
            let name = rest.strip_suffix(']').ok_or(CfgError::Malformed { line })?;
            current = section(name.trim());
            continue;
        }
        if current == Section::Other {
            continue;
        }
        entries += 1;
        if entries > MAX_ENTRIES {
            return Err(CfgError::TooLarge);
        }
        match current {
            Section::Mapping => cfg.map.rom.push(mapping(text, line)?),
            Section::Attributes => cfg.map.ram.extend(attribute(text, line)?),
            Section::Variables => {
                let (name, value) = text.split_once('=').ok_or(CfgError::Malformed { line })?;
                let name = name.trim();
                let value = value.trim().trim_matches('"');
                if name.eq_ignore_ascii_case("jlp") || name.eq_ignore_ascii_case("jlp_accel") {
                    let raw = var_u32(value).ok_or(CfgError::Malformed { line })?;
                    let mode = u16::try_from(raw)
                        .ok()
                        .and_then(JlpMode::from_var)
                        .ok_or(CfgError::Malformed { line })?;
                    jlp_mode = Some(mode);
                } else if name.eq_ignore_ascii_case("jlp_flash")
                    || name.eq_ignore_ascii_case("jlpflash")
                {
                    let raw = var_u32(value).ok_or(CfgError::Malformed { line })?;
                    let sectors = u16::try_from(raw)
                        .ok()
                        .filter(|&count| count <= JLP_MAX_FLASH_SECTORS)
                        .ok_or(CfgError::BadRange { line })?;
                    jlp_flash = sectors;
                }
                cfg.vars.push((String::from(name), String::from(value)));
            }
            Section::Intellicart => return Err(CfgError::Unsupported { line }),
            Section::Other => {}
        }
    }
    let mode = match jlp_mode {
        Some(mode) => mode,
        None if jlp_flash > 0 => JlpMode::SwitchableOn,
        None => JlpMode::Disabled,
    };
    cfg.map.features.jlp = JlpConfig {
        mode,
        flash_sectors: jlp_flash,
    };
    Ok(cfg)
}

/// Parses an unsigned integer in `[vars]`: decimal by default, or hexadecimal
/// with `$`, `0x` or `0X` prefix.
fn var_u32(text: &str) -> Option<u32> {
    let digits = text.trim();
    if digits.starts_with('+') {
        return None;
    }
    if let Some(hex) = digits
        .strip_prefix('$')
        .or_else(|| digits.strip_prefix("0x"))
        .or_else(|| digits.strip_prefix("0X"))
    {
        if hex.starts_with('+') {
            return None;
        }
        u32::from_str_radix(hex, 16).ok()
    } else {
        digits.parse::<u32>().ok()
    }
}

fn number(text: &str) -> Option<u32> {
    let digits = text.trim();
    let digits = digits.strip_prefix('$').unwrap_or(digits);
    // `from_str_radix` would take a sign.
    if digits.starts_with('+') {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

/// `first - last = rest`.
fn range(text: &str, line: usize) -> Result<(u32, u32, &str), CfgError> {
    let malformed = CfgError::Malformed { line };
    let (span, rest) = text.split_once('=').ok_or(malformed)?;
    let (first, last) = span.split_once('-').ok_or(malformed)?;
    let first = number(first).ok_or(malformed)?;
    let last = number(last).ok_or(malformed)?;
    if last < first {
        return Err(CfgError::BadRange { line });
    }
    Ok((first, last, rest.trim()))
}

fn mapping(text: &str, line: usize) -> Result<RomSegment, CfgError> {
    let malformed = CfgError::Malformed { line };
    let bad_range = CfgError::BadRange { line };
    let (first, last, target) = range(text, line)?;
    let mut words = target.split_whitespace();
    let start = words.next().and_then(number).ok_or(malformed)?;
    let page = match (words.next(), words.next(), words.next()) {
        (None, _, _) => None,
        (Some(keyword), Some(page), None) if keyword.eq_ignore_ascii_case("page") => {
            let page = number(page).and_then(|page| u8::try_from(page).ok());
            Some(page.filter(|page| *page < 16).ok_or(malformed)?)
        }
        _ => return Err(malformed),
    };
    let end = start.checked_add(last - first).ok_or(bad_range)?;
    Ok(RomSegment {
        image_offset: first,
        start: u16::try_from(start).map_err(|_| bad_range)?,
        end: u16::try_from(end).map_err(|_| bad_range)?,
        width: Width::Sixteen,
        page,
    })
}

/// A memory range. Only RAM changes what the cartridge answers: `ROM` adds
/// no content, and nothing can read back what `WOM` stores.
fn attribute(text: &str, line: usize) -> Result<Option<RamRange>, CfgError> {
    let malformed = CfgError::Malformed { line };
    let bad_range = CfgError::BadRange { line };
    let (first, last, kind) = range(text, line)?;
    let mut words = kind.split_whitespace();
    let (Some(kind), Some(width), None) = (words.next(), words.next(), words.next()) else {
        return Err(malformed);
    };
    let width = match width {
        "8" => Width::Eight,
        "10" => Width::Ten,
        "16" => Width::Sixteen,
        _ => return Err(malformed),
    };
    let range = RamRange {
        start: u16::try_from(first).map_err(|_| bad_range)?,
        end: u16::try_from(last).map_err(|_| bad_range)?,
        width,
    };
    if kind.eq_ignore_ascii_case("ram") {
        Ok(Some(range))
    } else if kind.eq_ignore_ascii_case("rom") || kind.eq_ignore_ascii_case("wom") {
        Ok(None)
    } else {
        Err(malformed)
    }
}
