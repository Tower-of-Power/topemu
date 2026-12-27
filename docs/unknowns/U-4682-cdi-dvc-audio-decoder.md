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

No document of the gate array was found. Its registers have the layout of the audio block of the
MCD270, whose addresses Motorola publishes. The map with a mark for each field is in
[the cartridge specification](../../crates/top-cdi/src/dvc.rs).

Still open:

1. `0x18`: the references return 1 while the decoder runs; the MCD270 has the decoder delay there;
2. `0x04`, `0x06` and `0x0E`: the references return the constants 7, `0x0900` and `0x0042`. By the
   MCD270 the first two are a timer and a clock counter, which would not stay constant;
3. status bits 6 and 7, seen on a real player and ignored by the driver;
4. the part of the DSP56001 in the decoding. After each attenuation change the driver puts it back
   into 8-bit DMA from the host, so it receives data;
5. bit 1 of the command, which the driver sets and the references ignore,
6. what a byte access does to the other lane of a command or interrupt register,
   and whether a second frame can discard an unread stream change.

## Current behaviour

The [audio register model](../../crates/top-cdi/src/dvc/audio.rs) follows the
single-source behaviour of MAME `6d6de13e5f38`,
`src/devices/sound/gsc38gg307.cpp:273-289`, `:360-383` and `:410-546`. Both stream
reads change on selection. A decoded frame signals a pending change once, and
the event stays latched until the interrupt register is read. In
`CDi_MiSTer` `5f4cc9efa645`, `rtl/vmpeg/vmpeg.sv:826-836`, a subsequent frame
can clear it. These references share one lineage. Writes merge the driven
lanes. A byte read takes the whole interrupt status word, a board choice
shared with video. An enabled audio request takes priority within the cartridge.

The timer supplies the poll event even without a stream. The DSP interface
accepts attenuation writes. The stream and playback events are inputs to the
register model. The machine has no stream source for them yet (G5, G7).

## How to resolve

Read the three registers of point 2 twice on a real player while sound plays, and `0x18` before and
during play. For point 4, the module `dspcode` of the cartridge ROM is the program of the DSP.
For point 6, select a stream, wait two frames, then read the interrupt status
one byte at a time in each order.
