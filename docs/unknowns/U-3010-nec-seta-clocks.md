---
system: snes
component: "SETA oscillator and instruction rates"
question: "What are the effective instruction rates on identified ST010 and ST011 boards?"
impact: high
impact_note: "The execution rate fixes mailbox completion and the S-CPU/DSP ordering at exact cuts."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3010 — SETA oscillator and instruction rates

- System — `snes`
- Impact — high
- Source keys and contract — [S-SNES-NEC](../../crates/top-core/src/snes/chips/nec_dsp.rs), #908, M-SNES D1/D6 (#651)

## Question

What are the effective instruction rates on identified ST010 and ST011 boards?

## Why it matters

The execution rate fixes mailbox completion and the S-CPU/DSP ordering at exact cuts.

## What the references say

**Single-source (Mesen2)** uses 11 MHz for ST010 and 22 MHz for ST011
(`Core/SNES/Coprocessors/DSP/NecDsp.cpp:26–31,152–179`). ares and
bsnes v115 agree on 11 MHz for ST010 and select 15 MHz for ST011
(`mia/medium/super-famicom.cpp:358–359` and
`bsnes/heuristics/super-famicom.cpp:109–112`). MAME 0.289 configures
10 MHz and 15 MHz (`src/devices/bus/snes/upd.cpp:309–322`).
Photos show a 22 MHz marking for an ST010 board. The
[oscillator survey](https://forums.nesdev.org/viewtopic.php?p=120327)
reports divide-by-two on ST010 and an undivided 15 MHz oscillator for
ST011. Oscillator markings give input frequency evidence. The effective
rates need a matching instruction or strobe capture. This extends
[U-1576](U-1576-seta-clock-revisions.md) for the two NEC SETA parts.

## How it could be settled

Capture the oscillator and host-visible strobe edges for repeatable
mailbox transactions on photographed 1DS0B-01, -20 and -10 specimens.
Use a known instruction count to establish the instruction/oscillator
ratio while recording the console master clock.

## Current implementation choice

Use 11 MHz and 22 MHz respectively for the Mesen2 timing profile.
