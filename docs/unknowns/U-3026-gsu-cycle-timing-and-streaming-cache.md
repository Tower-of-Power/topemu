---
system: snes
component: "Super FX cycle latencies"
question: "What are real-hardware cycle counts for `MULT`/`UMULT`, RAM loads (`LDB`/`LDW`/`LM`/`LMS`), streaming cache-line fills and pixel-cache writeback overlap?"
impact: medium
impact_note: "polygon frame pacing and S-CPU/GSU synchronization."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3026 — Super FX cycle latencies: MULT, RAM loads, streaming cache fill and pixel writeback

- System — `snes`
- Impact — medium
- Source keys and contract — S-SNES-GSU (issue #911), `crates/top-core/src/snes/chips/superfx.rs`, M-SNES epic #651

## Question

What are the real-hardware master-clock latencies for `MULT`/`UMULT` across `(CLSR, MS0)`, RAM data loads (`LDB`/`LDW`/`LM`/`LMS`), instruction-cache line fills (upfront 16-byte stall vs streaming alongside execution, plus whether a miss also pays a 1/2-clock hit step), and asynchronous secondary pixel-cache writeback overlap?

## Why it matters

Frame-rate pacing in polygon-heavy titles (*Star Fox*, *Stunt Race FX*, *Doom*, *Winter Gold*) and cycle-accurate S-CPU/GSU synchronization depend on instruction and memory-bus wait counts.

## What the references say

For `MULT`/`UMULT`, Mesen2 (`Gsu.Instructions.cpp:298`) always adds `1` clock when `MS0 = 1` and `2` clocks when `MS0 = 0` regardless of `CLSR`; ares, bsnes v115 (`instructions.cpp:229`) and FXPAK v1.12.0 (`gsu.v:464`) add `0` when `MS0 = 1` and `1` (`CLSR = 1`) or `2` (`CLSR = 0`) when `MS0 = 0`; MAME 0.289 (`superfx.cpp:1165–1168`) adds `2` when `MS0 = 0` and `0` when `MS0 = 1`. On cache misses, Mesen2 (`Gsu.cpp:340–344`) charges `80`/`96` fill clocks *plus* `1`/`2` hit clocks, whereas ares and bsnes v115 (`memory.cpp:44–55`) charge only `80`/`96`, and Fullsnes notes that hardware streams cache bytes alongside execution (filling trailing bytes after jumps and leading bytes on unaligned targets). All four emulators charge 0 additional bus cycles for RAM data loads (`LDB`/`LDW`/`LM`/`LMS`) beyond syncing pending writes, whereas Fullsnes lists 6–11 cycles; all four also execute secondary pixel-cache flushes synchronously rather than overlapping them with cached ALU instructions.

## How it could be settled

Time tight loops of `MULT`/`UMULT`, `LDW`/`LM`, cache misses (aligned and unaligned branch targets), and `PLOT` interleaved with cached `NOP`s against the S-CPU H/V beam counters on real GSU-1 and GSU-2 hardware.

## Current implementation choice

Follow Mesen2 timing as the provisional reference contract (`MULT` `1`/`2` clocks by `MS0`; cache miss `80+1` / `96+2`; RAM loads `0` extra clocks; synchronous pixel-cache flushes) (`crates/top-core/src/snes/chips/superfx.rs`, §4).
