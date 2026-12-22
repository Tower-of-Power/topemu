---
system: md
component: "MC68000 prefetch queue"
question: "After a status-register write, which refilled word does the queue keep?"
impact: medium
impact_note: "self-modifying copies of an instruction that writes SR or CCR"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0089 — Which word a status-register refill keeps in the prefetch queue

- System: `md`
- Component: MC68000 prefetch queue
- Impact: **medium** — self-modifying copies of an instruction that writes SR or CCR
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

After `MOVE` / `ANDI` / `ORI` / `EORI` to `SR` or `CCR`, the bus reads `P+length` and then `P+length+2`. MAME loads the first of those words into `IRC` and `IR`. Moira's read helper discards it. Which word executes if that location was rewritten between the original prefetch and this refill?

## Why it matters

The addresses and function codes already agree, so a bus trace does not grade the question. A self-modifying test of the first refilled word cannot be graded until this is closed. Ordinary non-overlapping code is unaffected.

## What the references say

- **crates/top-m68000/src/engine.rs §3.2 and §9 item 10** — The two program reads are at `P+length` and `P+length+2`, not at a fixed `P+2` and `P+4`. Address agreement is `consensus`: SingleStepTests status-update files, review sample of 1,685 cases, and precise Moira `67e7a46` (`MOVE Dn,SR` and `MOVE Dn,CCR` read `P+2` then `P+4`; `MOVE #imm,SR` reads `P+4` then `P+6`). What the queue holds after the first read is `unknown`.
- **docs/research/reviews/spec-m68000-review-sol.md** — Current MAME `m68000-sip.cpp` (the review's upstream snapshot) loads the first read into IRC and IR. Moira `MoiraDataflow_cpp.h:849-860` discards the word in its read helper. "Its bus addresses and FC agree in the probes, so that agreement cannot settle the self-modifying-code result."
- **crates/top-m68000/src/lib.rs §11** — Writing to `P+2` is invisible to a word already in `IRC`. A self-modifying test of the refilled word "cannot be graded until the unknown is closed."

## How it could be settled

One precise-Moira run and one MAME run of the same self-modifying word, to pin the disagreement. If they still disagree, a Mega Drive test ROM that rewrites the refill address and stores which opcode ran, into save RAM. A logic analyser is the backup if the ROM cannot see the queue except through that opcode.

## Current specification choice — 2026-11-30

FQ resolves the model choice. FX executed the replacement opcode fetched at P+length for all eight status operations. Apply [§3.2](../../crates/top-m68000/src/engine.rs). Silicon confirmation of the FX/MAME result remains open.
