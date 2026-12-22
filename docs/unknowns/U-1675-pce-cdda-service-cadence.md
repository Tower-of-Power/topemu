---
system: pce
component: "CD-DA sample cadence relative to CD interface service"
question: "How does the fitted CD unit phase its 44.1 kHz stereo sample clock and subcode progression relative to the interface's master-clock service?"
impact: unrated
filed_from: "issue #500"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1675 — CD-DA sample cadence relative to CD interface service

## Question

How does the fitted CD unit phase its 44.1 kHz stereo sample clock and
subcode progression relative to the interface's master-clock service?

## Why it matters

A rounded period drifts relative to PSG, ADPCM and the CPU sample latch.
A different initial phase can move audio/subcode transitions across a
tied IRQ sample or meter read.

## What the references say

The [CD audio spec](../../crates/top-core/src/pce/cd/audio.rs) §6 records
the nominal 44.1 kHz rate and a single-source reference with a
three-master-clock service quantum and a rounded 487-master-clock
comparison. It records playback starts resetting the accumulator.
The [CD interface spec](../../crates/top-core/src/pce/cd.rs) §5 relates
subcode progress to the CD-DA sample clock. These rules describe the
reference behaviour; physical sample/CPU phase is unmeasured.

## How it could be settled

Measure CD-DA/subcode transitions against the master clock and IRQ2 across
start, seek, pause and restart on an IFU-30 and an integrated Duo. Use a
synthetic disc with distinct sample edges, record enough sectors to
distinguish accumulated phase drift, and compare the first sample after
seek at multiple request phases.

## Current implementation choice

Use the exact nominal 44.1 kHz period in the PCE grid and publish at the
first eligible CD service edge. Preserve residual credit, seek/start
order, and the separate data-sector timing from the CD spec. Record a
phase-tolerant comparison for audio edge timestamps against a rounded
oracle and compare sample order and disc endpoints directly.
