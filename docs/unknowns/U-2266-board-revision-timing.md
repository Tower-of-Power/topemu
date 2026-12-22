---
system: lynx
component: "Board revision timing"
question: "Which chip and PCB revisions match the two reference profiles, and are further timing differences measurable?"
impact: medium
impact_note: board selection and cycle timing
filed_from: "[Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs) (issue #386) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2266 — Lynx board revision IDs and timing profiles

- System — `lynx`
- Impact — medium
- Source keys and contract — [Atari Lynx board I/O specification](../../crates/top-core/src/lynx/mod.rs), S-LYNX-IO #386, M-LYNX epic #370

## Question

Which production Mikey/CPU and Suzy revisions map to the model IDs, MAPCTL readback and Rockwell bit instructions, and is there any additional timing difference at identical programmed settings?

## Why it matters

An early or late board may require a profile distinct from its case label. Wrong timing or opcode support changes guest execution.

## What the references say

Atari drawings C104019 rev C and C104247 rev 1 and the hint book give a 16 MHz system reference. The lynx-tests page-mode guide reports distinct I/II MAPCTL readback, and its CPU ROM probes Rockwell bit operations. Gearlynx selects CPU profile at reset, returns `$01/$02` for MIKEYHREV and `$01` for SUZYHREV (`src/gearlynx_core.cpp:1265–1274`, `src/m6502.cpp:147–152`, `src/mikey_inline.h:101–102`, `src/suzy_inline.h:345–346`, pin 29d44b8). The public observations do not cover every PCB and chip lot.

## How it could be settled

Record IC markings and PCB revision. Run `cpu.lnx`, `page-mode.lnx` and an ID/clock probe on early and late boards. Capture crystal and LCD timing at the same timer settings and cross-reference #379/#380.

## Current implementation choice

Use explicit Gearlynx I and II profiles with the common nominal master clock. Preserve measured MAPCTL behaviour and dispatch opcode/timing details to the CPU and Mikey specs.
