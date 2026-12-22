---
system: mcd
component: "Gate-array refresh / BIOS timing"
question: "What is the real gate-array DRAM refresh interval, and what mechanism makes some Japanese Mega CD BIOS revisions race at boot?"
impact: medium
impact_note: "boot reliability per BIOS revision"
---
# U-0024 — Gate-array refresh interval and the Japanese BIOS timing race

- System: `mcd`
- Component: Gate-array refresh / BIOS timing
- Impact: **medium** — boot reliability per BIOS revision
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What is the real gate-array DRAM refresh interval, and what mechanism makes some Japanese Mega CD BIOS revisions race at boot?

## Why it matters

BlastEm ships a placeholder refresh constant with a TODO for logic-analyser captures, and acknowledges a rare Japanese-BIOS race (workaround: reset). BIOS-revision-dependent boot failure is exactly what a multi-model emulator (Model 1/2/CDX/Wondermega class) must not guess.

## What the references say

- **docs/research/emulator-census.md, §2.1 (BlastEm) and §3.2 item 10** — `#define REFRESH_INTERVAL 259` with '//TODO: do some logic analyzer captures' (`segacd.c:21-22`); Japanese CD BIOS race in 1.0.0 release notes (`single-source`); MAME notes a `megacdj` RAM-interleave conflict; Genesis Plus GX/ares boot all regions cleanly.

## How it could be settled

Hardware-lab: logic-analyser capture of refresh cycles on a real Mega CD gate array, plus boot-trace comparison across Japanese BIOS revisions (1.x/2.x) on MCD1 and MCD2 hardware. A self-measuring ROM can bound the observable effect (RAM-retention timing) but cannot see refresh directly; the analyser capture is the settling evidence.

## Current implementation choice

Step 5b's default Word RAM profile reserves CD oscillator edges [0,12) of
each 768-edge period. This models the 3/192 graphics-budget ratio in the
gate-array spec (§7) on the nominal Sub clock. The CPU refresh phase and
wait are still unknown. Period and duration are selectable, are part of the
machine identity, and can be tested independently of the ownership wait.
Strict mode reports this entry when refresh stretches a Word RAM access.
