// SPDX-License-Identifier: MPL-2.0
//! The 68000 target description and register encoding for the GDB stub.
//!
//! The stub exposes eighteen 32-bit registers in GDB order: `d0`..`d7`,
//! `a0`..`a5`, `fp` (alias of `A6`), `sp` (alias of the architectural
//! `A7`), `ps` (the status register, zero-extended) and `pc` (the 24-bit
//! program counter, zero-extended). At cut 0 — before the first
//! instruction boundary — the session reports no program counter at all;
//! the stub then encodes `pc` as `xxxxxxxx`, the standard RSP encoding for
//! an unavailable register, instead of fabricating a value.

use top_host_api::Register;

use super::target::MemoryRegion;

/// The number of registers in the 68000 GDB register list.
pub const REGISTER_COUNT: usize = 18;

/// GDB register index for the active stack pointer (`sp` / `A7`).
pub const SP_INDEX: usize = 15;
/// GDB register index for the status register (`ps` / `SR`).
pub const SR_INDEX: usize = 16;
/// GDB register index for the program counter (`pc` / `PC`).
pub const PC_INDEX: usize = 17;

/// Probe register names in GDB register order.
const PROBE_NAMES: [&str; REGISTER_COUNT] = [
    "D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7", "A0", "A1", "A2", "A3", "A4", "A5", "A6", "A7",
    "SR", "PC",
];

/// Look up the [`top_host_api::Probe`] register name for a GDB register index.
#[must_use]
pub fn register_name(index: usize) -> Option<&'static str> {
    PROBE_NAMES.get(index).copied()
}

/// The `target.xml` document served over `qXfer:features:read`.
pub const TARGET_XML: &str = concat!(
    "<?xml version=\"1.0\"?>\n",
    "<!DOCTYPE target SYSTEM \"gdb-target.dtd\">\n",
    "<target version=\"1.0\">\n",
    "<architecture>m68k</architecture>\n",
    "<feature name=\"org.gnu.gdb.m68k.core\">\n",
    "<reg name=\"d0\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d1\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d2\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d3\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d4\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d5\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d6\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"d7\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"a0\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"a1\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"a2\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"a3\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"a4\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"a5\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"fp\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"sp\" bitsize=\"32\" type=\"data_ptr\"/>\n",
    "<reg name=\"ps\" bitsize=\"32\" type=\"int\"/>\n",
    "<reg name=\"pc\" bitsize=\"32\" type=\"code_ptr\"/>\n",
    "</feature>\n",
    "</target>\n",
);

fn encode_one(registers: &[Register], index: usize) -> Option<String> {
    let name = *PROBE_NAMES.get(index)?;
    let value = registers
        .iter()
        .find(|register| register.name == name)?
        .value;
    Some(format!("{:08x}", value & 0xffff_ffff))
}

/// Encode every register for the `g` packet. A register the session does
/// not report (the program counter at cut 0) becomes `xxxxxxxx`.
#[must_use]
pub fn format_registers(registers: &[Register]) -> String {
    let mut out = String::with_capacity(REGISTER_COUNT * 8);
    for index in 0..REGISTER_COUNT {
        match encode_one(registers, index) {
            Some(encoded) => out.push_str(&encoded),
            None => out.push_str("xxxxxxxx"),
        }
    }
    out
}

/// Encode one register for the `p` packet, or `xxxxxxxx` when the session
/// does not report it. Returns `None` for an out-of-range index.
#[must_use]
pub fn format_register(registers: &[Register], index: usize) -> Option<String> {
    if index >= REGISTER_COUNT {
        return None;
    }
    Some(encode_one(registers, index).unwrap_or_else(|| "xxxxxxxx".to_owned()))
}

/// Answer a `qXfer:features:read:target.xml:offset,length` packet: an `m`
/// chunk while more of the document remains, `l` for the last chunk.
/// Anything that is not a `target.xml` feature read gets the empty reply;
/// malformed numbers get `E22`.
#[must_use]
pub fn features_read(packet: &str) -> String {
    let Some(rest) = packet.strip_prefix("qXfer:features:read:target.xml:") else {
        return String::new();
    };
    read_chunk(rest, TARGET_XML)
}

/// The memory-map document for `regions`, in GDB's memory-map format: a
/// writable window is `ram`, a window every write to which is refused is
/// `rom`. GDB treats an address outside every region as inaccessible.
#[must_use]
pub fn memory_map_xml(regions: &[MemoryRegion]) -> String {
    use std::fmt::Write as _;

    let mut xml = String::from(concat!(
        "<?xml version=\"1.0\"?>\n",
        "<!DOCTYPE memory-map PUBLIC \"+//IDN gnu.org//DTD GDB Memory Map V1.0//EN\" ",
        "\"http://sourceware.org/gdb/gdb-memory-map.dtd\">\n",
        "<memory-map>\n",
    ));
    for region in regions {
        let kind = if region.writable { "ram" } else { "rom" };
        let _ = writeln!(
            xml,
            "<memory type=\"{kind}\" start=\"{:#x}\" length=\"{:#x}\"/>",
            region.start, region.len
        );
    }
    xml.push_str("</memory-map>\n");
    xml
}

/// Answer a `qXfer:memory-map:read::offset,length` packet over `regions`
/// with the same chunking as [`features_read`]. Anything that is not a
/// memory-map read gets the empty reply; malformed numbers get `E22`.
#[must_use]
pub fn memory_map_read(packet: &str, regions: &[MemoryRegion]) -> String {
    let Some(rest) = packet.strip_prefix("qXfer:memory-map:read::") else {
        return String::new();
    };
    read_chunk(rest, &memory_map_xml(regions))
}

/// Serve `offset,length` out of `document` as an `m` or `l` chunk.
fn read_chunk(range: &str, document: &str) -> String {
    let Some((offset, length)) = range.split_once(',') else {
        return "E22".to_owned();
    };
    let (Ok(offset), Ok(length)) = (
        u64::from_str_radix(offset.trim(), 16),
        u64::from_str_radix(length.trim(), 16),
    ) else {
        return "E22".to_owned();
    };
    let xml = document.as_bytes();
    let total = u64::try_from(xml.len()).unwrap_or(u64::MAX);
    if offset >= total || length == 0 {
        return "l".to_owned();
    }
    let start = usize::try_from(offset).unwrap_or(xml.len());
    let remaining = u64::try_from(xml.len() - start).unwrap_or(u64::MAX);
    let take = usize::try_from(length.min(remaining)).unwrap_or(xml.len() - start);
    let end = start + take;
    let prefix = if u64::try_from(end).is_ok_and(|end| end < total) {
        "m"
    } else {
        "l"
    };
    format!("{prefix}{}", String::from_utf8_lossy(&xml[start..end]))
}
