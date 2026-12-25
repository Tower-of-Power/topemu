#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Generate crates/top-n64/src/save_table.rs from MAME hash/n64.xml (CC0-1.0).

Source revision:
  mamedev/mame commit 043dda967f580d5d926124c2f866b9e5ce46f663
  https://github.com/mamedev/mame/blob/043dda967f580d5d926124c2f866b9e5ce46f663/hash/n64.xml

Only media facts (SHA-1 of single-ROM retail images in console byte order,
save chip kind, and lockout chip variant) are emitted. No titles or software
names are written. Run rustfmt --edition 2024 on the output file afterwards.

Usage:
  python3 tools/n64_save_table.py <path/to/n64.xml> [output.rs]
"""

from __future__ import annotations

import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

SOURCE_COMMIT = "043dda967f580d5d926124c2f866b9e5ce46f663"

RETAIL_PCBS = {
    "NUS-01A-01",
    "NUS-01A-02",
    "NUS-01A-03",
    "NUS-02A-01",
    "NUS-02A-03",
    "NUS-03A-01",
    "NUS-04B-01",
    "NUS-05B-01",
    "NUS-06A-01",
    "NUS-06A-02",
    "NUS-07A-01",
    "NUS-08A-01",
    "A33-0024A",
}

CIC_MAP = {
    "6101": "Cic::Nus6101",
    "6102": "Cic::Nus6102",
    "6102a": "Cic::Nus6102",
    "7101": "Cic::Nus6102",
    "7101a": "Cic::Nus6102",
    "7102": "Cic::Nus7102",
    "6103": "Cic::Nus6103",
    "6103a": "Cic::Nus6103",
    "7103": "Cic::Nus6103",
    "7103a": "Cic::Nus6103",
    "6105": "Cic::Nus6105",
    "6105a": "Cic::Nus6105",
    "7105": "Cic::Nus6105",
    "7105a": "Cic::Nus6105",
    "6106": "Cic::Nus6106",
    "6106a": "Cic::Nus6106",
    "7106": "Cic::Nus6106",
    "7106a": "Cic::Nus6106",
}

HEX_CHARS = frozenset("0123456789abcdef")
ZERO_OFFSETS = frozenset({"0", "0x0", "0x000000", "0x0000000"})


def extract(xml_path: Path) -> dict[str, tuple[str, str]]:
    """Extract sorted SHA-1 -> (SaveKind expr, Option<Cic> expr) records."""
    tree = ET.parse(xml_path)
    rows: dict[str, tuple[str, str]] = {}
    for sw in tree.getroot().findall("software"):
        feats = {
            f.attrib["name"]: f.attrib.get("value", "")
            for f in sw.findall(".//feature")
        }
        pcb = feats.get("pcb")
        if pcb not in RETAIL_PCBS:
            continue
        roms = sw.findall(".//rom")
        if len(roms) != 1:
            continue
        rom = roms[0]
        if rom.attrib.get("status") in ("baddump", "nodump"):
            continue
        sha1 = rom.attrib.get("sha1", "").lower()
        if len(sha1) != 40 or not all(ch in HEX_CHARS for ch in sha1):
            continue
        if rom.attrib.get("offset", "0") not in ZERO_OFFSETS:
            continue
        save_parts = " ".join(
            f"{k}={v}"
            for k, v in sorted(feats.items())
            if k in ("u2", "u3", "u4", "u5", "u6", "u7")
        ).lower()
        if "pu9850" in save_parts:
            continue
        if "mn63f8" in save_parts:
            save = "SaveKind::Flash(Model::Mn63F8Mpn)"
        elif "29l1101" in save_parts:
            save = "SaveKind::Flash(Model::Mx29L1101A)"
        elif "29l1100" in save_parts or "29ll1100" in save_parts:
            save = "SaveKind::Flash(Model::Mx29L1100)"
        elif "bk16" in save_parts:
            save = "SaveKind::Eeprom16k"
        elif (
            "bk4" in save_parts
            or "bkd4" in save_parts
            or "bu9850" in save_parts
            or "eeprom-nus" in save_parts
        ):
            save = "SaveKind::Eeprom4k"
        elif "lh52v246" in save_parts and pcb == "NUS-05B-01":
            save = "SaveKind::SramBanked"
        elif "lh52v246" in save_parts:
            save = "SaveKind::Sram"
        elif (
            pcb in ("NUS-01A-01", "NUS-01A-02", "NUS-01A-03", "NUS-06A-02")
            and "empty" in feats.get("u2", "").lower()
        ):
            save = "SaveKind::None"
        elif pcb == "NUS-02A-01" and "empty" in feats.get("u3", "").lower():
            save = "SaveKind::None"
        else:
            continue

        cic = None
        for val in feats.values():
            match = re.search(r"(?:cic[^0-9]*)([67]10[12356]a?)", val.lower())
            if match:
                cic = CIC_MAP.get(match.group(1))
                if cic:
                    break
        entry = (save, f"Some({cic})" if cic else "None")
        if sha1 in rows and rows[sha1] != entry:
            raise SystemExit(f"conflict for {sha1}: {rows[sha1]} vs {entry}")
        rows[sha1] = entry
    return rows


def render(rows: dict[str, tuple[str, str]]) -> str:
    """Render the Rust source file for the extracted table."""
    lines = [
        "// SPDX-License-Identifier: MPL-2.0",
        "//! Table of verified cartridge save memory and lockout chips, keyed by the",
        "//! SHA-1 digest of the image in console (big-endian) byte order.",
        "//!",
        "//! # Overview",
        "//!",
        "//! A Nintendo 64 cartridge image header does not name its save chip. This",
        "//! table records media facts extracted from the PCB-verified subset of the",
        "//! MAME `n64` software list \\[1] (CC0-1.0, pinned commit",
        f"//! `{SOURCE_COMMIT}`). No titles or software names",
        "//! are stored: each row holds only the SHA-1 digest, the [`SaveKind`], and",
        "//! the [`Cic`] chip when the PCB record names one.",
        "//!",
        "//! Multi-chip mask ROM boards, development flash cartridges, bad dumps, and",
        "//! entries without a PCB record are omitted; callers keep their fallback",
        "//! behaviour for any image not present here.",
        "//!",
        "//! # Chip mapping",
        "//!",
        "//! - `BK4D-NUS`, `BKD4-NUS`, `BU9850`, `EEPROM-NUS` -> [`SaveKind::Eeprom4k`]",
        "//! - `BK16D`, `BK16DA` -> [`SaveKind::Eeprom16k`]",
        "//! - `LH52V246*` on `NUS-03A-01` / `NUS-04B-01` -> [`SaveKind::Sram`]",
        "//! - `LH52V246*` on `NUS-05B-01` -> [`SaveKind::SramBanked`]",
        "//! - `29L1100KC-15B0`, `29LL1100KC-15B0` -> [`SaveKind::Flash`] ([`Model::Mx29L1100`])",
        "//! - `29L1101KC-15B0` -> [`SaveKind::Flash`] ([`Model::Mx29L1101A`])",
        "//! - `MN63F81MPN` -> [`SaveKind::Flash`] ([`Model::Mn63F8Mpn`])",
        "//! - Empty save socket (`U2 [empty]` / `U3 [empty]`) -> [`SaveKind::None`]",
        "//!",
        "//! # References",
        "//!",
        "//! 1. MAME `hash/n64.xml` (CC0-1.0),",
        f"//!    <https://github.com/mamedev/mame/blob/{SOURCE_COMMIT}/hash/n64.xml>.",
        "",
        "use crate::cartridge::SaveKind;",
        "use crate::cic::{BOOT_CODE_BYTES, BOOT_CODE_OFFSET};",
        "use crate::flash::Model;",
        "use crate::pif::Cic;",
        "",
        "/// One PCB-verified cartridge record.",
        "#[derive(Clone, Copy, Debug, Eq, PartialEq)]",
        "pub struct Entry {",
        "    /// SHA-1 digest of the image in console (big-endian) byte order.",
        "    pub sha1: [u8; 20],",
        "    /// Save memory fitted on the cartridge board.",
        "    pub save: SaveKind,",
        "    /// Lockout chip fitted on the cartridge board, when recorded.",
        "    pub cic: Option<Cic>,",
        "}",
        "",
        "/// Source revision of [`ENTRIES`] (MAME commit hash).",
        f'pub const SOURCE_COMMIT: &str = "{SOURCE_COMMIT}";',
        "",
        "/// Sorted table of PCB-verified entries, ascending by [`Entry::sha1`].",
        "pub const ENTRIES: &[Entry] = &[",
    ]

    for sha1 in sorted(rows):
        save, cic = rows[sha1]
        bytes_csv = ", ".join(f"0x{sha1[i : i + 2]}" for i in range(0, 40, 2))
        lines.extend(
            [
                "    Entry {",
                f"        sha1: [{bytes_csv}],",
                f"        save: {save},",
                f"        cic: {cic},",
                "    },",
            ]
        )

    lines.extend(
        [
            "];",
            "",
            "/// Looks up a cartridge by the SHA-1 digest of its console-order image.",
            "#[must_use]",
            "pub fn lookup(sha1: &[u8; 20]) -> Option<Entry> {",
            "    let index = ENTRIES",
            "        .binary_search_by_key(sha1, |entry| entry.sha1)",
            "        .ok()?;",
            "    Some(ENTRIES[index])",
            "}",
            "",
            "/// Identifies the lockout chip from the boot code first, falling back to",
            "/// [`ENTRIES`] when the boot code is not recognised (U-5163).",
            "#[must_use]",
            "pub fn boot_chip(cartridge: &[u8], sha1: &[u8; 20]) -> Option<Cic> {",
            "    let recognised = cartridge",
            "        .get(BOOT_CODE_OFFSET..BOOT_CODE_OFFSET + BOOT_CODE_BYTES)",
            "        .and_then(|slice| <&[u8; BOOT_CODE_BYTES]>::try_from(slice).ok())",
            "        .and_then(Cic::recognise);",
            "    recognised.or_else(|| lookup(sha1).and_then(|entry| entry.cic))",
            "}",
            "",
        ]
    )
    return "\n".join(lines)


def main() -> int:
    if len(sys.argv) not in (2, 3):
        raise SystemExit(
            "usage: python3 tools/n64_save_table.py <path/to/n64.xml> [output.rs]"
        )
    xml_path = Path(sys.argv[1])
    out_path = (
        Path(sys.argv[2])
        if len(sys.argv) == 3
        else Path("crates/top-n64/src/save_table.rs")
    )
    rows = extract(xml_path)
    out_path.write_text(render(rows), encoding="utf-8")
    print(f"Wrote {len(rows)} entries to {out_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
