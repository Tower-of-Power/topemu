---
system: lynx
component: "CPU decode"
question: "Do any retail Lynx revisions wait or stop on $CB or $DB, and can these bytes acknowledge an IRQ on those revisions?"
impact: medium
filed_from: "[Lynx CPU specification](../../crates/top-6502/src/lib.rs) (issue #379)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2201 — Reserved $CB/$DB versus WAI/STP

- System — `lynx`
- Impact — medium
- Source keys and contract — Lynx CPU specification (`crates/top-6502/src/lib.rs`), S-LYNX-CPU #379, M-LYNX epic #370

## Question

Do any retail Lynx revisions wait or stop on $CB or $DB, and can these bytes acknowledge an IRQ on those revisions?

## Why it matters

These opcodes appear in 65C02 code and may be emitted directly by diagnostics. A wait or stop changes control flow even with valid operands and memory.

## What the references say

Gearlynx at `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` uses one-cycle NOPs (`src/m6502_opcodes.cpp:1264–1268,1360–1364`, `src/m6502_timing.h:25–65`). Holani at `7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338` uses the same decode (`src/mikey/cpu.rs:529–531,1843–1844,1940–1941`, consensus for the reference models). The Mednafen 1.32.1 legacy core uses WAI/STP (`src/lynx/c65c02.cpp:799–803,862–866`). SingleStepTests `wdc65c02/v1` at `2f6980a2d95757486c7bee24355c360e40e2a224` provides empty files for both bytes.

## How it could be settled

Place each opcode before a RAM marker write on Lynx I and II. Repeat with no IRQ, a masked timer IRQ, and a pending unmasked IRQ, with an external timeout/reset and a captured PC or address trace.

## Current implementation choice

Both bytes retire after the opcode read and suppress IRQ acceptance at that retirement. The following opcode proceeds normally. CPUSLEEP is the board sleep mechanism.
