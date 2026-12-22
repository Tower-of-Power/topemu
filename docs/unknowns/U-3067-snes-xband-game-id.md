---
system: snes
component: "XBAND game ID"
question: "How do both BIOS versions choose a header, compute its CRC and resolve the two-field ID?"
impact: high
impact_note: correct title/revision match and safe patch selection
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3067 — Which SNES header probes and CRC parameters produce a guest game ID?

- **System** — Super NES / Super Famicom XBAND.
- **Impact** — high — correct title/revision match and safe patch selection.
- **Source keys and contract** — [S-SNES-XBAND](../../crates/top-core/src/snes/xband.rs).
  The NESdev reconstruction identifies the stored checksum and 44-byte header CRC and describes the USA database and fixed SRAM lookup.

## Question

How does the firmware choose between candidate header mirrors, what are the exact CRC initial/reflection/final parameters, and does Japan use the same matching and fallback sequence?

## Why it matters

A correct header CRC on the wrong mirror can produce a false miss. A title alone or a single checksum can match a different revision that needs a different patch.

## What the references say

Nocash/skaman (single-source reverse engineering in a shared NESdev report) show a CRC-16/CCITT over $FFB0–$FFDB and the stored header checksum at $FFDE–$FFDF, with ordinary LoROM and HiROM file-offset equivalents. The USA patch finder checks the saved database and then $E0:0200. Fullsnes reports repeated header reads by Japan firmware.

## How it could be settled

Present synthetic child headers with contradictory map/checksum fields, independently varied header bytes and stored checksums, and distinguishable map mirrors. Observe ordered guest read addresses and matched IDs in both BIOS versions. Use a project-authored matching table in the harness to test the order of the USA lookups.

## Current implementation choice

Stage 1 only. Keep the two-field fingerprint separate from host content identity. Leave the exact CRC variant and mirror selection open.
