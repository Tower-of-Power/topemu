---
system: snes
component: "ICD2 revision and decode"
question: "Which signatures, mirrors and unused reads occur on each ICD2 revision?"
impact: medium
impact_note: bus probes and firmware identification
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3070 — ICD2 revision signatures and SNES decode

- **System** — Super NES / Super Famicom Super Game Boy and Super Game Boy 2.
- **Impact** — medium — bus probes and software that identifies the ICD2.
- **Source keys and contract** — [X9-SNES-SGB](../../crates/top-core/src/snes/chips/sgb.rs), quirk 1, references 1–3 and 5.

## Question

Which ICD2 package and board revisions return each $600F signature? Which reads of write-only and unused addresses leak a mirror, drive a constant, or leave some lines undriven? Which devices decode write aliases?

## Why it matters

Bus probes and SNES software or BIOS paths that identify the ICD2 revision or rely on alias and undriven read patterns depend on exact decode semantics.

## What the references say

- **Fullsnes** (single-source): records `$21` and `$61` `$600F` responses, different leakage patterns, and an undriven `$6800` aperture.
- **Mesen2 vs ares** (diverging references): Mesen2 models read and write aliases, while ares decodes only the canonical write addresses.

## How it could be settled

Record board and chip markings and drive distinct bus patterns before reading every alias across both bank ranges. Compare read results and writing side effects using a synthetic S-CPU test.

## Current implementation choice

Use the Fullsnes aperture hole and the Mesen2 read and write alias baseline elsewhere. Selected unassigned reads return $00 and $600F returns $21.
