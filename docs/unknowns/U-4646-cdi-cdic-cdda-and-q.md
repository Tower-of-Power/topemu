---
system: cdi
component: "CDIC CD-DA and subchannel Q"
question: "When do Q, XBUF and the first CD-DA pair appear relative to one another, and when does the decoder report idle after STOP?"
impact: medium
impact_note: "track changes, status polling and synchronization of audio with program events"
filed_from: "[CDIC quirks 17 and 18](../../crates/top-cdic/src/lib.rs) (issue #2801)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4646 — CD-DA frame and Q timing on Mono-I

## Question

Does XBUF announce Q for the frame entering the audio path or a neighbouring
frame? Does a bad Q check code delay that indication or leave old bytes in
RAM? How much queued sound plays after STOP, and how long does AUDCTL
continue to report busy?

## Why it matters

Software can follow a track by reading Q on each interrupt. A one-frame
offset moves its cues by 13⅓ ms. A status poll can also race the start
of a sound map after the last frame.

## What the references say

The Philips Green Book, chapter II §§2.1 and 2.5 and chapter IV figure
IV.2 and §5.2 (official), describes the tracks, Q and the 44.1 kHz stereo
path. It gives no register timing for this chip. The driver study by
cdifan, `cdichips` at `c1cf836421146bc20b2972d8ee7f608da39030a0`,
`ims66490cdic.md:73-91` (single source), describes 75 frames per second
with twelve bytes per subchannel.

MAME at `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a` (single source),
`src/mame/philips/cdicdic.cpp:351-367`, `:496-513`, `:838-862`,
`:975-1013`, `:1032-1051`, `:1204-1219` and `:1305-1317`, queues one
frame, sets a two-period status count, generates position Q and signals
completion in one sector callback. It cannot settle how a player handles
an unreadable Q packet.

## Current implementation choice

Commit Q and assert XBUF on the delivery edge. Start the 588 pairs on
the next available sample edge, including a coincident edge. STOP lets
those pairs finish. An AUDCTL query reports idle two sector edges after
the last delivery unless another sound takes over. Reset drops the
remaining pairs and interrupts, retaining chip RAM and converter history.

Preserve supplied Q, including a nonzero packet with a wrong check code.
The normalized frame carries no separate presence bit for Q. Treat twelve
zero bytes in a track as missing and derive a position packet from its
timeline, even if other subchannels are present. This cannot distinguish
an intentionally zeroed packet. Outside a track leave the bytes alone.

## How to resolve

On a Mono-I player, use a test disc with a distinct impulse at the start
of each frame across an index transition. Capture the serial audio,
IN4, DBUF, Q words, XBUF and AUDCTL polls on the same clock. Vary STOP
through one period and repeat with a deliberately bad Q checksum.
