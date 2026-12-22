---
system: pce
component: "Drive mechanics"
question: "How do seek latency, lead-out and buffer-overrun recovery differ between original, Super and Duo mechanisms?"
impact: medium
impact_note: "stream deadlines and read retries."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1664: CD seek, sector read and overrun timing by mechanism

## Question

How do seek latency, lead-out and buffer-overrun recovery differ between original, Super and Duo mechanisms?

## Why it matters

During slow CPU reads or graphics/audio streaming, software can observe the recovery delay and disc position. Extra-long discs go beyond the measured fit.

## What the references say

Shadoff measured seeks and Mesen2 follows the fit with discrete band boundaries. Its sector cadence is 75/s and the overrun delay is about 290 ms. Mednafen has a different transfer rate and retry interval. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Measure first-byte times for adjacent, cross-band and end-of-disc reads across the mechanisms. Withhold ACK past a sector period and compare the retry time.

## Current implementation choice

Use the documented Mesen2 fit, 75-sector cadence and 290 ms retry.
