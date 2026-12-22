---
system: mcd
component: "CD-DA / sector clocks"
question: "Which oscillator clocks CD-DA playback and the 75-sector/s disc rate: the Mega CD crystal domain, the MD master clock, or a drive-local clock?"
impact: medium
impact_note: scheduler needs a third clock domain decision
---
# U-0025 — Which oscillator clocks CD-DA samples and the disc sector rate

- System: `mcd`
- Component: CD-DA / sector clocks
- Impact: **medium** — scheduler needs a third clock domain decision
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Which oscillator clocks CD-DA playback and the 75-sector/s disc rate: the Mega CD crystal domain, the MD master clock, or a drive-local clock?

## Why it matters

The scheduler design (ADR-0002) must decide whether CD-DA/sector deadlines form a third rational clock domain. Getting the domain wrong makes long FMV slowly drift against video and PCM.

## What the references say

- **docs/research/reviews/stack-review-fable.md, §2.3** — 'Unknown to record: which oscillator clocks CD-DA and the sector rate. I believe the drive has its own' (`[lead]`, unconfirmed).
- **docs/research/reviews/stack-review-astra.md, §Time** — CD-DA sample and sector deadlines are modelled as integer indices at 44,100 and 75 per second; nominal ratios are model inputs, physical phase requires per-revision evidence.
- **docs/adr/0002-timebase-and-scheduling.md §2.1 and §14** (added 2026-11-29) — The CD domain is "one edge of the Mega CD oscillator", and which oscillator clocks CD-DA is still this entry. The oscillator's frequency and the sub-CPU divider are a different question, [U-0121](U-0121-mcd-oscillator-and-subcpu-divider.md). Confirming 50 MHz would not by itself say that CD-DA uses it.

## How it could be settled

Document route: LC8951/LC7883 and CD-board documentation plus service-manual clock trees (docs-census §2.11/§2.12, §4). Hardware confirmation: frequency-counter measurement of the CD board clocks on MCD1/MCD2, and a long-run drift test (E1.7 ROM logging sector interrupts against the MD HV counter into backup RAM over minutes).

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
