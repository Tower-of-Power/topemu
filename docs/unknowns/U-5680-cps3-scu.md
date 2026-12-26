---
system: arcade
component: "CPS-3 SCU identity"
question: "Which SH-2 peripheral and cache configuration is present in the original DL-3229?"
impact: high
impact_note: "A different timer, cache array or reset vector changes boot and interrupt handling."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5680 — CPS-3 SCU identity

## Question

Which SH-2 peripheral and cache configuration is present in the original DL-3229?

## Why it matters

A different timer, cache array or reset vector changes boot and interrupt handling.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 166–168, 186–188, 420–421, 449–450, 465, 2169–2176, 2476] (single-source) gives conflicting lineages and a 1 KiB execution window. [H 23–35, 153], [K 10–22] describe the SH7604 baseline and a separate generic stepping question.

## How it could be settled

Locate the original SCU documentation. On an instrumented board compare reset and diagnostic register behaviour, timer slopes, IRL vector mode, direct-array extent and external pins with the Hitachi contract.

## Current implementation choice

No driver yet. Compare against SH7604 provisionally. Keep the CPU profile separate from stock replacement boards.
