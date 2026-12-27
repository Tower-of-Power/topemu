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

How does the cartridge program turn Portfolio's 32-bit presentation time
into a 33-bit decode target for reordered pictures and across wrap? Does it
use any other argument bits? When does it associate the command with the
incoming bytes? Does it carry fractional ticks, and which events advance
or clear the prediction?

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
§2.4.3).

The [Portfolio driver](../specs/tdo/fmv-cartridge.md) §9, claim 15
(`official (vendor source)`), sends the unpadded byte count and an
optional 32-bit PTS before starting DMA. It waits for acceptance. This
does not establish the program's execution time, choice of target or
arithmetic. U-3741 tracks the loaded program version.

## How it could be settled

Compare the command arguments in the matching program documentation with a
driver trace for an I, P, B group with distinct presentation and decoding
times. Move the packet boundary across a picture start code. At 24000/1001
pictures per second, omit several stamps and sweep the clock by one count
at the repeat edge. Repeat with a damaged picture and a sequence end.

## Current implementation choice

At queued dispatch, interpret the fields the driver writes and let the
caller select the decode target from a valid PTS before decoding those
bytes. Ignore unused bits. An empty packet consumes no stamp slot.
Direct submission of lengths and targets remains available. The
standalone model advances in coded order on each
consumed picture, including a rejected one. A deferred picture keeps its
target. Add the preceding picture's duration in quarter ticks of the MPEG
90 kHz time base, comparing whole ticks against the chip counter. Resume
without a prediction after a sequence end or an unknown picture rate.
The next explicit stamp always takes precedence.
