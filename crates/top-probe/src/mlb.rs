// SPDX-License-Identifier: MPL-2.0
//! Mesen `.mlb` label files, read and written without loss of rows.
//!
//! One UTF-8 row holds `space:address:label` or `space:address:label:comment`.
//! This module knows the text only. [`crate::symbols::QualifiedSymbols`] binds
//! the offsets to a debugger mapping.
//!
//! 1. `space` is a memory type. Types ending in `Memory` are CPU buses and
//!    count bus addresses. Others count bytes from the start of one storage
//!    block, without any file header \[1]\[2]. Older files use short names such
//!    as `P`, which mean the same as the current long names \[2].
//! 2. `address` is hexadecimal without a prefix. `first-last` is an inclusive
//!    range \[1]\[2].
//! 3. A label uses ASCII letters, digits, `_` and `@`, and does not start with
//!    a digit. It can be empty when the row has a comment \[2].
//! 4. The comment is the rest of the row, colons included. The two characters
//!    `\n` stand for a line break. The format has no escape for the backslash,
//!    so a comment cannot contain those two characters literally \[2].
//! 5. Mesen keeps one label for each address. This module keeps aliases as
//!    separate rows, so Mesen itself can drop some of them on import \[2].
//!
//! Local policy: a memory type outside Mesen's list is kept by name. Blank
//! rows and rows starting with `#` or `;` are ignored, as in the NES sidecar
//! importer. Every other invalid row fails the whole file with its line number.
//!
//! References (behaviour is `single-source (Mesen2)` where only \[2] is cited):
//! - \[1] Mesen label files: <https://www.mesen.ca/docs/debugging/debuggerintegration.html#mesen-label-files-mlb>
//! - \[2] `ref: Mesen2@b9fa69dd:UI/Debugger/Labels/CodeLabel.cs:32-177`,
//!   `ref: Mesen2@b9fa69dd:UI/Debugger/Labels/LabelManager.cs:18`

pub mod md;

use alloc::{
    collections::BTreeSet,
    string::{String, ToString},
    vec::Vec,
};
use core::fmt::{self, Write};

/// Maximum accepted file size in bytes.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
/// Maximum accepted number of label rows.
pub const MAX_LABELS: usize = 65_536;
const MAX_SPACE_BYTES: usize = 64;
const MAX_NAME_BYTES: usize = 1024;

/// One row. The field order is the export order.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct MlbLabel {
    /// Memory type under its current long name.
    pub space: String,
    pub first: u32,
    /// Inclusive. Equal to `first` for a single address.
    pub last: u32,
    pub name: Option<String>,
    /// Decoded text, with real line breaks.
    pub comment: Option<String>,
}

/// The first invalid row, counted from 1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MlbError {
    pub line: usize,
    pub message: &'static str,
}

impl fmt::Display for MlbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.line, self.message)
    }
}

/// The current long name of a memory type, or `None` if it cannot be one.
#[must_use]
pub fn space_name(text: &str) -> Option<&str> {
    Some(match text {
        "G" => "NesMemory",
        "R" => "NesInternalRam",
        "P" => "NesPrgRom",
        "S" => "NesSaveRam",
        "W" => "NesWorkRam",
        "REG" => "SnesRegister",
        "PRG" => "SnesPrgRom",
        "SAVE" => "SnesSaveRam",
        "WORK" => "SnesWorkRam",
        "IRAM" => "Sa1InternalRam",
        "SPCRAM" => "SpcRam",
        "SPCROM" => "SpcRom",
        "PSRAM" => "BsxPsRam",
        "MPACK" => "BsxMemoryPack",
        "DSPPRG" => "DspProgramRom",
        "GBPRG" => "GbPrgRom",
        "GBWRAM" => "GbWorkRam",
        "GBSRAM" => "GbCartRam",
        "GBHRAM" => "GbHighRam",
        "GBBOOT" => "GbBootRom",
        "GBREG" => "GameboyMemory",
        _ => {
            let valid = text.len() <= MAX_SPACE_BYTES
                && text.starts_with(|c: char| c.is_ascii_alphabetic())
                && text.bytes().all(|c| c.is_ascii_alphanumeric());
            return valid.then_some(text);
        }
    })
}

/// Whether the offsets of a memory type (long name) are CPU bus addresses.
#[must_use]
pub fn is_bus(space: &str) -> bool {
    space.ends_with("Memory")
}

/// Whether a label can be stored in the format.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    name.len() <= MAX_NAME_BYTES
        && name.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '_' | '@'))
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'@'))
}

