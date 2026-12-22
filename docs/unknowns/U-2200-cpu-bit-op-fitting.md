---
system: lynx
component: "CPU profile"
question: "Which Mikey revisions implement RMB/SMB/BBR/BBS, and do any Lynx II units share the Lynx I decode?"
impact: high
filed_from: "[Lynx CPU specification](../../crates/top-6502/src/lib.rs) (issue #379)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2200 — Mikey revision and Rockwell bit instructions

- System — `lynx`
- Impact — high
- Source keys and contract — Lynx CPU specification (`crates/top-6502/src/lib.rs`), S-LYNX-CPU #379, M-LYNX epic #370

## Question

Which Mikey revisions implement RMB/SMB/BBR/BBS, and do any Lynx II units share the Lynx I decode?

## Why it matters

A different profile changes instruction length, memory writes, branches and IRQ acceptance on 32 opcode bytes. The selected profile is part of replay and savestate identity.

## What the references say

Gearlynx at `29d44b8045c45575d1b587188a3d3d2b8dc56ea9` selects by Lynx I or II (`src/m6502_functors.cpp:23–34,308–350`, single-source (Gearlynx)). lynx-tests release 1.4.9 at `b583dc43d532d3c41563a6fa35420614fbcead89` supplies four distinguishing signatures (`cpu/tests.s:638–724`, `cpu/main.c:45–60`, same author). Felix implements bit ops in one CPU model (`libFelix/CPU.cpp:498–553,1770–1857` at the pinned revision). Neither that choice nor the test expectations establish a production cutoff. The legacy MAME Lynx driver configures a single G65SC02 (`src/mame/atari/lynx.cpp:78–83` at `043dda967f580d5d926124c2f866b9e5ce46f663`).

## How it could be settled

Run the four bit-0 probes on named boards, recording Mikey markings, HW revision readback, and the diagnostic bytes. Repeat all eight bits and capture bus traces for each instruction class.

## Current implementation choice

Select the no-bit profile for Lynx I and the bit-op profile for Lynx II. The no-bit profile executes the affected bytes as one-byte, one-cycle NOPs that defer IRQ acceptance.
