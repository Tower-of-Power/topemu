---
system: tdo
component: "FMV cartridge, CL450"
question: "How does the cartridge program interpret NewPacket and extrapolate a missing picture time stamp?"
impact: medium
impact_note: "which pictures repeat or drop when packets span pictures or stamps are sparse"
filed_from: "[CL450 host interface](../../crates/top-cl450/src/lib.rs) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3750 — CL450 packet timing

## Question

How do the arguments of `NewPacket` encode payload length, stamp validity
and time? How does the driver select between presentation and decoding time
for reordered pictures? Does the program carry fractional ticks, and which
events advance or clear the prediction?

## Why it matters

Applying a stamp to a continuation of an earlier picture shifts the next
comparison by a picture period. Rounding each period separately also builds
up enough error to move a picture across the synchronization window.

## What the references say

The [cartridge spec](../specs/tdo/fmv-cartridge.md) §§6–7, claims 12 and 13
(`official` for the standard program) identifies the queued command and
the previous stamp plus one period rule. The [MPEG decoder
spec](../../crates/top-mpeg1/src/lib.rs) note 13 assigns a stamp to the
first picture that starts in a packet (single source, ISO/IEC 11172-1
§2.4.3). These rules do not establish the cartridge's argument encoding,
choice of target or arithmetic. U-3741 tracks the loaded program version.

## How it could be settled

Compare the command arguments in the matching program documentation with a
driver trace for an I, P, B group with distinct presentation and decoding
times. Move the packet boundary across a picture start code. At 24000/1001
pictures per second, omit several stamps and sweep the clock by one count
at the repeat edge. Repeat with a damaged picture and a sequence end.

## Current implementation choice

Supply elementary payload lengths and already selected decode targets at
explicit events. The standalone model advances in coded order on each
consumed picture, including a rejected one. A deferred picture keeps its
target. Add the preceding picture's duration in quarter ticks of the MPEG
90 kHz time base, comparing whole ticks against the chip counter. Resume
without a prediction after a sequence end or an unknown picture rate.
The next explicit stamp always takes precedence.
