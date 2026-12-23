---
system: 32x
component: "SH-2 pipeline"
question: "Does RTE incur the one-cycle delay-slot ID stall drawn for BRA/JSR/RTS in figure 7.82, or not?"
impact: low
impact_note: single instruction in interrupt exits
---
# U-0027 — Whether RTE's delay slot stalls ID like other delayed branches

- System: `32x`
- Component: SH-2 pipeline
- Impact: **low** — single instruction in interrupt exits
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Does RTE incur the one-cycle delay-slot ID stall drawn for BRA/JSR/RTS in figure 7.82, or not?

## Why it matters

Interrupt handlers (HINT/VINT/PWM service on 32X) exit through RTE constantly; a one-cycle error per exit is small but systematic, and exact-mode lockstep must match it.

## What the references say

- **docs/research/sh2-deep-dive.md, §3.4/§3.5 and §9 item 2** — Table 5.8 calls RTE a delayed branch (4 states), but RTE is not in the figure 7.82 list, so the ID stall is 'not explicitly drawn' (`official` for the state count; `unknown` for the stall).

## How it could be settled

Self-measuring SH-2 ROM (E1.7): time RTE-plus-slot sequences against BRA-plus-slot controls with the FRT, store cycle deltas in save RAM. Cheap to bundle with the load-use probe ROM.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::rte_id_stall`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
