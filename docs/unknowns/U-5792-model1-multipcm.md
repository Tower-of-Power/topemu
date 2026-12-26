---
system: arcade
component: "Model 1 MultiPCM voice behaviour"
question: "Which register extensions, sample flags, rates and bank timing apply to the 315-5560?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5792 — MultiPCM voice behaviour

## Question

Which register extensions, sample flags, rates and bank timing apply to the 315-5560?

## Why it matters

Pitch, release and tremolo differences affect both PCM devices and shared chip validation.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[P 9–36, 75–201] assigns tremolo to 0A and exposes envelope registers. [P0 139–171] uses
07. [Y 52–66, 540–635] models interpolation and loop phase.
The [System 32 research](../research/system32/README.md#9-sound-and-media) records
the 07 interpretation and a clamp for higher register numbers. Check both
claims on the same device before sharing a register decoder.

## How it could be settled

Capture isolated voice output with writes to 07 and 0A, all selector holes, octave
transitions, packed samples, header flags, retriggers and a mid-loop bank switch.

## Current implementation choice

The [shared chip](../../crates/top-multipcm/src/lib.rs) provisionally uses 07 for attack
and first decay, 0A for tremolo and ignores writes above 0A or through slot holes.
Both boards supply their own sample reads. The [synthetic tests](../../crates/top-multipcm/src/tests.rs)
pin this choice pending a hardware capture.
