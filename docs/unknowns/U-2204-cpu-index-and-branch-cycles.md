---
system: lynx
component: "CPU addressing"
question: "Which indexed instructions on real Mikey take a crossing penalty, and where are the extra read strobes in indirect JMP and the Lynx II bit branches?"
impact: medium
filed_from: "[Lynx CPU specification](../../crates/top-6502/src/lib.rs) (issue #379)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2204 — Indexed crossing, indirect JMP and bit-branch bus timing

- System — `lynx`
- Impact — medium
- Source keys and contract — Lynx CPU specification (`crates/top-6502/src/lib.rs`), S-LYNX-CPU #379, M-LYNX epic #370

## Question

Which indexed instructions on real Mikey take a crossing penalty, and where are the extra read strobes in indirect JMP and the Lynx II bit branches?

## Why it matters

Lynx raster code may rely on fixed indexed timing. Incorrect speculative read addresses also change access to mapped registers.

## What the references say

Gearlynx at `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` adds no indexed-read or indexed-shift crossing cycles and uses six cycles for both indirect JMPs. Lynx II bit branches get a taken and crossing surcharge (`src/m6502_timing.h:25–65`, `src/m6502_inline.h:329–383`, `src/m6502_opcodes_inline.h:102–118`). SingleStepTests `wdc65c02/v1` at `2f6980a2d95757486c7bee24355c360e40e2a224` adds the indexed crossing read in the cases enumerated in the header. Holani at `7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338` uses five cycles for JMP (abs) (`src/mikey/cpu.rs:1285–1291`), and Felix at `f5a9cda3d056ac5484fc0a3600dae4d574c62dc9` places a bit-branch dummy after the displacement and keeps its total fixed (`libFelix/CPU.cpp:1770–1780`).

## How it could be settled

Probe crossing and noncrossing absolute and indirect indexed reads and shifts, and both JMP-indirect forms. On an identified bit-op unit, sweep BBR/BBS taken state, displacement and target page while recording addresses and cycle count.

## Current implementation choice

Use Gearlynx cycle totals and effective addresses. Use the compatible WDC strobe sequences and remove only the indexed crossing dummy listed in the header. Use WDC for indirect-JMP and bit-branch strobe addresses pending capture.
