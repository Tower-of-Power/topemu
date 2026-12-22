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
