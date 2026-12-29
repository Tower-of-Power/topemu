---
system: arcade
component: "Cubo CD32 RGB video and JAMMA audio path"
question: "How does the 182-pin expansion board extract 15 kHz analog RGB/sync and mix/amplify Paula and CD-DA audio for JAMMA?"
impact: low
impact_note: "affects sync polarity, mono/stereo mixing, and CD-DA mute level"
filed_from: "[Cubo CD32 hardware research](../research/cubo-cd32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6273 — Cubo CD32 RGB video and JAMMA audio path

## Question

How does the Cubo CD32 rear expansion card derive analog 15 kHz RGB and
composite sync from the retail CD32's 182-pin expansion port, and how does the
JAMMA adapter mix, filter, amplify, and route Paula + Akiko CD-DA audio (mono
speaker on JAMMA pins 10/L vs stereo connector)?

## Why it matters

It governs analogue output fidelity, whether sync polarity affects capture or
presentation, and whether CIA-A port A bit 0 (CD audio mute, inherited open
question `U-4904`) and the audio filter/mixing ratio (`U-4906`) behave
identically to the retail console.

## What the references say

- **C1, C3** (`consensus`): The rear expansion board taps analog RGB video
  (absent externally on the stock retail CD32) and passes video and audio to
  the JAMMA adapter board.
- **Retail CD32** (`U-4904`, `U-4906`): CD-DA/Paula mixing ratio, switchable
  low-pass filter presence, and CD-DA mute polarity remain open on the base
  console as well.

See the [reference list](../research/cubo-cd32/README.md#7-references).

## How it could be settled

Trace the expansion board PCB around the video buffer/sync separator and audio
amplifier ICs, and measure pre-amp L/R balance on a real Cubo CD32 unit.

## Current implementation choice

No driver yet. Plan inherits the retail CD32 digital Lisa RGB888 output and
Paula + CD-DA digital mix until measured.
