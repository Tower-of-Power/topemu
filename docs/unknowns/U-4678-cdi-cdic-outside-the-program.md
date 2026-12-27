---
system: cdi
component: "CDIC and drive"
question: "What does the CDIC get when it reads a lead-in, runs past the end of the disc, or finds a frame of another kind than it asked for?"
impact: medium
impact_note: "software that waits for an error, and programs that look at the main channel of a lead-in"
filed_from: "[CD-i machine assembly](../../crates/top-machine-cdi/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4678 — CDIC: reads outside the program area

## Question

What does the CDIC get when it reads a lead-in, runs past the end of the disc, or finds a frame of
another kind than it asked for? Four parts:

1. the main channel, the first entry and the running time of a lead-in read;
2. a read at or after the lead-out, or without a disc: silence, an error, or empty sectors;
3. an audio frame during a data read, and a data frame during CD-DA;
4. the subcode channels R to W in the buffer when a frame has none.

## Why it matters

The disc driver of the system software polls or waits for an interrupt. If the chip reports an
error and the machine stays silent, the player waits for ever where a real one shows a message.

## What the references say

The *CD-i Full Functional Specification*, chapter II §2.2 and §2.5, gives the entries of the table of
contents and their order. It recommends, but does not require, Mode 2 sectors in the lead-in
(official). Nothing was found about how the CDIC reports an error.

MAME at commit `6d6de13e5f38`, `src/mame/philips/cdicdic.cpp:763-1012`, derives the entry from the
position asked for, delivers frames of any kind, and has no path for a read past the end
(emulator, read). It replaces the first words of a CD-DA buffer by the subcode only when the image
has subcode.

## Current behaviour

Lead-in frames have a zero main channel, the entry follows from the time asked for, and that time is
the running time. A read outside the disc (past lead-out or in a density-map gap), an uncorrectable
Form 1 sector, a data-track sector without sync, or a read without a disc aborts the active CDIC
read and clears `DBUF` bit 14 without raising `XBUF`, flipping buffers or disturbing RAM sound maps
or active DMA, while muting disc-sourced audio cleanly (see also [U-4649](U-4649-cdi-cdic-error-paths.md)).
Mode 1 sectors and unsynced audio frames delivered to data commands land in `DATA_BUFFER` without
Mode 2 subheader interpretation or `ADPCM_BUFFER` splitting. `PLAY_CDDA` on a data track delivers Q
and `XBUF` while muting CD-DA audio output. R to W are passed on only when the frame has one of
them set.

## How to resolve

Read the lead-in, the first frames after the lead-out and an audio track with the data commands on a
real player, and record the buffers, DBUF and the interrupts. The disc driver of a system ROM may
show which errors it expects.
