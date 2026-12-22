---
system: mcd
component: "CD seek / access latency"
question: "What are the minimum seek, command-transition and access latencies (and status-report timing) on each mechanism: MCD1, MCD2, CDX, X'Eye?"
impact: high
impact_note: titles freeze or skip scenes on wrong values
---
# U-0020 — CD seek and access latency per drive mechanism

- System: `mcd`
- Component: CD seek / access latency
- Impact: **high** — titles freeze or skip scenes on wrong values
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the minimum seek, command-transition and access latencies (and status-report timing) on each mechanism: MCD1, MCD2, CDX, X'Eye?

## Why it matters

Thirteen CDD seek/playback records in known-bugs trace freezes and skipped scenes to seek modelling (Thunder Storm FX, Radical Rex, Panic!/Switch, Final Fight CD class). Each mechanism has different mechanics; a single latency table cannot be right for all of them.

## What the references say

- **docs/research/docs-census.md, §12** — no source exists; status `unknown` for every mechanism.
- **docs/research/known-bugs.md, Open hardware questions and rows CD-001/CD-002/CD-004 to CD-008** — practical failures and firmware differences isolate the question; model-specific minimum timings are explicitly requested (`single-source`).
- **docs/research/known-bugs.md, rows CD-017/CD-023** — console comparisons exist for Word RAM ownership and STOP/BUSREQ behaviour (`hw-measured`), showing this class of timing is measurable on hardware.

## How it could be settled

Self-measuring Mega CD ROM (E1.7, sub-CPU side): issue scripted seek/play/stop sequences, timestamp CDC/CDD status transitions against the gate-array timer, and store per-mechanism latency tables in backup RAM. Repeat per mechanism (MCD1, MCD2, CDX, X'Eye). Optical media required; flash-cart CD emulation (Mega EverDrive Pro class) is not a substitute for seek mechanics.

## Current implementation choice

Both physical non-strict profiles use the adopted reference curve from
[`crates/top-core/src/mcd/cdd.rs` §4.1](../../crates/top-core/src/mcd/cdd.rs):
`12 + floor(abs(target - current) * 120 / 270000)` report periods
(`single-source`, G, cited there). This replaces the eleven-sector constant
in profile v4. Generated-media tests pin zero, one-frame and 270,000-frame
distances, both directions, the last seeking edge and mid-seek File restore.
This is not a measured law for any physical mechanism. Strict mode still
stops with U-0020 when the Sub CPU writes TC9 of a seek (3 or 4) command.
