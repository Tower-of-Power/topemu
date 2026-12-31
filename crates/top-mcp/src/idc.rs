// SPDX-License-Identifier: MPL-2.0
//! IDC writer for a segment map and its marks. IDC is a program that IDA
//! runs with the user's rights, so nothing a file supplied may reach it as
//! code.
//!
//! 1. File text appears in one kind of place: a string literal made by
//!    [`literal`]. It leaves only printable ASCII, escapes the quote and the
//!    backslash, and spells everything else as a code point. It never
//!    reaches an identifier, a source comment, a format string or an
//!    expression.
//! 2. A name must also pass [`identifier`]. A refused or repeated name
//!    becomes a comment, so the spelling is not lost.
//! 3. Every address is checked against its segment here, and again by the
//!    script in the open database.
//! 4. The script checks all ranges before it changes any of them. It keeps
//!    existing names, items and comments, so it can run again once the bytes
//!    are loaded. It never carries or patches a byte.
//!
//! A segmented view needs its own linear range. Its selector holds the
//! distance, so IDA still shows the CPU address.

use std::{collections::BTreeSet, fmt::Write};

use top_host_api::{DebugError, MdSegment};

use crate::{Result, recipe::Marks};

/// Longest text of one literal, before escapes.
const MAX_TEXT: usize = 256;
const MAX_NAME: usize = 200;
/// Statements of one function. IDC compiles very long bodies slowly.
const BODY: usize = 200;
/// Overlays start at an aligned distance, which a selector counts in
/// paragraphs of 16 bytes.
const ALIGN: u64 = 0x1_0000;
const FIRST_SELECTOR: usize = 0x1000;

const RUNTIME: &str = r#"#include <idc.idc>

static topemu_check(first, last, name, overlay) {
  auto start, next;
  start = get_segm_start(first);
  if (start == BADADDR) {
    next = get_next_seg(first);
    return next == BADADDR || next >= last;
  }
  if (get_segm_end(first) < last) return 0;
  return overlay == 0 || get_segm_name(start) == name;
}

static topemu_make(first, last, name, selector, paragraph, wide, access) {
  if (get_segm_start(first) != BADADDR) return 1;
  if (selector != 0) set_selector(selector, paragraph);
  if (!add_segm_ex(first, last, selector, wide, saRelByte, scPub, ADDSEG_NOSREG | ADDSEG_SPARSE)) {
    msg("TopEmu could not create the segment %s.\n", name);
    return 0;
  }
  set_segm_name(first, name);
  if (access & 1) set_segm_class(first, "CODE");
  else set_segm_class(first, "DATA");
  set_segm_attr(first, SEGATTR_PERM, access);
  return 1;
}

static topemu_inside(ea, first, last) {
  return ea >= first && ea < last && get_segm_start(ea) != BADADDR;
}

/* Loaded and still undefined. */
static topemu_fresh(ea) {
  return (get_full_flags(ea) & 0x700) == 0x100;
}

static topemu_code(ea, first, last) {
  if (topemu_inside(ea, first, last) && topemu_fresh(ea)) create_insn(ea);
}

static topemu_data(ea, count, first, last) {
  auto at;
  if (!topemu_inside(ea, first, last) || count > last - ea) return;
  for (at = ea; at < ea + count; at = at + 1) {
    if (!topemu_fresh(at)) return;
  }
  create_byte(ea);
  if (count > 1) make_array(ea, count);
}

static topemu_name(ea, first, last, name) {
  if (!topemu_inside(ea, first, last)) return;
  if ((get_full_flags(ea) & 0xC000) == 0x4000) return;
  set_name(ea, name, SN_CHECK | SN_NOWARN);
}

static topemu_note(ea, first, last, text) {
  if (!topemu_inside(ea, first, last)) return;
  if (get_cmt(ea, 0) == "") set_cmt(ea, text, 0);
}
"#;

