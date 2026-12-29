---
system: arcade
component: "Vs. System board revisions and audio routing"
question: "Which RP2A03 silicon revisions shipped across MDS-01..05 boards, and how do UniSystem and DualSystem cabinets mix and filter APU audio?"
impact: low
impact_note: "Noise Mode 1 availability on early boards and DualSystem stereo/mono speaker mix"
filed_from: "[NES-based arcade boards hardware research](../research/nes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6169 — Vs. board revisions, RP2A03 silicon lots, and DualSystem audio mix

## Question

1. Did early 1984 Vs. System boards (`MDS-01`/`MDS-02`) ship with revisionless
   `RP2A03` silicon (lacking periodic Noise Mode 1, as in `U-1135`) or only
   `RP2A03E`/`RP2A03G`?
2. On Vs. DualSystem boards, do Master and Slave always share one `21.477272 MHz`
   oscillator (locked phase) or can any revision carry two independent crystals,
   and what analog filtering and left/right vs mono mixing topology drives the
   cabinet speakers?

## Why it matters

`top-apu` already supports both `NtscRp2a03Rev0` and `NtscRp2a03G`; knowing
which revision belongs to each board recipe fixes sound-effect accuracy.
Confirming single-crystal lock on DualSystem validates running Master and Slave
on one exact `472,500,000 / 11 Hz` tick grid without clock drift.

## What the references say

TopEmu's `top-apu` header (`crates/top-apu/src/lib.rs:21-22`) notes `RP2A03` /
`RP2A03E` / `RP2A03G` across Vs. boards. `S1` and `M1` model DualSystem CPUs on
the same nominal `21.477272 MHz` clock (`consensus`) and output two audio
channels, but exact per-revision analog amplifier response and rev-0 CPU
population remain undocumented (`single-source`).

## How it could be settled

Audit surviving `MDS-01..05` PCB photos and service schematics (`S1`) for
crystal count, `RP2A03` date codes/revisions, and audio amplifier stage
component values.

## Current implementation choice

No driver yet. Plan uses a single locked `21.477272 MHz` crystal domain with
`NtscRp2a03G` default (selectable per board profile) and equal-gain stereo
(Master left, Slave right) with an optional mono cabinet mix in presentation.
