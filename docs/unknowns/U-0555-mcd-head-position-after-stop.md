---
system: mcd / 32xcd / mld
component: "CD drive mechanism"
question: "Where is the head after a stop, and what position does a pause, resume or scan sent to the stopped drive report and start from?"
impact: low
impact_note: "position report and seek latency after a stop"
filed_from: "[CDD specification](../../crates/top-mcd/src/cdd.rs), \"Pause, resume and scan\""
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0555 — Mega CD head position after a stop

Source keys are those of the CDD specification. Confidence follows `docs/process/CLEAN-ROOM.md`.

## Question

A stop (TC0 = 1) ends rotation. Where is the pickup afterwards, and which disc position does the drive use when the next command is a pause, a resume or a scan, which carry no address?

## Why it matters

Three things are visible to software:

- the absolute time and track that a pause or resume reports after the stop;
- the first sector that a resume or scan delivers;
- the latency of the next seek, which this model computes from the head position.

Software that seeks to an explicit address after the stop sees only the third. Double Switch (USA) stops the drive through the BIOS standby rule, pauses it, then reads with an explicit address, so it does not depend on the position.

## What the references say

- **G**: a stop puts the head at logical block 0, which is 00:02:00. `single-source`.
- **A**: a stop returns the head to 0 and settles one block later.
- **B**: a stop leaves the head where it was. A pause sent to the stopped drive then seeks to the start of track 1.
- **K `test_cdd2.c:243-253`**: pauses after a stopped report and waits for RS0 = 4. The test is disabled, has no recorded result and does not check the position.

The three models agree only that a pause ends near the start of track 1. None cites a measurement.

## How it could be settled

On a Model 1 and a Model 2, play well into the disc, stop, wait for a stable report, then pause and request the absolute time. Repeat with resume and record the first header delivered. Repeat with a seek to a fixed address after stops at an inner and an outer position, and compare the number of seek reports.

## Current implementation choice

[`crates/top-mcd/src/cdd.rs`](../../crates/top-mcd/src/cdd.rs) adopts G: a stop returns the head to 00:02:00 at once, and the next command starts there. No hack is registered.
