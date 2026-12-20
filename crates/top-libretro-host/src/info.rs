// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust parser for libretro `.info` metadata files.
//!
//! Libretro `.info` files use `key = "value"` (or unquoted `key = value`) lines
//! with `#` comments, optional UTF-8 BOM, `LF` or `CRLF` line endings,
//! pipe-delimited lists (`supported_extensions`, `database`), and indexed
//! firmware declarations (`firmware_count`, `firmwareN_desc`, `firmwareN_path`,
//! `firmwareN_opt`). Unknown keys are ignored without error.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

/// Upper bound on indexed firmware entries accepted from a `.info` file so
/// malformed or hostile `firmware_count` values cannot cause excessive
/// allocation.
const MAX_FIRMWARE_COUNT: usize = 256;

/// One firmware or BIOS requirement declared by `firmwareN_{desc,path,opt}` in
/// a libretro `.info` file.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FirmwareSpec {
    pub desc: String,
    pub path: String,
    pub optional: bool,
}

/// Parsed metadata from a libretro `.info` file.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CoreInfoFile {
    pub display_name: Option<String>,
    pub display_version: Option<String>,
    pub corename: Option<String>,
    pub systemname: Option<String>,
    pub systemid: Option<String>,
    pub manufacturer: Option<String>,
    pub categories: Option<String>,
    pub authors: Option<String>,
    pub license: Option<String>,
    pub supported_extensions: Vec<String>,
    pub supports_no_game: Option<bool>,
    pub need_fullpath: Option<bool>,
    pub block_extract: Option<bool>,
    pub savestate: Option<bool>,
    pub savestate_features: Option<String>,
    pub cheats: Option<bool>,
    pub input_descriptors: Option<bool>,
    pub memory_descriptors: Option<bool>,
    pub libretro_saves: Option<bool>,
    pub core_options: Option<bool>,
    pub firmware: Vec<FirmwareSpec>,
    pub notes: Option<String>,
    pub database: Vec<String>,
}

impl CoreInfoFile {
    /// Parse libretro `.info` text into a [`CoreInfoFile`].
    ///
    /// Handles an optional leading UTF-8 BOM, `CRLF` and `LF` line endings,
    /// `#` comments, double-quoted strings with escapes, unquoted values with
    /// trailing inline `#` comments, pipe-delimited lists, and out-of-order
    /// `firmwareN_*` keys. Malformed lines and unknown keys are ignored.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut info = Self::default();
        let mut firmware_count: Option<usize> = None;
        let mut firmware_entries: BTreeMap<usize, FirmwareSpec> = BTreeMap::new();

        let body = text.strip_prefix('\u{feff}').unwrap_or(text);
        for line in body.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((raw_key, raw_value)) = trimmed.split_once('=') else {
                continue;
            };
            let key = raw_key.trim();
            if key.is_empty() {
                continue;
            }
            let value = parse_value(raw_value.trim());
            apply_field(
                &mut info,
                &mut firmware_count,
                &mut firmware_entries,
                key,
                value,
            );
        }

        let limit = firmware_count.unwrap_or(MAX_FIRMWARE_COUNT);
        info.firmware = firmware_entries
            .into_iter()
            .filter(|(idx, spec)| *idx < limit && (!spec.desc.is_empty() || !spec.path.is_empty()))
            .map(|(_, spec)| spec)
            .collect();

        info
    }

    /// Read and parse a `.info` file from disk.
    ///
    /// # Errors
    /// Returns any I/O error raised while reading `path` as UTF-8 text.
    pub fn load(path: &Path) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        Ok(Self::parse(&text))
    }
}

