---
system: lynx
component: "CPU reset"
question: "What bus cycles precede the reset-vector reads in Mikey, and what CPU state is stable across power-on and reset with the retail boot ROM?"
impact: low
filed_from: "[Lynx CPU specification](../../crates/top-6502/src/lib.rs) (issue #379)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2206 — Reset phase and pre-vector bus cycles

- System — `lynx`
- Impact — low
- Source keys and contract — Lynx CPU specification (`crates/top-6502/src/lib.rs`), S-LYNX-CPU #379, M-LYNX epic #370

## Question

What bus cycles precede the reset-vector reads in Mikey, and what CPU state is stable across power-on and reset with the retail boot ROM?

## Why it matters

The reset cycle sequence affects the boot timing and determines which initial values must come from the deterministic session seed.

## What the references say

Gearlynx at `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` loads the vector directly, sets I, clears D and initializes the unspecified registers from its power-on random state (`src/m6502.cpp:147–190`). Holani at `7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338` uses a reset microsequence with stack reads and both vector bytes (`src/mikey/cpu.rs:570–601,638–647`). The WDC datasheet §§3.11 and 3.16 describe its own reset and vectors.

## How it could be settled

Capture power-on or controlled reset on each model with RAM/ROM selection and CPU bus strobes visible. Repeat warm reset during CPU operation and while Suzy owns the bus.

## Current implementation choice

Use the Gearlynx reset state and vector order, with deterministically seeded unspecified state. For bus tracing use the shared seven-cycle reset boundary and CMOS D/I defaults until measured.
