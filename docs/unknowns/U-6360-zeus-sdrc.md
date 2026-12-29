---
system: arcade
component: "Midway Zeus — DCS2 mapping and latch edges"
question: "What happens on unused SDRC pages, overlapping windows, full-latch writes and simultaneous ACK or reset?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6360 — DCS2 mapping and latch edges

## Question

What happens on unused SDRC pages, overlapping windows, full-latch writes and
simultaneous ACK or reset?

## Why it matters

A second command may be lost, duplicated or read from the wrong bank during
sound initialization.

## What the references say

D 954–1044,1456–1658 uses modulo page selection and separate latches. J
905–941,1055–1082,1189–1220 exposes FIFO status and ACK. B 855–895 shows no
obvious independent sample FIFO writer.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Use synthetic ADSP code to log PM and DM markers during page changes. Offset
each command relative to DSP read, ACK and reset, tracing IRQ2 and any FIFO
strobes.

## Current implementation choice

No Zeus driver yet. Keep SDRC and both latches stateful. Test explicit ACK
independently from KI auto-ACK. Leave unobserved FIFO inputs disconnected.
