// SPDX-License-Identifier: MPL-2.0
//! PC Engine CD command packet mnemonics (CD specification, §4).

use alloc::{format, string::String};

/// Decode the opcode of an accepted command packet.
#[must_use]
pub const fn cd_command(opcode: u8) -> Option<&'static str> {
    Some(match opcode {
        0x00 => "TEST UNIT READY",
        0x03 => "REQUEST SENSE",
        0x08 => "READ(6)",
        0xd8 => "SET AUDIO START",
        0xd9 => "SET AUDIO END",
        0xda => "PAUSE",
        0xdd => "READ SUB-Q",
        0xde => "GET DIRECTORY INFORMATION",
        _ => return None,
    })
}

/// Format a physical row. Relative destinations can be named within the
/// supplied bank; crossing its edge depends on the logical successor MPR.
#[must_use]
pub fn physical_text(
    row: &crate::huc6280::Row<'_>,
    address: top_core::pce::PceBankAddress,
) -> String {
    relative_text(row, address.offset(), |offset| {
        top_core::pce::PceBankAddress::new(address.bank(), offset)
            .map(|target| format!("${target}"))
    })
}

/// Format a relative jump in a linear HuCard listing, within its image page.
#[must_use]
pub fn rom_text(row: &crate::huc6280::Row<'_>, offset: u32) -> String {
    relative_text(
        row,
        u16::try_from(offset & 0x1fff).unwrap_or_default(),
        |target| {
            (target < 0x2000).then(|| format!("ROM:{:X}", (offset & !0x1fff) | u32::from(target)))
        },
    )
}

fn relative_text(
    row: &crate::huc6280::Row<'_>,
    offset: u16,
    target: impl FnOnce(u16) -> Option<String>,
) -> String {
    if !matches!(
        row.opcode.mode,
        crate::huc6280::Mode::Rel | crate::huc6280::Mode::Zr
    ) {
        return row.text.clone();
    }
    let Some(&operand) = row.bytes.last() else {
        return row.text.clone();
    };
    let displacement = i8::from_ne_bytes([operand]);
    let offset = i32::from(offset) + i32::from(row.opcode.bytes) + i32::from(displacement);
    let target = u16::try_from(offset)
        .ok()
        .and_then(target)
        .unwrap_or_else(|| format!("{displacement:+}"));
    match (row.opcode.mode, row.bytes.get(1)) {
        (crate::huc6280::Mode::Zr, Some(byte)) => {
            format!("{} ${byte:02X},{target}", row.opcode.mnemonic)
        }
        _ => format!("{} {target}", row.opcode.mnemonic),
    }
}

/// Export native storage bytes as ca65 directives with coverage annotations.
/// Each segment is a single 8 KiB `HuCard` storage bank in file order. The
/// address before a comment is a bank offset, independent of the current
/// MPR and mapper settings. Use bytes even for instructions so overlapping
/// entry points, bank crossings and opcode aliases reproduce exactly.
#[must_use]
pub fn cdl_source(rom: &[u8], classify: impl Fn(usize) -> [bool; 5]) -> String {
    use core::fmt::Write as _;

    const BANK_SIZE: usize = 0x2000;
    let mut out = String::from(
        "; PC Engine cartridge coverage\n; C opcode, O operand, R read, W written, M modified\n",
    );
    for (bank, bytes) in rom.chunks(BANK_SIZE).enumerate() {
        let _ = writeln!(out, "\n.segment \"PCE_{bank:03X}\"");
        let mut offset = 0;
        while offset < bytes.len() {
            let at = bank * BANK_SIZE + offset;
            let marks = classify(at);
            let remaining = &bytes[offset..];
            let length = usize::from(crate::huc6280::opcode(remaining[0]).bytes);
            let decoded = marks[0]
                && length <= remaining.len()
                && (1..length).all(|n| {
                    let marks = classify(at + n);
                    marks[1] && !marks[0]
                });
            let count = if decoded {
                length
            } else {
                (1..remaining.len().min(16))
                    .find(|&n| classify(at + n) != marks || classify(at + n)[0])
                    .unwrap_or(remaining.len().min(16))
            };
            out.push_str("    .byte ");
            for (index, byte) in remaining[..count].iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                let _ = write!(out, "${byte:02X}");
            }
            let _ = write!(out, " ; {bank:03X}:{offset:04X} ");
            let entries = if decoded { count } else { 1 };
            for index in 0..entries {
                if index != 0 {
                    out.push('/');
                }
                for (present, mark) in classify(at + index)
                    .into_iter()
                    .zip(['C', 'O', 'R', 'W', 'M'])
                {
                    out.push(if present { mark } else { '.' });
                }
            }
            if decoded {
                let opcode = crate::huc6280::opcode(remaining[0]);
                if matches!(
                    opcode.mode,
                    crate::huc6280::Mode::Rel | crate::huc6280::Mode::Zr
                ) {
                    let _ = write!(out, " {}", opcode.mnemonic);
                } else if let Ok(pc) = u16::try_from(offset)
                    && let Some(row) = crate::huc6280::decode(pc, &remaining[..length], &[0; 8])
                {
                    let _ = write!(out, " {}", row.text);
                }
            }
            out.push('\n');
            offset += count;
        }
    }
    out
}

#[cfg(test)]
mod cdl_tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn coverage_export_keeps_banks_and_overlapping_code_byte_exact() {
        let mut rom = vec![0; 0x2001];
        rom[..3].copy_from_slice(&[0x4c, 0x00, 0xe0]);
        rom[0x1fff] = 0xe3;
        rom[0x2000] = 0xea;
        let source = cdl_source(&rom, |at| {
            [
                matches!(at, 0 | 1 | 0x1fff | 0x2000),
                matches!(at, 1 | 2 | 0x2000),
                false,
                false,
                false,
            ]
        });
        assert!(source.contains(".byte $4C ; 000:0000 C....\n"));
        assert!(source.contains(".byte $E3 ; 000:1FFF C....\n"));
        assert!(source.contains(".segment \"PCE_001\"\n    .byte $EA ; 001:0000 CO... NOP"));
    }
}
