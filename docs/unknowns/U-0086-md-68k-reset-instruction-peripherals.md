---
system: md
component: "MC68000 RESET / board reset tree"
question: "Which chips does the 68000 RESET instruction reset on MD1 discrete boards?"
impact: medium
impact_note: "homebrew or rare software that executes RESET"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0086 — Which MD1 chips the 68000 RESET instruction actually resets

- System: `md`
- Component: MC68000 RESET / board reset tree
- Impact: **medium** — homebrew or rare software that executes RESET
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On Mega Drive Model 1 discrete boards (VA0–VA6), which chips does the main 68000's `RESET` instruction reset: the discrete YM2612, the Z80, the VDP, the 315-5309 I/O, cartridge `/VRES`, the Mega CD expansion port? FC1004 / Model 2 is a separate, already-described case.

## Why it matters

`RESET` pulses `/RESET` for 124 CPU clocks and does not pulse `/HALT`, so the CPU itself stays up. Software that uses the instruction as a peripheral reset will work on one board generation and not the other. The CPU-side contract (132 clocks, registers preserved, one prefetch at `P+4`) is specified and is not this question.

## What the references say

- **crates/top-m68000/src/engine.rs §7.2 and §9 item 8** — On FC1004 / Model 2, Nuked-MD (`Nuked-MD@594ca2a:md.c:104-108`, `fc1004.c:87-89`) shows `o_reset` does not reset internal VDP, PSG, YM3438, I/O, arbiter, or TMSS; those follow `i_sres`. So `RESET` on that ASIC is a 132-clock delay. Confidence: `single-source` (gate-derived model of that ASIC).
- **Same sections** — On Model 1 discrete boards, `/VRES` goes to the cartridge slot (B27) and the expansion port, and `/MRES` resets VDP/YM2612/I/O/Z80. Whether the `RESET` instruction drives those nets on each VA is "unverified across all board revisions". Neither BlastEm (`genesis.c` passes `reset_handler = NULL`) nor ares (`ares/md/cpu/cpu.cpp`) resets MD peripherals. Confidence: `unknown`.
- **docs/research/reviews/spec-m68000-review-sol.md, errata item 8** — Moira confirms the 132-clock CPU instruction and one prefetch. "No board reset measurement was made." The 124-clock pin pulse is `official` (MC68000UM §5.5).
- **crates/top-m68000/src/engine.rs §7.2** — Mega CD sub-CPU `RESET` is described as resetting CDD/CDC/PCM through the gate array (`single-source` / `consensus` of BlastEm `segacd.c` and the Sega CD hardware manual). That sub-CPU path is not the MD1 question.

## How it could be settled

Self-measuring ROM on real MD1 VA0, VA3, and VA6, plus one MD2: write a recognisable state into the YM2612, VDP, I/O, and Z80 RAM, execute `RESET`, and store what survived in save RAM. A logic analyser on `/VRES` versus `/MRES` during the pulse separates "pin wiggles" from "chip actually cleared".

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-m68000/src/lib.rs` §7.2): do not reset Mega Drive peripherals on `RESET`. FC1004 is a delay only. The MD1 discrete case is the open half and must not be filled in by copying the ASIC result.