fn hex(text: &str) -> Option<u32> {
    // from_str_radix alone would accept a leading sign.
    text.bytes()
        .all(|c| c.is_ascii_hexdigit())
        .then(|| u32::from_str_radix(text, 16).ok())
        .flatten()
}

fn row(text: &str) -> Result<MlbLabel, &'static str> {
    let mut fields = text.splitn(4, ':');
    let (Some(space), Some(range), Some(name)) = (fields.next(), fields.next(), fields.next())
    else {
        return Err("expected space:address:label");
    };
    let space = space_name(space).ok_or("invalid memory type")?;
    let (first, last) = range.split_once('-').unwrap_or((range, range));
    let (Some(first), Some(last)) = (hex(first), hex(last)) else {
        return Err("invalid address");
    };
    if last < first {
        return Err("range ends before it starts");
    }
    if !name.is_empty() && !valid_name(name) {
        return Err("invalid label");
    }
    let comment = fields
        .next()
        .map(|comment| comment.replace("\\n", "\n"))
        .filter(|comment| !comment.trim().is_empty());
    if name.is_empty() && comment.is_none() {
        return Err("missing label and comment");
    }
    Ok(MlbLabel {
        space: space.into(),
        first,
        last,
        name: (!name.is_empty()).then(|| name.into()),
        comment,
    })
}

/// Read every row in file order.
///
/// # Errors
/// The first malformed row, or the row that exceeds a size limit.
pub fn parse(text: &str) -> Result<Vec<MlbLabel>, MlbError> {
    if text.len() > MAX_BYTES {
        return Err(MlbError {
            line: 1,
            message: "label file exceeds 4 MiB",
        });
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut labels = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let error = |message| MlbError {
            line: index + 1,
            message,
        };
        if line.chars().any(|c| c.is_control() && c != '\t') {
            return Err(error("invalid control character"));
        }
        if line.trim().is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        let label = row(line).map_err(error)?;
        if labels.len() == MAX_LABELS {
            return Err(error("too many labels"));
        }
        labels.push(label);
    }
    Ok(labels)
}

fn check(label: &MlbLabel) -> Result<(), &'static str> {
    if space_name(&label.space) != Some(label.space.as_str()) {
        return Err("invalid memory type");
    }
    if label.last < label.first {
        return Err("range ends before it starts");
    }
    if label.name.as_deref().is_some_and(|name| !valid_name(name)) {
        return Err("invalid label");
    }
    match label.comment.as_deref() {
        None if label.name.is_none() => Err("missing label and comment"),
        Some(comment) if comment.trim().is_empty() => Err("blank comment"),
        Some(comment) if comment.contains("\\n") => {
            Err("comment contains a literal \\n, which the format cannot store")
        }
        Some(comment)
            if comment
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\t' | '\n')) =>
        {
            Err("comment contains a control character")
        }
        _ => Ok(()),
    }
}

