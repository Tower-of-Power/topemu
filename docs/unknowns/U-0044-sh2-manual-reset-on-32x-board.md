---
system: 32x
component: "SH-2 reset on 32X"
question: "What reset behaviour can a 32X board actually produce, given NMI is tied high, and does any 32X program depend on the manual-reset/power-on-reset d..."
impact: low
impact_note: no known program depends on it
---
# U-0044 — Manual-reset vs power-on-reset behaviour on a 32X board with NMI tied high

- System: `32x`
- Component: SH-2 reset on 32X
- Impact: **low** — no known program depends on it
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What reset behaviour can a 32X board actually produce, given NMI is tied high, and does any 32X program depend on the manual-reset/power-on-reset differences that exist on the die?

## Why it matters

The chip distinguishes manual from power-on reset (BSC/UBC/frequency registers survive manual reset; a bus cycle in progress is not aborted). The usual 32X wiring cannot produce a Hitachi manual reset. jgenesis notes the question and does not model it; emulator reset buttons currently have no hardware referent here.

## What the references say

- **docs/research/sh2-deep-dive.md, §4.5 and §9 item 26** — chip differences `official`; 32X prohibitions `official`; 'That is a reading of two official sentences, not a scope trace of the reset pin... Whether any 32X program depends on them is `unknown`.'

## How it could be settled

Document route: 32X schematics for the RES/NMI nets (scope-trace equivalent on paper). Software survey before hardware: if no corpus title distinguishes the resets, record the die behaviour in the SH-2 spec and close the board half as 'no known dependence' rather than measuring it.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::manual_reset`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
