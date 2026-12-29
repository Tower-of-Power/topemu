---
system: arcade
component: "Midway Zeus — Watchdog and reset causes"
question: "Which edge services the watchdog, what is the timeout and which domains reset?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6363 — Watchdog and reset causes

## Question

Which edge services the watchdog, what is the timeout and which domains reset?

## Why it matters

A missing watchdog hides deadlocks. A spurious reset can destroy a diagnostic
sequence.

## What the references say

I p. 39 documents watchdog audits. B 477–480,530–533,864,890 suggests a cause
bit and ignores a possible service write.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

On a test cabinet lengthen service intervals under a synthetic workload. Probe
reset lines, clock continuation and cause-bit clearing on read, write and
power cycle.

## Current implementation choice

No Zeus driver yet. Track cause separately from reset. Do not select a timeout
from a frame count.
