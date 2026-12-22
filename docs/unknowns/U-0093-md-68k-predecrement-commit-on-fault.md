---
system: md
component: "MC68000 predecrement / address error"
question: "Has An already been updated when a predecrement access address-errors?"
impact: medium
impact_note: "the fault frame's address register, and the frame base when An is A7"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0093 — Has An already been updated when a predecrement address-errors?

- System: `md`
- Component: MC68000 predecrement / address error
- Impact: **medium** — the fault frame's address register, and the frame base when An is A7
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

For each predecrement family in the 68000 spec §4.4, has `An` already been written back when the access takes an address error? The successful-path rules are specified. This is only the fault path. The wider fault-frame question (stacked PC, IRD, SSW, every register class) is [U-0088](U-0088-md-68k-address-error-fault-state.md).

## Why it matters

If `An` is `A7`, an early commit moves the frame base, which is why thousands of corpus faults do not sit at entry SSP minus 14. A test that checks `A0–A6` after a faulting `-(An)` will reject the wrong family rule. The successful-path table must not be copied onto the fault.

## What the references say

- **crates/top-m68000/src/execute/mod.rs §4.4** — `EA = An_at_entry - step` is computed whether or not `An` has already been written back. On a successful instruction the families (source `-(An)`, `MOVE` to `-(An)`, read-modify-write to `-(An)`, `MOVEM` to `-(An)`) are specified, with citations to MAME `move_l_as_paid_ip` and MC68000PRM p. 4-128 for the `MOVEM` initial-value store. "If the access takes an address error, whether that write-back has already happened is unknown per family." The corpus shows `A0–A6` changing on some address-error tests and 2,718 frames whose final SSP is not entry SSP minus 14. Those counts were not split by opcode (`SingleStepTests/m68000@64b2531`, 55,606 records). Confidence: successful path `consensus` of the cited cores and the manual. Fault path `unknown`.
- **docs/research/reviews/spec-m68000-review-sol.md** — "Fault paths can expose different register commits. Document how the address generator computes EA separately from updating An, and which update occurs before or after a successful bus transfer for each predecrement family." The review did not produce the per-opcode split either. Its 329-of-6,948 base mismatches are the same phenomenon as the spec's 2,718, on a sample.

## How it could be settled

The same opcode-stratified pass as U-0088, restricted to mode `100` (predecrement). Diff precise Moira against MAME first. Silicon is a self-measuring ROM that fault-address-errors each family and stores `An` (and SSP when `An` is `A7`) from the handler into save RAM.

## Current specification choice — 2026-11-30

FQ found agreement on the predecrement register deltas for every sampled odd access, including separate source/destination faults and reversed long transfers. Apply the [fault-path table](../specs/md/m68000-fault-paths.tsv). The measured postincrement disagreements are recorded under U-0088. A board run remains outstanding.
