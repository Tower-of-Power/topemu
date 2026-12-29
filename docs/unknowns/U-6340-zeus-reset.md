---
system: arcade
component: "Midway Zeus — C32 reset mapping"
question: "What drives the C32 reset vector and populates low RAM on cold and watchdog starts?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6340 — C32 reset mapping

## Question

What drives the C32 reset vector and populates low RAM on cold and watchdog
starts?

## Why it matters

The first fetch, visible copy time and which RAM survives affect every boot.

## What the references say

T pp. 4-8,11-14–11-23 specifies vector and loader modes. B 238–248 preloads 1
MiB and shifts its first word. C 612–625 reads address zero. None identifies
the straps or copying circuit.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Record mode pins, INT0–3, RAM enables and address strobes from reset through
first fetch. Compare the order of writes and whether a second reset repeats
them.

## Current implementation choice

No Zeus driver yet. Keep the preload as a comparison fixture. Require a board
reset path before claiming boot.
