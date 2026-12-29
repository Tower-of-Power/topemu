---
system: arcade
component: "Atomiswave firmware entry and failure order"
question: "When can the menu run without a cartridge, and which errors take precedence over Test and SW-2 on each BIOS?"
impact: high
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5904 — Firmware entry and failure order

## Question

When can the menu run without a cartridge, and which errors take precedence
over Test and SW-2 on each BIOS?

## Why it matters

A missing-cart stop could otherwise be mistaken for a CPU fault.

## What the references say

S pp. 10–13 (official) excludes error screens and reports a ROM test. M
435–447,868–877 and F8 49–82 describe startup shortcuts.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Record the first display, bus milestones and service response on cold boots
with empty and known-good slots, both DIP states and fresh versus initialized
backup. Compare normal diagnostic failures if available.

## Current implementation choice

No driver yet. Run unmodified firmware. Record an observed no-cart stop separately from
successful menu navigation.
