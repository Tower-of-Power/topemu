---
system: 32x
component: "SH-2 MAC / multiplier"
question: "What spacing is required before reading MACH/MACL after MAC operations, and in what order do MAC.W/MAC.L operands appear on the bus (including cach..."
impact: medium
impact_note: "DSP-style inner loops in 32X renderers"
---
# U-0045 — MACH/MACL read spacing and MAC operand bus read order

- System: `32x`
- Component: SH-2 MAC / multiplier
- Impact: **medium** — DSP-style inner loops in 32X renderers
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What spacing is required before reading MACH/MACL after MAC operations, and in what order do MAC.W/MAC.L operands appear on the bus (including cache interaction)?

## Why it matters

Multiply-accumulate is the renderer inner loop. The manual only says a following multiply contends; read spacing beyond that was not extracted, and MAME fails MAC read-order cases (open bus and cache) without modelling the bus — so no current oracle can sign this off.

## What the references say

- **docs/research/sh2-deep-dive.md, §3.4/§3.7 and §9 items 25/27** — contention ranges `official` (Tables 5.7/5.8/7.2); 'Spacing of MACH/MACL reads beyond that note was not extracted'; Belmont audit: MAME DRC/interpreter MAC and MA/IF failures unexplained beyond 'the core does not model the bus' (`single-source` audit; `sh2test` source not obtained).
- **docs/research/sh2-deep-dive.md, §10.2(b)** — proposed pipeline/MAC suite must be hand-written from manual §7; MAME is excluded from that oracle set.

## How it could be settled

Self-measuring SH-2 ROM (E1.7): back-to-back MAC sequences with swept MACH/MACL read distances, timed by FRT; operand order checked indirectly through cache-state probes after MAC reads. Store spacing table in save RAM. Obtain `sh2test` source if possible to convert the audit's failing lines into directed vectors.

## Current implementation choice

The current choice is implemented in `crates/top-sh7604/src/master.rs` (`Config::early_mac`) and `crates/top-sh7604/src/isa.rs` (`IsaHypotheses::reverse_mac_bus`). The 32X selects it in `crates/top-core/src/x32/pair.rs` (`CONFIG`).
