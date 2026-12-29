---
system: arcade
component: "Killer Instinct KI2 kit device selection"
question: "Which aliases and reset signals reach the conversion board, and when are its latches and count cleared?"
impact: medium
filed_from: "[Killer Instinct hardware study](../research/killer-instinct/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6312 — KI2 kit device selection

## Question

Which aliases and reset signals reach the conversion board, and when are its latches
and count cleared?

## Why it matters

A reset during drive selection or a wide access can differ from a fresh kit boot.

## What the references say

C pp. 9,11–12,45 (official) establishes the inline assembly. K
277–285,313–322,423–455,557–562 (single-source) models one address and initial state
without establishing reset or physical alias behaviour.

See the [source key](../research/killer-instinct/README.md#references).

## How it could be settled

Compare both sides of J1/J2 during device selections, repeated reads, count wrap, ATA
reset and S3. Check both halves of the slot and compare a dedicated PCB with the same
disk revision.

## Current implementation choice

No driver yet. Use K's documented comparison behaviour at the lower word on the kit
alone. Preserve the three nibbles across deselection. Keep reset routing explicit.
