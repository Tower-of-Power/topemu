---
system: snes
component: "BS-X stock BIOS handoff state"
question: "At the stock town-to-guest handoff, which CPU, memory, MCC and receiver states are guaranteed for flash and PSRAM execution?"
impact: medium
impact_note: "A direct launch could enter a guest program with different initial state or choose an inappropriate entry point."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3050 — BS-X stock BIOS handoff state

- System — snes
- Impact — medium
- Source keys and contract — [BS-X and Sufami Turbo specification](../../crates/top-core/src/snes/chips/bsx_st.rs), S-SNES-BSX-ST #918, M-SNES #651. Numbered references below use the specification's keys.

## Question

At the stock town-to-guest handoff, which CPU, memory, MCC and receiver states are guaranteed for flash and PSRAM execution?

## Why it matters

A direct launch could enter a guest program with different initial state or choose an inappropriate entry point.

## What the references say

Mesen2 [2] uses the base ROM for .bs. The public snes9x interface [10] documents a direct launch and a town launch. The header documentation [8] describes execution and intro flags. There is no stock handoff capture establishing equivalence between the modes.

## How it could be settled

Use a project-authored pack program that records guest entry state after ordinary town launch and identify which values remain stable across initial saves and boot profiles.

## Current implementation choice

Use town boot for stock service media. Require a verified independent entry and explicit identity for direct-launch media per note 8.
