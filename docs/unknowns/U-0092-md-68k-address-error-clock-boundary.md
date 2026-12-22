---
system: md
component: "MC68000 address error"
question: "After the faulting cycle, does silicon idle 8 clocks (54 total) or match the manual's 50?"
impact: medium
impact_note: "every address-error test in the corpus uses the 54-clock boundary"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0092 — Address-error timing on silicon: 54 clocks or the manual's 50

- System: `md`
- Component: MC68000 address error
- Impact: **medium** — every address-error test in the corpus uses the 54-clock boundary
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

After the faulting bus cycle, does real NMOS and CMOS silicon idle 8 clocks before the first stack write (54 clocks in the MAME / SingleStepTests / precise-Moira boundary), or does it match UM Table 8-14's `50(4/7)`?

## Why it matters

The two numbers are different boundaries, not a rounding of one measurement. An implementation checked against the corpus must produce 54 or it fails every address-error vector. That does not make 54 a silicon measurement. The fault-frame *contents* are [U-0088](U-0088-md-68k-address-error-fault-state.md).

## What the references say

- **crates/top-m68000/src/engine.rs §6.2.3 and §9 item 9** — All 55,606 address-error records in `SingleStepTests/m68000@64b2531` have 54 CPU clocks after the logged 4-clock `re` or `we`, with 8 idle clocks before the first stack write and 2 idle clocks between the last two reads. Precise Moira (`67e7a46`, address errors enabled) takes 58 clocks from execution start for an odd `MOVE.W (A0),D0` with no earlier bus cycle (4 + 54). UM Table 8-14 prints `50(4/7)`. The manual does not say which 4 clocks it omits. Confidence: `consensus` for the 54-clock oracle boundary. The silicon boundary is `unknown`.
- **docs/research/reviews/spec-m68000-review-sol.md** — All 6,948 sampled address faults had 54 clocks after the logged four-clock `re/we`. "Define the oracle boundary explicitly and resolve the silicon boundary independently." The review used no physical Mega Drive.
- **crates/top-m68000/src/engine.rs §6.2.3** — The 8-clock `nnnn` before the first stack write is the difference the spec identifies between 50 and 54. That identification is an account of the corpus, not a scope trace.

## How it could be settled

A cycle-counted test ROM: odd word read, then timestamp the handler entry against a free-running counter (VDP HV, or a loop whose length is already pinned). Or a logic-analyser capture from the faulting cycle through the stack writes, on NMOS and on CMOS. Do not close it by re-reading the corpus.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-m68000/src/lib.rs` §9 item 9): an implementation checked against SingleStepTests must produce 54. The silicon number is not claimed.
