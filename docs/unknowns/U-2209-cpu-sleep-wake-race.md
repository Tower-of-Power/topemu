---
system: lynx
component: "Mikey/Suzy ownership"
question: "What is the exact handoff tick after CPUSLEEP, and which CPU access occurs first if a Mikey IRQ and Suzy completion overlap?"
impact: medium
filed_from: "[Lynx CPU specification](../../crates/top-6502/src/lib.rs) (issue #379)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2209 — CPUSLEEP and Suzy wake races

- System — `lynx`
- Impact — medium
- Source keys and contract — Lynx CPU specification (`crates/top-6502/src/lib.rs`), S-LYNX-CPU #379, M-LYNX epic #370

## Question

What is the exact handoff tick after CPUSLEEP, and which CPU access occurs first if a Mikey IRQ and Suzy completion overlap?

## Why it matters

The order decides the first CPU strobe after sleep, how far an in-flight sprite has progressed, and whether a second CPUSLEEP can grant Suzy the bus again.

## What the references say

Gearlynx at `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` accepts zero writes with a busy, bus-enabled Suzy, cleared completion and no active Mikey IRQ. IRQ and completion each clear sleep, with only completion latching Suzy-done (`src/mikey_inline.h:457–476,1641–1655`, `src/suzy_inline.h:1592–1621`). The regular wake uses the next opcode check (`src/gearlynx_core_inline.h:31–53`, `src/m6502_inline.h:46–77`). Felix at `f5a9cda3d056ac5484fc0a3600dae4d574c62dc9` also uses pending IRQ and Suzy-done to gate the handoff (`libFelix/Mikey.cpp:354–363`), and Holani at `7871f5cc6a26cf458f1adaaf54c4ccbd3ab3e338` tests the zero-write, busy and enable conditions (`src/mikey/mod.rs:671–683`). lynx-tests release 1.4.9 at `b583dc43d532d3c41563a6fa35420614fbcead89` exercises early IRQ, resleep, pending IRQ and denied Suzy bus permission (`sdoneack/tests.s:458–569`).

## How it could be settled

Vary Timer 6 completion across the last Suzy grant and CPUSLEEP write. Compare I clear and set, nonzero sleep writes, bus disabled and SDONEACK writes before and after the coincidence.

## Current implementation choice

Complete the CPUSLEEP write, hold the next CPU proposal and let eligible Suzy work proceed. Release sleep on either source. Preserve Suzy-done when completion occurs and take the ordinary opcode-time IRQ decision with I masking. Keep intermediate ownership and latched wake state across save and restore.
