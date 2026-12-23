---
system: 32x
component: "SH-2 pipeline"
question: "Does the SH-2 load-use slot split fire only when the load destination is the next instruction's destination (manual prose), or on any use of that r..."
impact: high
impact_note: "every tight SH-2 loop is timed by this rule"
---
# U-0026 — SH-2 load-use stall: which operands trigger it

- System: `32x`
- Component: SH-2 pipeline
- Impact: **high** — every tight SH-2 loop is timed by this rule
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Does the SH-2 load-use slot split fire only when the load destination is the next instruction's destination (manual prose), or on any use of that register (manual figure 7.9 and Table 5.8 note 5)?

If only destinations count, two groups are still open: (1) does a pointer that the next instruction updates count as its destination, as in `STC.L SR,@-Rn`, `LDS.L @Rn+,PR`, `MOV.L @Rm+,Rn` and the stack pointer of `RTE`; (2) does the system register written by `LDS Rm,PR`, `LDS Rm,MACH` or `LDS Rm,MACL` count after a load of that register?

## Why it matters

This decides cycle counts for the most common pattern in 32X renderers (load, then use). The English manual contradicts itself, so every core has silently picked a reading; dual-SH-2 render budgets (Doom Resurrection, OpenLara class) shift by the difference.

## What the references say

- **docs/research/sh2-deep-dive.md, §3.3 and §9 item 1** — prose (§7.5) says destination-only; figure 7.9 draws the stall on `ADD R1,R2` after `MOV.W @R0,R1` (source use); Table 5.8 note 5 matches the figure. 'The stall is real. Which registers cause it is not settled by the English extract' (`official` that a stall exists; `unknown` which operands). Which Saturn core implements which reading was not audited.

## How it could be settled

Self-measuring SH-2 ROM (E1.7, FRT/HV-timed): run load-use pairs in all operand roles (source, destination, both, SR-flag, back-to-back loads, MAC exception cases from §7.5), count slot splits, store the truth table in save RAM. Include a load of Rn followed by each post-increment and pre-decrement form on Rn, a load of R15 before `RTE`, and `LDS.L @Rn+,PR` before `LDS Rm,PR`. Document alternative: the Japanese programming-manual page for §7.5 may resolve the translation conflict without hardware.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::load_source_stalls`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`). The operand table is `operands` in `crates/top-sh7604/src/pipeline.rs`. Under the destination-only reading, `MOV.x Rm,@-Rn` counts its pointer; the other pointer updates and the `LDS Rm` destinations do not. The stage reference (`crates/top-sh2-reference/src/decode.rs`, `reg_use`) counts them all, so the two models differ there until this is measured.
