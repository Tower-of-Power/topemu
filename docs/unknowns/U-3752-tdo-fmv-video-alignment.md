---
system: tdo
component: "FMV cartridge, Woody video input"
question: "When does Woody sample and clear the video skip bits, and do skipped halfwords occupy its write FIFO?"
impact: medium
impact_note: "alignment and backpressure across consecutive video packets"
filed_from: "[Woody video input](../../crates/top-tdo/src/fmv.rs) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3752 — Woody video DMA alignment

## Question

When does Woody sample and clear each skip bit? Can a skipped halfword
temporarily occupy FIFO space? Can a transfer start while data from the
preceding one is still waiting for the CL450?

## Why it matters

An extra halfword changes every following picture offset relative to its
packet stamp. If padding takes FIFO space, the last RAM word may have to
wait even when all its video bytes would fit.

## What the references say

The [video input references](../../crates/top-tdo/src/fmv.rs) 1–2
(`official (vendor source)`) give the 16-byte capacity and the Portfolio
driver's programming sequence. It sets bits 22 and 21 as needed and can
start the next write at DMA completion without explicitly clearing the
previous skips. This establishes the expected payload, but leaves the
internal discard point and latch timing open. U-3743 tracks the separate
question of request thresholds.

## How it could be settled

Alternate aligned and halfword-offset buffers with distinct padding.
Capture the control register, RAM acknowledgements and CL450 port writes
across the boundary. Stall the chip with one halfword of FIFO space left
and compare transfers with and without a trailing skip. Read back the
control register after the first word, last word and final chip write.

## Current implementation choice

The standalone bridge takes effective skip bits for each transfer.
It admits a whole RAM word when its payload fits and queues only that
payload. Each chip write consumes one halfword on acceptance. A new
transfer may start once all RAM words have arrived. Neither register
readback nor request timing is inferred from this storage rule.
