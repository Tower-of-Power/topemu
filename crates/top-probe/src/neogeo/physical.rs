// SPDX-License-Identifier: MPL-2.0
//! Native physical CDL listing shared by the session and frozen exports.
//! The callback receives the original encoding, never a reconstructed PC.

use crate::listing::{self, Cpu};
use alloc::string::String;
use top_host_api::{AddressSpace, CdlFlags, MAX_TRACE_BYTES};

#[must_use]
pub fn header(board: &str) -> String {
    use core::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "; TopEmu code/data log export ({board}). This listing does not assemble."
    );
    let _ = writeln!(
        out,
        "; Ranges and instruction positions are physical byte offsets into each block.\n\
             ; Logical PCs are unknown. PC-relative operands are unresolved.\n\
             ; Flags: C code, O operand, \
             R data read, W data write, M modified code, 6 68000, Z Z80"
    );
    out
}

/// Append one complete physical flag map. Bytes after the last logged
/// instruction may be omitted. Only the callback may append a comment.
pub fn block(
    out: &mut String,
    space: AddressSpace,
    name: &str,
    table: &[CdlFlags],
    bytes: &[u8],
    mut annotate: impl FnMut(&mut String, &listing::ListingRow<'_>),
) {
    use core::fmt::Write;
    let _ = writeln!(out, "\n; block {} {name}, {} bytes", space.0, table.len());
    let mut start = 0;
    while start < table.len() {
        let flags = table[start];
        let mut end = start + 1;
        while end < table.len() && table[end] == flags {
            end += 1;
        }
        if !flags.is_empty() {
            let _ = writeln!(out, "${start:06X}-${:06X} {}", end - 1, flag_letters(flags));
            if flags.intersects(CdlFlags::CODE) {
                for at in start..end {
                    disassemble(out, table, bytes, at, &mut annotate);
                }
            }
        }
        start = end;
    }
}

fn flag_letters(flags: CdlFlags) -> String {
    [
        (CdlFlags::CODE, 'C'),
        (CdlFlags::OPERAND, 'O'),
        (CdlFlags::DATA_READ, 'R'),
        (CdlFlags::DATA_WRITE, 'W'),
        (CdlFlags::MODIFIED_CODE, 'M'),
        (CdlFlags::M68K, '6'),
        (CdlFlags::Z80, 'Z'),
    ]
    .into_iter()
    .filter(|&(flag, _)| flags.intersects(flag))
    .map(|(_, letter)| letter)
    .collect()
}

/// A CODE byte and its OPERAND bytes occupy different flag runs. Never start a
/// second instruction in an operand or complete one with unlogged bytes.
fn disassemble(
    out: &mut String,
    flags: &[CdlFlags],
    bytes: &[u8],
    at: usize,
    annotate: &mut impl FnMut(&mut String, &listing::ListingRow<'_>),
) {
    use core::fmt::Write;
    let (cpu, owner) = if flags[at].intersects(CdlFlags::M68K) {
        (Cpu::M68k, CdlFlags::M68K)
    } else {
        (Cpu::Z80, CdlFlags::Z80)
    };
    let operand = CdlFlags::OPERAND | owner;
    let len = 1 + flags[at + 1..]
        .iter()
        .take(MAX_TRACE_BYTES - 1)
        .take_while(|flag| flag.contains(operand))
        .count();
    // Zero is a placeholder for decoding only. Discard every operand whose
    // rendering depends on this PC, including 68000 PC-indexed addresses.
    let Some(row) = bytes
        .get(at..at + len)
        .and_then(|window| listing::decode(cpu, 0, window))
    else {
        return;
    };
    let mut hex = String::new();
    for byte in row.bytes {
        let _ = write!(hex, "{byte:02X}");
    }
    if row.relative_target.is_some() {
        let mnemonic = row.instruction.split_whitespace().next().unwrap_or("?");
        let _ = write!(
            out,
            "    ${at:06X}  {hex:<20} {mnemonic} <PC-relative unresolved>"
        );
    } else {
        let _ = write!(out, "    ${at:06X}  {hex:<20} {}", row.instruction);
    }
    annotate(out, &row);
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn physical_listing_hides_relative_operands_on_both_cpus() {
        for (cpu, bytes, mnemonic) in [
            (CdlFlags::Z80, &[0x18, 0x10][..], "JR"),
            (CdlFlags::M68K, &[0x41, 0xfb, 0x00, 0x10], "LEA"),
        ] {
            let mut flags = vec![cpu | CdlFlags::OPERAND; bytes.len()];
            flags[0] = cpu | CdlFlags::CODE;
            let mut text = String::new();
            disassemble(&mut text, &flags, bytes, 0, &mut |_, _| {});
            assert!(
                text.contains(mnemonic) && text.trim_end().ends_with("<PC-relative unresolved>")
            );
            assert_eq!(text.matches('$').count(), 1);
        }
    }
}
