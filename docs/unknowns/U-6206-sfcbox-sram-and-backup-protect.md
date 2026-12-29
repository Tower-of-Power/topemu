---
system: arcade
component: "Super Famicom Box SRAM and protection"
question: "How does $A0.W bit 7 protect the lower 16 KiB battery SRAM, what are $A0 bits 6–4/$A0.R bits 7–6, and how is PSS-61 SRAM partitioned?"
impact: medium
impact_note: "Controls accounting, operational status, self-diagnostics and save retention across PSS-61 and slot 2."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6206 — Super Famicom Box SRAM and protection

## Question

Does `HD64180` OUT port `$A0.W` bit 7 gate reads and writes to the lower
16 KiB of the `32 KiB` `SRM20257LM12` battery-backed SRAM on `PU 0871-101`
(`$20000–$23FFF`), what connect to `$A0.W` bits 6–4 and `$A0.R` bits 7–6, and
how is the `1 Mbit` + `256 Kbit` SRAM on `PSS-61` partitioned between `ATROM`
and slot-2 titles?

## Why it matters

`PU 0871-101` uses `MB3790` battery supervision plus `SRM20257` for settings
and accounting logs. Additionally, slot-2 carts (`PSS-62`/`63`/`64`) carry
no SRAM of their own and share `PSS-61`'s SRAM via `$C0`/`$C1`.

## What the references say

- `single-source` (MAME `sfcbox.cpp:62–67,88–89,185,301–309`): maps `32 KiB`
  RAM at `$20000–$27FFF` unconditionally (no battery persistence, no `$A0.W.7`
  protection), and notes `PSS-61` has `1 Mibit` + `256 Kibit` SRAM.
- `single-source` (`fullsnes.htm:23980–23985,24002,24143–24159,24291–24318`):
  reports `$20000–$203FFF` is battery-backed and possibly gated by `$A0.W.7`,
  notes `ATROM` uses `32 KiB` SRAM, and leaves `$A0.W` bits 6–4 and `$A0.R`
  bits 7–6 unresolved.

## How it could be settled

Trace `IC2` (`SRM20257`) `/CS`, `/WE` and `IC6` (`MB3790`) on `PU 0871-101`,
and run `KROM 1` and `KROM 2.00` self-test and accounting writes while
monitoring `$20000–$27FFF` and `$A0`.

## Current implementation choice

No SFC Box driver yet. Persist the full `32 KiB` `PU 0871-101` SRAM as a
dedicated `BatterySram` image separate from cartridge SRAM, and verify
`$A0.W.7` gating before adding write-protect faults.
