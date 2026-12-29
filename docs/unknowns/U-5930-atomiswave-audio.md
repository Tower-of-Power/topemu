---
system: arcade
component: "Atomiswave analogue audio path"
question: "How do firmware mono mode, DAC channels, amplifier and volume control combine at JAMMA and CN3?"
impact: medium
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5930 — Analogue audio path

## Question

How do firmware mono mode, DAC channels, amplifier and volume control combine
at JAMMA and CN3?

## Why it matters

An assumed downmix can double a signal, cancel a channel or clip the output.

## What the references say

S pp. 5–7,13,20 (official) gives connector and test modes. M 53–59,84–91 lists
parts without the transfer function.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Compare isolated left, right and centre tests before the DAC and at each
permitted output separately. Sweep the two volume controls and record phase,
gain and clipping.

## Current implementation choice

No driver yet. Retain stereo reference samples. Label any host fold-down as presentation until
the analogue path is known.