/// An IDC string literal, quotes included.
fn literal(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars().take(MAX_TEXT) {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            _ => {
                let _ = write!(out, "<U+{:04X}>", u32::from(c));
            }
        }
    }
    if text.chars().nth(MAX_TEXT).is_some() {
        out.push_str("...");
    }
    out.push('"');
    out
}

fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= MAX_NAME
        && bytes
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        && bytes.all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b'@' | b'?'))
}

/// Linear start of each segment. Default segments keep their CPU address.
fn place(segments: &[MdSegment], space: u64) -> Result<Vec<u64>> {
    let mut cursor = space;
    let mut starts = Vec::with_capacity(segments.len());
    for segment in segments {
        let base = u64::from(segment.address);
        let end = base + u64::from(segment.len);
        if segment.len == 0 || end > space {
            return Err(DebugError::InvalidTarget.into());
        }
        let start = if segment.overlay {
            base + (cursor - base).next_multiple_of(ALIGN)
        } else {
            base
        };
        if segment.overlay {
            cursor = start + u64::from(segment.len);
        }
        // The script also has to load where addresses have 32 bits.
        if cursor > u64::from(u32::MAX) {
            return Err(DebugError::InvalidTarget.into());
        }
        starts.push(start);
    }
    Ok(starts)
}

struct Script<'a> {
    segments: &'a [MdSegment],
    starts: Vec<u64>,
    text: String,
    calls: Vec<String>,
}

impl Script<'_> {
    /// Linear address, and the bounds of its segment for the runtime check.
    fn at(&self, block: usize, address: u32, count: u32) -> Result<(u64, u64, u64)> {
        let (segment, &start) = self
            .segments
            .get(block)
            .zip(self.starts.get(block))
            .ok_or(DebugError::InvalidTarget)?;
        let offset = address
            .checked_sub(segment.address)
            .filter(|&at| at < segment.len && count <= segment.len - at)
            .ok_or(DebugError::InvalidTarget)?;
        let last = start + u64::from(segment.len);
        Ok((start + u64::from(offset), start, last))
    }

    /// Write statements as functions and queue the calls for `main`.
    fn functions(&mut self, stem: &str, lines: &[String], checked: bool) {
        for (index, body) in lines.chunks(BODY).enumerate() {
            let name = format!("topemu_{stem}_{index}");
            let _ = writeln!(self.text, "\nstatic {name}() {{");
            for line in body {
                let _ = writeln!(self.text, "  {line}");
            }
            if checked {
                self.text.push_str("  return 1;\n");
                self.calls.push(format!("if (!{name}()) return;"));
            } else {
                self.calls.push(format!("{name}();"));
            }
            self.text.push_str("}\n");
        }
    }

    fn segments(&mut self, wide: bool) {
        let mut checks = Vec::new();
        let mut makes = Vec::new();
        for (index, (segment, &start)) in self.segments.iter().zip(&self.starts).enumerate() {
            // Session names are `[A-Z0-9_]`. Quote them all the same.
            let name = literal(&segment.name);
            let last = start + u64::from(segment.len);
            let overlay = u8::from(segment.overlay);
            checks.push(format!(
                "if (!topemu_check(0x{start:X}, 0x{last:X}, {name}, {overlay})) {{ \
                 msg(\"TopEmu: %s overlaps an existing segment. Nothing was changed.\\n\", \
                 {name}); return 0; }}"
            ));
            let paragraph = (start - u64::from(segment.address)) / 16;
            let selector = if paragraph == 0 {
                0
            } else {
                FIRST_SELECTOR + index
            };
            let access = 4 | u8::from(segment.write) << 1 | u8::from(segment.execute);
            makes.push(format!(
                "if (!topemu_make(0x{start:X}, 0x{last:X}, {name}, 0x{selector:X}, \
                 0x{paragraph:X}, {}, {access})) return 0;",
                u8::from(wide)
            ));
        }
        self.functions("check", &checks, true);
        self.functions("make", &makes, true);
    }

    fn marks(&mut self, marks: &Marks) -> Result<()> {
        let mut code = Vec::new();
        for &(block, address) in &marks.code {
            let (ea, first, last) = self.at(block, address, 1)?;
            code.push(format!("topemu_code(0x{ea:X}, 0x{first:X}, 0x{last:X});"));
        }
        self.functions("code", &code, false);
        let mut data = Vec::new();
        for &(block, address, count) in &marks.data {
            let (ea, first, last) = self.at(block, address, count)?;
            data.push(format!(
                "topemu_data(0x{ea:X}, {count}, 0x{first:X}, 0x{last:X});"
            ));
        }
        self.functions("data", &data, false);
        let mut names = Vec::new();
        let mut used: BTreeSet<&str> = self.segments.iter().map(|s| s.name.as_str()).collect();
        for (&(block, address), name) in &marks.names {
            let (ea, first, last) = self.at(block, address, 1)?;
            let (call, text) = if identifier(name) && used.insert(name) {
                ("name", literal(name))
            } else {
                ("note", literal(&format!("TopEmu name: {name}")))
            };
            names.push(format!(
                "topemu_{call}(0x{ea:X}, 0x{first:X}, 0x{last:X}, {text});"
            ));
        }
        self.functions("names", &names, false);
        Ok(())
    }
}

