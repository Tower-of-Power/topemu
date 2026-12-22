---
system: md
component: "MC68000 address error"
question: "Per instruction, what PC, IRD, SSW, and register commits does an address error stack?"
impact: medium
impact_note: "faulting MOVEM and predecrement frames the tests reject"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0088 — Address-error fault frame: stacked PC, IRD, SSW, register commits

- System: `md`
- Component: MC68000 address error
- Impact: **medium** — a faulting MOVEM, predecrement, or indexed EA otherwise stacks a frame the tests reject
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

For each instruction class, when a word or long access is odd: what PC is stacked, which of `An` (and any other register) has already been written, and which `IRD` and status-word are latched? Predecrement-only visibility of that `An` write is [U-0093](U-0093-md-68k-predecrement-commit-on-fault.md). The 54-versus-50 clock boundary is [U-0092](U-0092-md-68k-address-error-clock-boundary.md).

## Why it matters

There is no rule in the 68000 spec §4.4 or §6.2.4 that names the stacked PC. Moira and MAME disagree on some of those paths, including indexed `MOVEM`. An implementation that stores "whatever the internal counter happens to hold" will fail a stratified oracle and still not be silicon.

## What the references say

- **crates/top-m68000/src/group0.rs §6.2.4** — Across 55,606 address-error records in `SingleStepTests/m68000@64b2531`, `stacked_PC - P` is `+2` (37,554), `+4` (12,547), `+6` (2,809), `+8` (1,340), `+10` (85), plus a long tail of other offsets including negatives (45, 105, −99, −103, −39, each under 20). The seven write *offsets within the finished frame* match in all 55,606 records. In 2,718 of them the frame base is not the entry SSP minus 14. Confidence: those counts are `consensus` of the MAME-derived corpus with itself. They are not `hw-measured`. The per-instruction map is `unknown`.
- **docs/research/reviews/spec-m68000-review-sol.md** — A 6,948-record sample found the same shape, and 329 of that sample had a pre-fault base that was not entry SSP minus 14. Moira `MoiraExec_cpp.h:2595-2613,2645-2670,3574-3583,3662-3687` (`67e7a46`) shows mode- and phase-specific adjustments and disagreements with MAME, indexed `MOVEM` stacked PC among them. The review's limits section: the corpus is MAME-derived, with no silicon capture, and does not prove fault-time PC/SSW/register commits.
- **crates/top-m68000/src/engine.rs §6.2.3** — Stack order after the fault transaction is specified (PC low, SR, PC high, IRD, address low, SSW, address high), from MAME `state_bus_error_ip` and precise Moira. That order is not the unknown. Which values those slots hold, per opcode, is.

## How it could be settled

First, without a console: stratify the 55,606 SingleStepTests address-error records by opcode and mode, and diff precise Moira against MAME on the paths that disagree. That produces an oracle map, still not silicon. Then a self-measuring ROM on a Mega Drive (and the Mega CD sub-CPU): take a deliberate odd access in each class, and store stacked PC, SR, IRD, SSW, and `A0–A7` in save RAM from the address-error handler. The corpus cannot replace that run.

## Current specification choice — 2026-11-30

FQ replays all 55,606 records against FX. Use the per-form, per-access PC/IR/SSW/SR/register rules in [§6.2.4](../../crates/top-m68000/src/group0.rs). Silicon arbitration remains open for the five measured differences.
