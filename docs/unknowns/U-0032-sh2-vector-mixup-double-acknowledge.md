---
system: 32x
component: "32X interrupt encoder"
question: "What mechanism causes the documented external/on-chip interrupt-vector mis-recognition and Bulletin #27's double acknowledge of the same interrupt:..."
impact: high
impact_note: "every 32X interrupt handler is written around it"
---
# U-0032 — Mechanism of external/on-chip vector mix-up and double acknowledge

- System: `32x`
- Component: 32X interrupt encoder
- Impact: **high** — every 32X interrupt handler is written around it
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What mechanism causes the documented external/on-chip interrupt-vector mis-recognition and Bulletin #27's double acknowledge of the same interrupt: SH7604 silicon, the 32X encoder, or both?

## Why it matters

Sega mandates a single shared dispatcher branching on SR because vectors can be mis-recognised. Emulators that deliver clean vectors teach homebrew handlers that will misbehave on hardware; the double-acknowledge variant can double-fire HINT/PWM service.

## What the references say

- **docs/research/sh2-deep-dive.md, §4.6 and §9 item 7** — MAR-32 rules (shared dispatcher, poll factor flags) are `official`; Bulletin #27 double-acknowledge is `single-source` via archived project notes `sega-32x.md` (PDF not opened); 'The manual does not explain the mechanism. `unknown` whether the mix-up is the SH7604, the 32X encoder, or both.'
- **docs/research/docs-census.md, §3.6** — 32X Technical Bulletins #23-#26 and #28-#33 are MISSING from the desk (submitted); #27 is FILE-ONLY. Document recovery is pending.

## How it could be settled

Document route first: obtain and read Bulletin #27's PDF (desk FILE-ONLY; Exodus TechDocs separate scans). Then a self-measuring ROM (E1.7): raise near-simultaneous external (V/H/command/PWM) and on-chip interrupts at swept relative phases, log delivered vectors and double-acknowledges into save RAM. The sweep distinguishes encoder races from CPU acceptance behaviour.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::resample_vector`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