/// The whole script. `space` is the size of the CPU address space.
pub(crate) fn script(
    processor: &'static str,
    segments: &[MdSegment],
    space: u64,
    wide: bool,
    marks: &Marks,
) -> Result<String> {
    let mut script = Script {
        segments,
        starts: place(segments, space)?,
        text: format!(
            "/* TopEmu segment map. Open a {processor} database, run this file, \
             load the bytes and run it again. */\n{RUNTIME}"
        ),
        calls: Vec::new(),
    };
    script.segments(wide);
    script.marks(marks)?;
    script.text.push_str("\nstatic main() {\n");
    for call in &script.calls {
        let _ = writeln!(script.text, "  {call}");
    }
    script
        .text
        .push_str("  msg(\"TopEmu segment map applied.\\n\");\n}\n");
    Ok(script.text)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use top_host_api::evidence::StoreId;

    /// The script without its string literals. Panics on an open literal or
    /// a byte no literal may hold, so what is left is all IDA can execute.
    pub fn code(script: &str) -> String {
        let mut out = String::new();
        for line in script.lines() {
            let mut chars = line.chars();
            while let Some(c) = chars.next() {
                assert!((' '..='~').contains(&c), "{line}");
                out.push(c);
                if c != '"' {
                    continue;
                }
                loop {
                    match chars.next().expect("open literal") {
                        '"' => break,
                        '\\' => assert!(matches!(chars.next(), Some('"' | '\\' | 'n')), "{line}"),
                        c => assert!((' '..='~').contains(&c), "{line}"),
                    }
                }
                out.push('"');
            }
            out.push('\n');
        }
        out
    }

    fn segment(name: &str, address: u32, len: u32, overlay: bool) -> MdSegment {
        MdSegment {
            name: name.into(),
            store: StoreId(2),
            address,
            offset: 0,
            len,
            write: false,
            execute: true,
            bank: None,
            overlay,
            lanes: Vec::new(),
        }
    }

    #[test]
    fn hostile_names_stay_inside_their_literals() {
        let hostile = [
            "\"); exec_python(\"evil",
            "x\\\"); evil(); //",
            "evil\\",
            "a\nstatic evil() { }",
            "a\r\n#include <evil.idc>",
            "*/ evil(); /*",
            "%s%n evil",
            "evil\0tail",
            "evil\u{2028}\u{202e}\u{7f}\u{85}é",
            "evil name",
            "9evil",
            "evil+1",
            "",
        ];
        let long = "evil".repeat(1000);
        let mut marks = Marks::default();
        for (at, name) in (0..).zip(hostile.into_iter().chain([long.as_str()])) {
            marks.names.insert((0, at), name.to_owned());
        }
        let segments = [segment("ROM_000000", 0, 0x100, false)];
        let text = script("68000", &segments, 1 << 24, true, &marks).unwrap();
        let bare = code(&text);
        assert!(!bare.contains("evil") && !bare.contains("exec"), "{bare}");
        assert_eq!(bare.matches("topemu_note(0x").count(), hostile.len() + 1);
        assert_eq!(bare.matches("topemu_name(0x").count(), 0);
        assert!(text.contains(r#""TopEmu name: \"); exec_python(\"evil""#));
        assert!(text.contains(r#""TopEmu name: evil\\""#));
        assert!(text.contains(r#""TopEmu name: a<U+000A>static evil() { }""#));
        assert!(text.contains("evil<U+2028><U+202E><U+007F><U+0085><U+00E9>"));
        assert!(text.lines().all(|line| line.len() < 1024));
    }

    #[test]
    fn a_name_is_used_once_and_never_shadows_a_segment() {
        let mut marks = Marks::default();
        for (at, name) in ["Start", "Start", "ROM_000000", "a$b@c?"]
            .into_iter()
            .enumerate()
        {
            marks
                .names
                .insert((0, u32::try_from(at).unwrap()), name.into());
        }
        let segments = [segment("ROM_000000", 0, 0x10, false)];
        let text = script("68000", &segments, 1 << 24, true, &marks).unwrap();
        assert!(text.contains("topemu_name(0x0, 0x0, 0x10, \"Start\");"));
        assert!(text.contains("topemu_note(0x1, 0x0, 0x10, \"TopEmu name: Start\");"));
        assert!(text.contains("topemu_note(0x2, 0x0, 0x10, \"TopEmu name: ROM_000000\");"));
        assert!(text.contains("topemu_name(0x3, 0x0, 0x10, \"a$b@c?\");"));
    }

    #[test]
    fn overlays_keep_the_cpu_address_through_their_selector() {
        let segments = [
            segment("ROM_0000", 0, 0x2000, false),
            segment("ROM_8000_B00", 0x8000, 0x8000, true),
            segment("ROM_8000_B01", 0x8000, 0x123, true),
            segment("ROM_8000_B02", 0x8000, 0x8000, true),
        ];
        let starts = place(&segments, 0x1_0000).unwrap();
        assert_eq!(starts, [0, 0x1_8000, 0x2_8000, 0x3_8000]);
        let mut marks = Marks::default();
        marks.code.push((2, 0x8122));
        let text = script("Z80", &segments, 0x1_0000, false, &marks).unwrap();
        assert!(text.contains("topemu_code(0x28122, 0x28000, 0x28123);"));
        assert!(
            text.contains("topemu_make(0x28000, 0x28123, \"ROM_8000_B01\", 0x1002, 0x2000, 0, 5)")
        );
        code(&text);
    }

    #[test]
    fn a_mark_or_segment_outside_its_bounds_refuses_the_script() {
        let segments = [segment("ROM_000010", 0x10, 0x10, false)];
        let build = |marks: &Marks| script("68000", &segments, 1 << 24, true, marks);
        for (block, address) in [(0, 0xf), (0, 0x20), (1, 0x10)] {
            let mut marks = Marks::default();
            marks.code.push((block, address));
            assert!(build(&marks).is_err());
            let mut marks = Marks::default();
            marks.names.insert((block, address), "Start".into());
            assert!(build(&marks).is_err());
        }
        let mut marks = Marks::default();
        marks.data.push((0, 0x1f, 2));
        assert!(build(&marks).is_err());
        marks.data[0].2 = 1;
        assert!(build(&marks).is_ok());
        for segment in [
            segment("END", 0xffff, 2, false),
            segment("EMPTY", 0, 0, false),
        ] {
            assert!(script("Z80", &[segment], 0x1_0000, false, &Marks::default()).is_err());
        }
    }
}