/// Write canonical text: rows sorted by memory type, range, label and comment,
/// without duplicates, with uppercase addresses and LF line ends. The result
/// depends only on the set of labels, and [`parse`] returns that same set.
///
/// # Errors
/// A label that the format cannot represent.
pub fn write<'a>(labels: impl IntoIterator<Item = &'a MlbLabel>) -> Result<String, String> {
    let labels: BTreeSet<&MlbLabel> = labels.into_iter().collect();
    let mut text = String::new();
    for label in labels {
        check(label).map_err(ToString::to_string)?;
        // Writing to a String cannot fail.
        let _ = write!(text, "{}:{:04X}", label.space, label.first);
        if label.last != label.first {
            let _ = write!(text, "-{:04X}", label.last);
        }
        text.push(':');
        text.push_str(label.name.as_deref().unwrap_or_default());
        if let Some(comment) = &label.comment {
            text.push(':');
            text.push_str(&comment.replace('\n', "\\n"));
        }
        text.push('\n');
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(space: &str, first: u32, last: u32, name: &str, comment: &str) -> MlbLabel {
        MlbLabel {
            space: space.into(),
            first,
            last,
            name: (!name.is_empty()).then(|| name.into()),
            comment: (!comment.is_empty()).then(|| comment.into()),
        }
    }

    #[test]
    fn canonical_text_round_trips_exactly() {
        let text = "GbPrgRom:0150:Main\n\
                    NesInternalRam:0200-02FF:ShadowOam:Staging: \\nsecond line \n\
                    NesMemory:4015::APU status\n\
                    NesPrgRom:0000:Reset\n\
                    NesPrgRom:0000:Reset2:alias\n\
                    NesPrgRom:12345:@far_1\n";
        let labels = parse(text).unwrap();
        assert_eq!(labels.len(), 6);
        assert_eq!(
            labels[1],
            label(
                "NesInternalRam",
                0x200,
                0x2ff,
                "ShadowOam",
                "Staging: \nsecond line "
            )
        );
        assert_eq!(
            labels[2],
            label("NesMemory", 0x4015, 0x4015, "", "APU status")
        );
        assert_eq!(write(&labels).unwrap(), text);
    }

    #[test]
    fn output_depends_only_on_the_set_of_labels() {
        let mut labels = [
            label("NesPrgRom", 0x10, 0x10, "b", ""),
            label("NesPrgRom", 0x10, 0x1f, "a", ""),
            label("NesPrgRom", 0x10, 0x10, "a", "note"),
            label("NesPrgRom", 0x9, 0x9, "z", ""),
            label("GbPrgRom", 0xffff_ffff, 0xffff_ffff, "last", ""),
            label("NesPrgRom", 0x10, 0x10, "b", ""),
        ];
        let expected = "GbPrgRom:FFFFFFFF:last\nNesPrgRom:0009:z\nNesPrgRom:0010:a:note\n\
                        NesPrgRom:0010:b\nNesPrgRom:0010-001F:a\n";
        assert_eq!(write(&labels).unwrap(), expected);
        labels.reverse();
        assert_eq!(write(&labels).unwrap(), expected);
        assert_eq!(write(&parse(expected).unwrap()).unwrap(), expected);
    }

    #[test]
    fn legacy_types_and_loose_layout_normalize() {
        let text = "\u{feff}# note\r\n\r\n; note\r\nP:a:Reset:hi\r\nR:20-20:Temp: \\n \r\nPRG:8:Boot\r\nMdRam:0:x";
        assert_eq!(
            write(&parse(text).unwrap()).unwrap(),
            "MdRam:0000:x\nNesInternalRam:0020:Temp\nNesPrgRom:000A:Reset:hi\nSnesPrgRom:0008:Boot\n"
        );
        assert!(is_bus("NesMemory"));
        assert!(!is_bus("BsxMemoryPack"));
    }

    #[test]
    fn invalid_rows_report_their_line() {
        for (bad, message) in [
            ("P:10", "expected space:address:label"),
            (":10:x", "invalid memory type"),
            ("Nes Rom:10:x", "invalid memory type"),
            ("P::x", "invalid address"),
            ("P:$10:x", "invalid address"),
            ("P:+10:x", "invalid address"),
            ("P:100000000:x", "invalid address"),
            ("P:10-:x", "invalid address"),
            ("P:10-20-30:x", "invalid address"),
            ("P:20-10:x", "range ends before it starts"),
            ("P:10:1x", "invalid label"),
            ("P:10:.local", "invalid label"),
            ("P:10:a b", "invalid label"),
            ("P:10:", "missing label and comment"),
            ("P:10:: ", "missing label and comment"),
            ("P:10::\\n", "missing label and comment"),
            ("P:10:x:a\u{1}b", "invalid control character"),
        ] {
            let text = alloc::format!("P:0:Good\n# skipped\n{bad}\nP:1:After");
            assert_eq!(parse(&text), Err(MlbError { line: 3, message }), "{bad}");
        }
        assert_eq!(
            parse("P:0:a\nbad").unwrap_err().to_string(),
            "2: expected space:address:label"
        );
    }

    #[test]
    fn backslashes_survive_unless_the_format_is_ambiguous() {
        for comment in ["C:\\temp", "\\", "end\\\nnext", "tab\there", "\\\\server"] {
            let labels = [label("NesPrgRom", 0, 0, "x", comment)];
            assert_eq!(
                parse(&write(&labels).unwrap()).unwrap(),
                labels,
                "{comment}"
            );
        }
        for comment in ["C:\\new", "a\rb", "\n", "\0"] {
            let labels = [label("NesPrgRom", 0, 0, "x", comment)];
            assert!(write(&labels).is_err(), "{comment:?}");
        }
    }

    #[test]
    fn unrepresentable_labels_are_refused() {
        for bad in [
            label("P", 0, 0, "x", ""),
            label("Nes:Rom", 0, 0, "x", ""),
            label("NesPrgRom", 1, 0, "x", ""),
            label("NesPrgRom", 0, 0, "a:b", ""),
            label("NesPrgRom", 0, 0, "", ""),
        ] {
            assert!(write([&bad]).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn size_limits_hold() {
        let rows = "P:0:x\n".repeat(MAX_LABELS);
        assert_eq!(parse(&rows).unwrap().len(), MAX_LABELS);
        assert_eq!(parse(&(rows + "P:0:x")).unwrap_err().line, MAX_LABELS + 1);
        assert!(parse(&" ".repeat(MAX_BYTES + 1)).is_err());
    }
}
