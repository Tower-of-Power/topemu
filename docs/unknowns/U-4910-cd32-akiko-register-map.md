---
system: cd32
component: "Akiko registers and CD protocol"
question: "What are the offsets, widths, reset values and mirrors of the Akiko registers, the layout of the CD buffers in Chip RAM, and the drive command and response formats?"
impact: high
impact_note: "the whole CD path; no disc boots without it"
filed_from: "[Akiko specification](../../crates/top-akiko/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4910 — Akiko register map and CD protocol

- **Question** — Beyond the identification value and the converter contract, the register table in the crate header is recalled, not sourced: interrupt request and enable at `$04` and `$08`, buffer addresses at `$10` and `$14`, ring indices at `$18..$1F`, the slot mask at `$20`, control flags at `$24`, the I²C lines at `$30` and `$32`, the converter at `$38`. Their widths, reset values, the bit assignments, how the block mirrors within `$B80000..$B8FFFF`, the layout of a sector slot and of the command page in Chip RAM, and the drive command set with its checksum rule all need a source.
- **Why it matters** — This is the only path from the disc to the machine.
- **What the references say** — Wikipedia and the Big Book of Amiga Hardware describe the functions (consensus). The Amiga Developer CD documents the converter contract only (official). A forum summary describes DMA ring buffers in system RAM for commands, responses, subcode and data without offsets (secondary). No documentation-class register table was found by the research note.
- **How it could be settled** — A research-only agent reads the reference emulator and writes the specification (plan decision D8, ticket R-2); the implementer then works from that specification. A project test disc confirms it on real hardware later.
- **Current implementation choice** — `crates/top-akiko` exposes only the identification constant, the converter and the I²C line model. No CD register is implemented.
