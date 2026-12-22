---
system: lynx
component: "CPU IRQ and BRK"
question: "At which CPU and master-clock phases can a line change select IRQ, including during a hold, an I-flag update, BRK, or a run of one-cycle reserved NOPs?"
impact: high
filed_from: "[Lynx CPU specification](../../crates/top-6502/src/lib.rs) (issue #379)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2205 — IRQ sample phase and BRK collision

- System — `lynx`
- Impact — high
- Source keys and contract — Lynx CPU specification (`crates/top-6502/src/lib.rs`), S-LYNX-CPU #379, M-LYNX epic #370

## Question

At which CPU and master-clock phases can a line change select IRQ, including during a hold, an I-flag update, BRK, or a run of one-cycle reserved NOPs?

## Why it matters

The interrupt boundary selects the stacked return PC, affects flag updates and can change the first handler access in raster and timer code.

## What the references say

Gearlynx at `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` samples after fetching the opcode and adds an IRQ entry after that instruction, with special treatment for RTI and one-cycle NOPs. A request selected at BRK fetch produces BRK followed by the selected IRQ (`src/m6502_inline.h:32–109,125–134`, `src/m6502_opcodes_inline.h:140–169`, `src/m6502_opcodes.cpp:416–426`). Holani at `7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338` uses a cycle pipeline and can discard BRK at the opcode boundary (`src/mikey/cpu.rs:529–614,638–647`). lynx-tests release 1.4.9 at `b583dc43d532d3c41563a6fa35420614fbcead89` checks a held Timer 6 IRQ delayed past CLI, reserved NOP suppression and BRK fall-through (`cpu/tests.s:144–207,321–364,727–926`, same-author expectations). The BRK probe uses a NOP signature and reports a constant P byte, so a CPU trace must check the stack separately.

## How it could be settled

Sweep Timer 6 phase and injected IRQ assertion/deassertion across a chosen CPU instruction, with and without a display/refresh hold. Record the vector low/high fetches, stack writes, relative phase and first handler fetch.

## Current implementation choice

Implement the Gearlynx opcode-completion selection and RTI resample described in the header, with seven cycles per IRQ or BRK entry. Keep the two entry frames when BRK executes with an already-selected IRQ. Choose board sample ticks through the receipt until measured.
