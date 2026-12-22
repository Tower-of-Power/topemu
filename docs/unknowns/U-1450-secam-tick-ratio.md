---
system: a2600
component: "TV standards / timebase"
question: "Decided by ADR-0020 — board-local Md epoch at 160,312,500 ticks/s."
impact: high
impact_note: "SECAM scheduling; rounding silently respeeds every timed effect"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1450 — SECAM colour clock in the Md time domain

- Status — Decided by [ADR-0020](../adr/0020-atari-2600-family.md) on 2026-12-17
- System — `a2600`
- Impact — high
- Source keys and contract — Atari 2600 I/O specification (`crates/top-core/src/a2600/io.rs`), M-A26 epic #317

## Question

How can the Md domain represent SECAM's 3,562,500 Hz TIA clock and 1,187,500 Hz CPU clock exactly? Neither Sega master divides evenly by the TIA frequency. The separate 4,453,125 Hz SECAM video oscillator belongs to colour encoding (I/O §13.1).

## Why it matters

SECAM consoles/games run on this clock. Rounding to 45 ticks/cc silently respeeds SECAM by ≈0.48 % fast on the NTSC master or ≈0.44 % slow on the PAL master (separate errors — not a single figure), rescaling every timed effect; a fractional accumulator touches the scheduler's determinism model for the whole family.

## What the references say

Reference CPU rates agree: NTSC 1,193,182 / PAL 1,182,298 / SECAM 1,187,500 Hz (consensus: Stella ConsoleTiming, Gopher2600 clocks.go, Woodgrain Wizard survey). NTSC 3,579,545 Hz = MD-NTSC master/15 exactly and PAL 3,546,894 Hz = MD-PAL master/15 within <1 Hz, so both fit 45 ticks/cc (plan D2). SECAM 3,562,500 Hz does neither. No reference faces this problem because none shares an Md domain.

## Verification

Check that 312 normal lines span 23,712 CPU cycles at 1,187,500 Hz (about 50.0801 fields/s). Check the same duration after splitting and restoring a run.

## Current implementation choice

Use a board-local Md epoch of 160,312,500 ticks/s. Each colour clock takes exactly 45 ticks and each CPU cycle takes 135. The tag stays Md. This settles the scheduling of the nominal clock. Physical crystal tolerance is outside this decision.
