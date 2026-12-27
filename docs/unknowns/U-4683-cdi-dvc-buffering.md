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

The buffer limit differs: MAME reports a full input at 65,536 bytes and queues eight pictures, and
CDi_MiSTer reports it above 62,000 (`rtl/vmpeg/fmv/mpeg_video.sv:418`) and limits the correction of a
picture period to one eighth (`:1000`). The chip has 524,288 bytes for the input and the picture stores together
(MCD251TS/D). Three pictures of 352 by 288 leave 68,096 of them.

How the board derives the 45 kHz clock is not documented either. The MCD270 makes 90 kHz from the
disc clock (its summary, page 2-239), and the MCD251 takes 90 kHz on a pin. Notes on a real player say
that the audio counter follows the disc. That points at the disc crystal. More in
[the cartridge specification](../../crates/top-cdi/src/dvc.rs).

## Current behaviour

The cartridge counts 45 kHz from reset. The video timer sets both video
`TIM` and audio `POLL` after eight times the programmed value plus eight
clocks. The default is 448 clocks. A write to either `VTIM` or `TRLD`
starts a full period at that bus effect, following MAME `6d6de13e5f38`,
`src/devices/video/mcd251.cpp:244`, `:288-291`, `:968-973` and `:1106-1121`
(single source). In `CDi_MiSTer` `5f4cc9efa645`,
`rtl/vmpeg/vmpeg.sv:864-887` and `:1011-1017`, only `TRLD` resets the count
and the timer follows the next decoder clock edge. Stream buffering and
presentation timing remain open.

## How to resolve

Measure on a real cartridge the time from the play command to the first picture, and between two
requests. Write a new timer value halfway through a period and measure
the delay to the next poll with and without a reload write.
