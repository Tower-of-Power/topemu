---
system: arcade
component: "Model 1 Star Wars digital sound"
question: "What clock, command forwarding, stream boundary and mix does the digital board use?"
impact: medium
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5793 — Star Wars digital sound

## Question

What clock, command forwarding, stream boundary and mix does the digital board use?

## Why it matters

Both Star Wars sets need a separate serial receiver and uninterrupted digital audio.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 1920–1928] suggests filtering through the sound CPU. [Z 47–59, 96–99, 150–190, 302–344]
estimates the Z80 clock and models Layer II playback.

## How it could be settled

Trace both serial links, Z80 clock, position counters and DAC word clock with synthetic
streams. Change start and end during a loop and measure channel routing.

## Current implementation choice

No driver yet. Keep digital playback separate from FM and PCM. Verify the decoder and
board with original test data.
