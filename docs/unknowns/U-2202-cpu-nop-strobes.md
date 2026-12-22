---
system: lynx
component: "CPU NOP bus cycles"
question: "What address and read strobe does each extra cycle of a multibyte reserved NOP present, and which of these cycles can receive the page-mode discount?"
impact: medium
filed_from: "[Lynx CPU specification](../../crates/top-6502/src/lib.rs) (issue #379)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2202 — Bus strobes of reserved NOPs

- System — `lynx`
- Impact — medium
- Source keys and contract — Lynx CPU specification (`crates/top-6502/src/lib.rs`), S-LYNX-CPU #379, M-LYNX epic #370

## Question

What address and read strobe does each extra cycle of a multibyte reserved NOP present, and which of these cycles can receive the page-mode discount?

## Why it matters

Dummy accesses can select I/O or a vector mapping, and a missing strobe can alter a timing or read-side-effect probe.

## What the references say

Gearlynx at `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` charges the cycles and advances PC but omits intervening bus reads (`src/m6502_opcodes.cpp:35–39,447–451,543–547,591–595,1366–1370,1559–1563`, `src/m6502_timing.h:25–65`). Felix at `f5a9cda3d056ac5484fc0a3600dae4d574c62dc9` models explicit reads including $FF00 plus the first skipped byte, then four reads of $FFFF for $5C (`libFelix/CPU.cpp:2077–2116`). Holani at `7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338` charges eight cycles for $5C with different dummy addresses (`src/mikey/cpu.rs:21–83,1194–1195`). SingleStepTests `wdc65c02/v1` at `2f6980a2d95757486c7bee24355c360e40e2a224` shows four cycles for $5C, and the WDC datasheet §7 documents eight for its part. The Lynx test checks byte lengths and state, leaving the dummy addresses unknown.

## How it could be settled

Run each reserved class with distinct opcode, operand, zero-page, register and vector data. Capture address and read/write strobes with sequential timing enabled and disabled, and arrange a timer IRQ during the block.

## Current implementation choice

Use the Gearlynx lengths, costs and polling classes. Assign the provisional reads from the header NOP table, with WDC traces for matching cycle counts and the Felix addresses for $5C. Keep skipped bytes outside the page-mode discount. The current bus interface expresses these slots as dummy read strobes.
