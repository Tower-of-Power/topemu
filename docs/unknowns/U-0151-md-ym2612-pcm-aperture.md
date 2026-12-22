---
system: md
component: "YM2612 / YM3438 PCM"
question: "Inside a channel-6 cell, which slots can `$2A` and `$2B` still change?"
impact: medium
impact_note: "PCM drivers write many times per frame"
filed_from: "YM2612 spec review on 2026-11-30"
---
# U-0151 — Where inside a CH6 cell a PCM write takes effect

- System: `md`
- Component: YM2612 / YM3438 PCM
- Impact: **medium** — sample-playback drivers write `$2A` many times per frame
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Inside each four-slot channel-6 output cell, which slots can a write to `$2A` change, and which slots can a write to `$2B` change? Does that aperture differ between a discrete YM2612, a discrete YM3438, and the integrated FM in FC1004-class and later parts?

## Why it matters

The die-derived model substitutes the live PCM code into the channel-6 cell and captures pan at the start of the cell. Kabuto measured an effective PCM sample only once per frame, and the phase of that sample differed between the MD1 and MD2 boards he tried. A driver that updates `$2A` mid-cell gets a different pin waveform under those two readings. This refines [U-0009](U-0009-md-fm-psg-register-timing-truth.md). The ladder and the unverified factor-of-three normalization are a separate claim; they apply to whatever code the multiplexer has already selected.

## What the references say

- **Nuked-OPN2 `335747d78cb0`** — `hw-measured` for the die schedule: channel 6 occupies one four-slot cell per FM frame, PCM replaces that cell while `$2B.7` is set, and the stored code updates from the data strobe. A drive of that model put a nonnegative code on the last three cell slots for the YM3438 profile and on the last slot only for the YM2612 profile.
- **Kabuto, hardware notes** — `hw-measured` on the boards he tried: PCM is effectively sampled once per frame, and the sample phase is not the same on MD1 and MD2. The notes do not resolve the aperture inside the cell, and they do not separate `$2A` from `$2B`.
- **BlastEm `1935a96634f8`** — `single-source`. PCM updates on a data write while DAC is enabled. That is a coarser rule than the cell.

## How it could be settled

A self-measuring ROM writes `$2A` and, in a second pass, `$2B`, at a swept offset from a Timer A edge, one slot at a time through the channel-6 cell. Capture MOL/MOR on a discrete YM2612 and on an FC1004 board. A discrete YM3438 swap is a third capture if the part is on the bench. Store the first slot whose pin code changes. Compare that edge with the once-per-frame reading before changing the normative aperture.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).
