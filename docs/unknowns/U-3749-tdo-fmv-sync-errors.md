---
system: tdo
component: "FMV cartridge, CL450"
question: "Which bitstream errors can the CL450 report before deferring an early picture or skipping a late B picture?"
impact: low
impact_note: "interrupt ordering and recovery on damaged, time-stamped streams"
filed_from: "[CL450 host interface](../../crates/top-cl450/src/lib.rs) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3749 — CL450 synchronization and error detection

## Question

Does a detectable error take priority over the clock comparison? In particular,
does the program notice a sequence error code after a picture it would skip?

## Why it matters

An error can raise the data error interrupt and change the picture held for
display. A timing skip alone does neither in the current model.

## What the references say

The [cartridge spec](../specs/tdo/fmv-cartridge.md) §§6–7, claims 12 and 14
(`official` for the standard program) describes timing and damage separately.
It gives no order between them. U-3747 covers the set of detectable errors.

## How it could be settled

Feed the same short group with a malformed header, a bad slice or a terminating
sequence error code in separate runs. Move its B picture target across both
edges of the synchronization window. Compare interrupt status and the held
picture before and after the next display period on a cartridge.

## Current implementation choice

Check predictor availability, header validity and a terminating sequence error
code before asking for the target. Check slices only on a decode. An early
picture can therefore report slice damage when retried, while a late B picture
can pass without its slices being examined.
