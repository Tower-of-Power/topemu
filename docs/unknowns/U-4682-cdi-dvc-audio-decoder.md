---
system: cdi
component: "GSC38GG307 audio decoder"
question: "What are the registers, commands, status and interrupts of the cartridge's audio decoder?"
impact: high
impact_note: "sound of all full-motion video"
filed_from: "[CD-i research note](../research/cdi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4682 — Registers of the cartridge's audio decoder

## Question

What are the registers, commands, status and interrupts of the cartridge's audio decoder?

## Why it matters

The audio decoder has its own stream selection, attenuation and start time, and it shares the
interrupt line with the video decoder.

## What the references say

No official register description was found. MAME at commit `6d6de13e5f38`,
`src/devices/sound/gsc38gg307.cpp`, has a working model for MPEG-1 layer II at 44.1 kHz (reference
behaviour, one witness). In `src/mame/philips/cdidvc.cpp:200` the audio decoder's vector wins when
both decoders ask at once. The files were opened to locate the evidence and have not been read in
full.

## Current behaviour

Nothing is implemented.

## How to resolve

As for the video decoder ([U-4681](U-4681-cdi-dvc-video-decoder.md)).
