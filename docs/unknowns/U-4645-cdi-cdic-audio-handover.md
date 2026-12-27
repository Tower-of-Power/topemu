---
system: cdi
component: "CDIC audio routing"
question: "Which samples and decoder history survive a simultaneous sound map fetch and direct sector, and which coding bits does the chip accept?"
impact: medium
impact_note: "map refills, sound transitions and nonstandard audio sectors"
filed_from: "[CDIC quirks 9, 14 and 16](../../crates/top-cdic/src/lib.rs) (issue #2801)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4645 — CDIC audio handover

## Question

When a selected disc sector and a memory buffer are due together, does the
player decode both, and what happens to the predictors and de-emphasis?
Does bit 7 of the coding byte inhibit playback? Can the sector timer run
without producing samples?

## Why it matters

A program can stream audio from RAM while it reads the disc. A turnover
can coincide with a write to the same bank. The order affects the refill
interrupt and the first samples after the transition.

## What the references say

The Green Book, chapter IV §3.2.4 (official), reserves coding bit 7. It
specifies the audio format, without describing the CDIC's RAM arbitration.

MAME at `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (single source),
`src/mame/philips/cdicdic.cpp:496-560`, `:819-836`, `:1204-1232` and
`:1464-1465`, arms the audio timer before the sector timer at the same
frequency. Map start clears predictor and de-emphasis history. A selected
disc sector cancels the map and inherits the predictors. The timers alone
do not establish the order on a player.

The coding masks in `src/mame/philips/cdicdic.h:122-140` leave out bit 7.
In `cdicdic.cpp:369-428` and `:708-761` the timer handles 16-bit and
44.1 kHz encodings that the reference cannot play. There is no hardware
evidence for the output in those cases.

## Current implementation choice

The map uses the RAM contents before disc delivery and before a bus write
ending on that tick. Its predictors and turnover interrupt survive direct
audio taking over the output. A map start or resume clears de-emphasis
at the first buffer so the preceding sound keeps its filter until then.
The decoder ignores bit 7. The timer counts 16-bit and 44.1 kHz formats
without starting new samples. An untimed buffer advances to the next bank
on the following edge. Only a map treats `FF` as its end marker.

## How to resolve

Fill the last pair of a map buffer with opposite pulses. Schedule a
direct sector with zero residuals and filter 1 at the same turnover and
one period to either side. Capture the line output, ABUF, XBUF and both
banks on a Mono-I player. Repeat with emphasis, toggle bit 7, and time
the next refill interrupt for each unsupported coding.
