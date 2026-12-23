---
system: 32x
component: "SH-2 UBC on 32X"
question: "Are the SH-2 user-break controller (UBC) pins broken out on the 32X, and does any shipped 32X program arm the UBC?"
impact: low
impact_note: present on die, unused by known software
---
# U-0042 — UBC availability and use on the 32X

- System: `32x`
- Component: SH-2 UBC on 32X
- Impact: **low** — present on die, unused by known software
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Are the SH-2 user-break controller (UBC) pins broken out on the 32X, and does any shipped 32X program arm the UBC?

## Why it matters

The UBC is the manual's cache-coherency tool (break on write, purge in handler) and a debugger asset. The 32X manual forbids folding user-break into the shared dispatcher, implying awareness of it, but connector availability and shipped use are unestablished. jgenesis has no UBC; Ymir does.

## What the references say

- **docs/research/sh2-deep-dive.md, §6.8 and §9 item 17** — die presence and vector/priority `official`; 'Whether the 32X breaks the UBC pins out to a connector was not found (`unknown`).' Emulator coverage 'was not established. Treat UBC as present on the die and unused by known 32X software until a pinout says otherwise.'

## How it could be settled

Document route: 32X service-manual pinout/schematics. Software survey: scan the 32X corpus (hashes only in-repo) for UBC register writes before scheduling any hardware test. No lab measurement unless a shipped user is found.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::external_break`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
