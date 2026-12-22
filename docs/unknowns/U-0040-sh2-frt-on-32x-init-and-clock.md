---
system: 32x
component: "SH-2 FRT on 32X"
question: "On the 32X: which net drives FTI, does the mandated FRT init write E2 to TOCR or TCR, and is the free-running counter actually clocked afterwards?"
impact: high
impact_note: "ROADMAP E1.7 timing uses the SH-2 timer"
---
# U-0040 — SH-2 FRT on 32X: FTI net, mandated init register, and whether FRC ticks

- System: `32x`
- Component: SH-2 FRT on 32X
- Impact: **high** — ROADMAP E1.7 timing uses the SH-2 timer
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

On the 32X: which net drives FTI, does the mandated FRT init write E2 to TOCR or TCR, and is the free-running counter actually clocked afterwards?

## Why it matters

ROADMAP E1.7 self-measuring ROMs time behaviour with the HV counter / SH-2 FRT. If FRT is unusable or halted on 32X, the template must use the HV counter or 32X timers instead. Emulators currently diverge: jgenesis stores registers without a counter, ares ticks FRT/WDT every step.

## What the references say

- **docs/research/sh2-deep-dive.md, §6.4 and §9 item 15** — mandated init values are in MAR-32 (`official`); the E2 row is ambiguous (TCR description, TOCR abbreviation; E2 is a legal TOCR image, not a legal TCR write); 'Which net FTI is tied to on the 32X was not found (`unknown`). Until that net and the TOCR/TCR question are known, the counter is halted by the mandated init is not established.' Bulletin #10 requirement is `single-source` via `sega-32x.md`.
- **docs/research/sh2-deep-dive.md, §6.4** — jgenesis FRT is a register file (`single-source`); ares ticks both FRT and WDT (`single-source`). 'Those are different policies.'
- **ROADMAP.md, E1.7** — self-measuring ROMs 'time behaviour with the HV counter / SH-2 FRT and store results in save RAM' (project plan, not hardware evidence).

## How it could be settled

Self-measuring ROM (E1.7) with a fallback clock: perform the mandated init exactly as printed, then read FRC twice separated by a calibrated HV-counter interval; store both reads in save RAM. If FRC never moves, repeat with external-clock select to test the FTI net. Document route in parallel: 32X Hardware Manual R8 (docs-census §3.1, top priority acquisition) may print the init table without the R4 ambiguity.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
