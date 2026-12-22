---
system: lynx
component: "CPU extra cycles"
question: "Where does each decimal adjustment or RMW modify cycle drive the bus, and does it assert a read strobe when its address selects a side-effecting register?"
impact: medium
filed_from: "[Lynx CPU specification](../../crates/top-6502/src/lib.rs) (issue #379)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2203 — Decimal and read-modify-write extra cycles

- System — `lynx`
- Impact — medium
- Source keys and contract — Lynx CPU specification (`crates/top-6502/src/lib.rs`), S-LYNX-CPU #379, M-LYNX epic #370

## Question

Where does each decimal adjustment or RMW modify cycle drive the bus, and does it assert a read strobe when its address selects a side-effecting register?

## Why it matters

Decimal and RMW code can touch mapped hardware. Cycle totals alone leave I/O effects and grant ordering unspecified.

## What the references say

Gearlynx at `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` counts an additional ADC/SBC cycle and charges the RMW modify slot, without a corresponding bus operation (`src/m6502_opcodes_inline.h:27–69,90–100,312–358,384–405`, `src/m6502_timing.h:25–65`). Felix at `f5a9cda3d056ac5484fc0a3600dae4d574c62dc9` repeats the data read for decimal zero-page arithmetic and RMW (`libFelix/CPU.cpp:411–424,441–509`). SingleStepTests `wdc65c02/v1` at `2f6980a2d95757486c7bee24355c360e40e2a224` gives repeat effective-address reads and decimal immediate tails at $007F for ADC and $0000 for SBC. Published Lynx CPU test expectations establish the intended BCD results but leave the strobe phase unknown.

## How it could be settled

Capture ADC and SBC immediate and memory forms with D clear and set, then RMW on a location whose value differs on consecutive reads. Compare data used for the result and count reads/writes. Repeat at a Mikey read-sensitive register and a page boundary.

## Current implementation choice

Use the Gearlynx extra cycle and one RMW output write. Use the provisional WDC addresses, with first-read input for RMW, a discarded second read, and a single write of the result. Treat elapsed cycles without an observable bus strobe as an unresolved interface case.
