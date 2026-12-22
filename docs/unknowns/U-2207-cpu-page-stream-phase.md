---
system: lynx
component: "CPU fetch stream"
question: "How do absolute JMP, skipped NOP bytes, device pages and open DTACK waits affect the next fetch? Where are CPU read, write and IRQ sample edges within the 4- and 5-tick cycles?"
impact: medium
filed_from: "[Lynx CPU specification](../../crates/top-6502/src/lib.rs) (issue #379)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2207 — Page-mode exceptions and DTACK phase

- System — `lynx`
- Impact — medium
- Source keys and contract — Lynx CPU specification (`crates/top-6502/src/lib.rs`), S-LYNX-CPU #379, M-LYNX epic #370

## Question

How do absolute JMP, skipped NOP bytes, device pages and open DTACK waits affect the next fetch? Where are CPU read, write and IRQ sample edges within the 4- and 5-tick cycles?

## Why it matters

The board must schedule I/O side effects and IRQ sampling at precise ticks, and distinguish logically sequential instruction bytes from reuse of a physical DRAM row.

## What the references say

Gearlynx at `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` uses four ticks for eligible non-$xxx0 fetches, five otherwise, and preserves logical stream eligibility across direct JMP (`src/m6502_inline.h:178–241`, `src/m6502_opcodes.cpp:495–499`, `src/m6502_opcodes_inline.h:102–117`). A pinned Lynx II capture and the same author’s page-mode guide document sequential RAM and data breaks (`tests/logic-analyzer/lynx2-mikey-page_mode.dsl`, `lynx-page-mode.md:17–39,56–99,145–182` at the research pin `a920f01164d37edff94939993fbc0551e5b7000b`). [Handy Hardware Specification §4](https://www.monlynx.de/lynx/lynx4.html) describes opcode decoding and DTACK. Felix at `f5a9cda3d056ac5484fc0a3600dae4d574c62dc9` uses a uniform fast RAM fetch cost and a separate ROM access rule (`libFelix/Core.cpp:559–577`).

## How it could be settled

Sweep absolute JMP targets across 16-byte and physical row boundaries, and capture page-on/page-off streams spanning boot ROM, RAM and I/O DTACK. Measure the strobe and IRQ sample against the master clock.

## Current implementation choice

Use Gearlynx stream eligibility and costs where observed, including direct-JMP continuation, with separate physical invalidation for another DRAM master. Use board-selected effect/sample ticks within the receipt and apply device DTACK as a stretch. Use the Gearlynx pre-write reset timing with the sequential discount disabled until MAPCTL changes. Write MAPCTL directly when testing readback and enable.
