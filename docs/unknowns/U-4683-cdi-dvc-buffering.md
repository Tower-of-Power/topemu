---
system: cdi
component: "Digital Video Cartridge"
question: "How fast do the decoders take data, how much do they hold, and when do picture and sound start and stop?"
impact: medium
impact_note: "sound against picture, and streams that run dry or overflow"
filed_from: "[CD-i research note](../research/cdi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4683 — Buffers and timing of the cartridge decoders

## Question

How fast do the decoders take data, how much do they hold, and when do picture and sound start and
stop?

## Why it matters

The driver sends the stream in blocks when a decoder asks for them. The size of the buffers and the
time of each request decide whether playback is smooth.

## What the references say

MAME at commit `6d6de13e5f38`: a request moves a whole block over DMA channel 1 at once
(`src/mame/philips/cdidvc.cpp:147`); the video starts 1000 periods of the 45 kHz clock after the
play command and stops 100 periods after the pause command (`src/devices/video/mcd251.cpp:48`). The
file gives no source for these two numbers (reference behaviour, one witness).

## Current behaviour

Nothing is implemented.

## How to resolve

Measure on a real cartridge the time from the play command to the first picture, and between two
requests.
