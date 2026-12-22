---
system: md
component: "MC68000 MOVEM"
question: "Does a nonempty MOVEM.L from memory read an extra word at the end, or the first address twice?"
impact: medium
impact_note: "the extra read has side effects on the VDP and on I/O"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0090 — Where a nonempty MOVEM.L from memory does its extra word read

- System: `md`
- Component: MC68000 MOVEM
- Impact: **medium** — the extra read has side effects on the VDP and on I/O
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Does a nonempty long `MOVEM` from memory read one extra word after the last register, or does it read the first address twice?

## Why it matters

An extra data read is not free on a Mega Drive: a VDP or I/O location changes state when it is read. An odd address on an empty mask still takes an address error either way; the nonempty long case is the one the cores split. The Mega CD sub-CPU has the same instruction and different peripherals behind it.

## What the references say

- **crates/top-m68000/src/execute/control.rs §5.3.8 and §9 item 5** — MAME (`mame@460cd42:m68000-sip.cpp` `movem_l_ais_list_ip`), ares (`ares@1875ec6:ares/component/processor/m68000/instructions.cpp:770-792`), and a review sample of 171 trailing-read sequences in `SingleStepTests/m68000@64b2531` put the extra word at `ea + count*size` (at `ea` when the mask is empty). Precise-default Moira (`Moira@67e7a46:MoiraExec_cpp.h:3586-3612`) reads the first address twice on a nonempty `.L` mask. A switch in that core moves the extra read to the end. Confidence: `consensus` of MAME, ares, and the MAME-derived corpus for the trailing read. Hardware is `unknown`. The corpus is not silicon.
- **docs/research/reviews/spec-m68000-review-sol.md, errata item 5** — The default precise Moira executable confirms the duplicate first read. ares shows the trailing-read position. "Keep MAME's order as a specified choice and label remaining hardware uncertainty."

## How it could be settled

A test ROM that points `MOVEM.L` at a location with a visible read side effect (a VDP data-port read is enough if the prefetch/FIFO consequence is recorded) and stores the observed side effect in save RAM. Run it on a Mega Drive and on the Mega CD sub-CPU. Do not grade silicon from the SingleStepTests sample alone.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-m68000/src/lib.rs` §5.3.8): until it is measured, implement the MAME order. One extra 16-bit read immediately past the last transferred word. On `(An)+` that extra read does not add another `+2` to `An`.