fn apply_field(
    info: &mut CoreInfoFile,
    firmware_count: &mut Option<usize>,
    firmware_entries: &mut BTreeMap<usize, FirmwareSpec>,
    key: &str,
    value: String,
) {
    match key {
        "display_name" => info.display_name = non_empty(value),
        "display_version" => info.display_version = non_empty(value),
        "corename" => info.corename = non_empty(value),
        "systemname" => info.systemname = non_empty(value),
        "systemid" => info.systemid = non_empty(value),
        "manufacturer" => info.manufacturer = non_empty(value),
        "categories" => info.categories = non_empty(value),
        "authors" => info.authors = non_empty(value),
        "license" => info.license = non_empty(value),
        "supported_extensions" => info.supported_extensions = parse_extensions(&value),
        "supports_no_game" => info.supports_no_game = parse_bool(&value),
        "need_fullpath" | "needs_fullpath" => info.need_fullpath = parse_bool(&value),
        "block_extract" => info.block_extract = parse_bool(&value),
        "savestate" => info.savestate = parse_bool(&value),
        "savestate_features" => info.savestate_features = non_empty(value),
        "cheats" => info.cheats = parse_bool(&value),
        "input_descriptors" => info.input_descriptors = parse_bool(&value),
        "memory_descriptors" => info.memory_descriptors = parse_bool(&value),
        "libretro_saves" => info.libretro_saves = parse_bool(&value),
        "core_options" => info.core_options = parse_bool(&value),
        "notes" => info.notes = non_empty(value),
        "database" => info.database = parse_pipe_list(&value),
        "firmware_count" => {
            *firmware_count = value
                .trim()
                .parse::<usize>()
                .ok()
                .map(|count| count.min(MAX_FIRMWARE_COUNT));
        }
        _ => {
            if let Some((idx, field)) = parse_firmware_key(key) {
                let entry = firmware_entries.entry(idx).or_default();
                match field {
                    "desc" => entry.desc = value,
                    "path" => entry.path = value,
                    "opt" => {
                        if let Some(opt) = parse_bool(&value) {
                            entry.optional = opt;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn non_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

fn parse_value(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix('"') {
        let mut out = String::with_capacity(rest.len());
        let mut chars = rest.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => {
                        out.push('\\');
                        break;
                    }
                },
                '"' => break,
                other => out.push(other),
            }
        }
        out
    } else {
        raw.split_once('#')
            .map_or(raw, |(head, _)| head)
            .trim()
            .to_owned()
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("true") || trimmed == "1" || trimmed.eq_ignore_ascii_case("yes")
    {
        Some(true)
    } else if trimmed.eq_ignore_ascii_case("false")
        || trimmed == "0"
        || trimmed.eq_ignore_ascii_case("no")
    {
        Some(false)
    } else {
        None
    }
}

fn parse_extensions(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in value.split('|') {
        let stripped = part.trim().trim_start_matches('.').trim();
        if stripped.is_empty() {
            continue;
        }
        let normalized = stripped.to_ascii_lowercase();
        if !out.contains(&normalized) {
            out.push(normalized);
        }
    }
    out
}

fn parse_pipe_list(value: &str) -> Vec<String> {
    value
        .split('|')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

fn parse_firmware_key(key: &str) -> Option<(usize, &str)> {
    let rest = key.strip_prefix("firmware")?;
    let (idx_str, suffix) = rest.split_once('_')?;
    if idx_str.is_empty() || !idx_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let idx = idx_str.parse::<usize>().ok()?;
    if idx >= MAX_FIRMWARE_COUNT {
        return None;
    }
    match suffix {
        "desc" | "path" | "opt" => Some((idx, suffix)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_info_fields_and_ignores_unknown_keys() {
        let sample = r#"
# Software Information
display_name = "SNK - Neo Geo AES / MVS (TopEmu)"
display_version = "0.0.32-dev"
authors = "Tower of Power"
supported_extensions = ".ZIP | neo | .BIN | zip | ."
corename = "TopEmu"
categories = "Emulator"
license = "MPL-2.0"
permissions = ""
database = "SNK - Neo Geo | SNK - Neo Geo CD"

# Hardware Information
manufacturer = "SNK"
systemname = "Neo Geo AES / MVS"
systemid = "neo_geo"

# Features
savestate = "true"
savestate_features = "deterministic"
cheats = "false"
input_descriptors = "yes"
memory_descriptors = "1"
libretro_saves = "no"
core_options = "0"
supports_no_game = "TRUE"
needs_fullpath = "False"
block_extract = "Yes"
is_experimental = "true"
unknown_future_flag = "ignored"
notes = "Line 1\nLine 2 with \"quotes\" and \\slash\\ and\ttab"
"#;

        let parsed = CoreInfoFile::parse(sample);
        assert_eq!(
            parsed.display_name.as_deref(),
            Some("SNK - Neo Geo AES / MVS (TopEmu)")
        );
        assert_eq!(parsed.display_version.as_deref(), Some("0.0.32-dev"));
        assert_eq!(parsed.authors.as_deref(), Some("Tower of Power"));
        assert_eq!(parsed.supported_extensions, vec!["zip", "neo", "bin"]);
        assert_eq!(parsed.corename.as_deref(), Some("TopEmu"));
        assert_eq!(parsed.categories.as_deref(), Some("Emulator"));
        assert_eq!(parsed.license.as_deref(), Some("MPL-2.0"));
        assert_eq!(parsed.database, vec!["SNK - Neo Geo", "SNK - Neo Geo CD"]);
        assert_eq!(parsed.manufacturer.as_deref(), Some("SNK"));
        assert_eq!(parsed.systemname.as_deref(), Some("Neo Geo AES / MVS"));
        assert_eq!(parsed.systemid.as_deref(), Some("neo_geo"));
        assert_eq!(parsed.savestate, Some(true));
        assert_eq!(parsed.savestate_features.as_deref(), Some("deterministic"));
        assert_eq!(parsed.cheats, Some(false));
        assert_eq!(parsed.input_descriptors, Some(true));
        assert_eq!(parsed.memory_descriptors, Some(true));
        assert_eq!(parsed.libretro_saves, Some(false));
        assert_eq!(parsed.core_options, Some(false));
        assert_eq!(parsed.supports_no_game, Some(true));
        assert_eq!(parsed.need_fullpath, Some(false));
        assert_eq!(parsed.block_extract, Some(true));
        assert_eq!(
            parsed.notes.as_deref(),
            Some("Line 1\nLine 2 with \"quotes\" and \\slash\\ and\ttab")
        );
    }

    #[test]
    fn handles_bom_crlf_unquoted_values_and_inline_comments() {
        let sample = "\u{feff}display_name = Example Core # inline comment\r\n\
                      corename = \"Core # Not A Comment\" # trailing comment\r\n\
                      need_fullpath = 1 # numeric true\r\n\
                      supports_no_game = no\r\n\
                      # full comment line\r\n\
                      malformed_line_without_equals\r\n\
                      = missing_key\r\n";

        let parsed = CoreInfoFile::parse(sample);
        assert_eq!(parsed.display_name.as_deref(), Some("Example Core"));
        assert_eq!(parsed.corename.as_deref(), Some("Core # Not A Comment"));
        assert_eq!(parsed.need_fullpath, Some(true));
        assert_eq!(parsed.supports_no_game, Some(false));
    }

    #[test]
    fn parses_out_of_order_firmware_and_caps_malformed_count() {
        let sample = r#"
firmware2_path = "sm1.sm1"
firmware2_desc = "MVS Z80 ROM"
firmware2_opt = "true"
firmware0_desc = "Y-zoom table"
firmware0_path = "000-lo.lo"
firmware0_opt = "false"
firmware1_opt = "true"
firmware_count = 3
"#;
        let parsed = CoreInfoFile::parse(sample);
        assert_eq!(
            parsed.firmware,
            vec![
                FirmwareSpec {
                    desc: String::from("Y-zoom table"),
                    path: String::from("000-lo.lo"),
                    optional: false,
                },
                FirmwareSpec {
                    desc: String::from("MVS Z80 ROM"),
                    path: String::from("sm1.sm1"),
                    optional: true,
                },
            ]
        );

        let huge_count = r#"
firmware_count = 999999999999
firmware0_path = "bios.bin"
firmware0_desc = "BIOS"
firmware300_path = "beyond-cap.bin"
"#;
        let parsed_capped = CoreInfoFile::parse(huge_count);
        assert_eq!(
            parsed_capped.firmware,
            vec![FirmwareSpec {
                desc: String::from("BIOS"),
                path: String::from("bios.bin"),
                optional: false,
            }]
        );
    }

    #[test]
    fn firmware_count_limits_entries_and_handles_load_from_disk() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let path = dir.path().join("sample_libretro.info");
        let text = "display_name = \"Disk Core\"\n\
                    firmware_count = 1\n\
                    firmware0_path = \"a.bin\"\n\
                    firmware1_path = \"b.bin\"\n";
        fs::write(&path, text).expect("write info file");

        let parsed = CoreInfoFile::load(&path).expect("load info file");
        assert_eq!(parsed.display_name.as_deref(), Some("Disk Core"));
        assert_eq!(
            parsed.firmware,
            vec![FirmwareSpec {
                desc: String::new(),
                path: String::from("a.bin"),
                optional: false,
            }]
        );

        let missing = CoreInfoFile::load(&dir.path().join("does_not_exist.info"));
        assert!(missing.is_err());
    }

    #[test]
    fn handles_unclosed_quotes_and_invalid_booleans_gracefully() {
        let sample = "display_name = \"Unclosed quote\n\
                      savestate = \"maybe\"\n\
                      database = \" | First | | Second | \"\n\
                      supported_extensions = \" | . | \"\n";
        let parsed = CoreInfoFile::parse(sample);
        assert_eq!(parsed.display_name.as_deref(), Some("Unclosed quote"));
        assert_eq!(parsed.savestate, None);
        assert_eq!(parsed.database, vec!["First", "Second"]);
        assert!(parsed.supported_extensions.is_empty());
    }
}
