---
system: snes
component: "Satellaview per-edition broadcast dependencies"
question: "For each stock edition and event, which missing data are required for code progress, which provide contemporaneous cues or audio, and which were preserved in the pack?"
impact: high
impact_note: "The launcher needs to distinguish an offline-startable image from a complete original session and diagnose missing data without promising playability."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3051 — Satellaview per-edition broadcast dependencies

- System — snes
- Impact — high
- Source keys and contract — [BS-X and Sufami Turbo specification](../../crates/top-core/src/snes/chips/bsx_st.rs), S-SNES-BSX-ST #918, M-SNES #651. Numbered references below use the specification's keys.

## Question

For each stock edition and event, which missing data are required for code progress, which provide contemporaneous cues or audio, and which were preserved in the pack?

## Why it matters

The launcher needs to distinguish an offline-startable image from a complete original session and diagnose missing data without promising playability.

## What the references say

The MAME pack list [5] identifies SoundLink editions. Preservation accounts [9] distinguish live PSRAM data, such as Ancient Stone Tablets assets, from live audio and describe separate practice or reconstructed editions. Per-revision progress, exact dependencies and the complete catalog remain unknown.

## How it could be settled

Cross-reference archived program guides and capture documentation against exact media hashes. Record controlled offline observations without adding commercial payloads to the repo.

## Current implementation choice

Apply the evidenced broadcast labels in note 8. Give unclassified releases unknown status and keep alternate editions distinct by identity.
