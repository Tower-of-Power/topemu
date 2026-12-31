---
system: arcade
component: "Atomiswave ownership of retained settings"
question: "Which bytes and devices change on settings save, bookkeeping clear, battery loss and a cartridge swap?"
impact: medium
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5903 — Ownership of retained settings

## Question

Which bytes and devices change on settings save, bookkeeping clear, battery
loss and a cartridge swap?

## Why it matters

Cabinet credits and region must survive the correct events without leaking into
unrelated saves.

## What the references say

S pp. 20–23 (official) places credits in motherboard SRAM. M 807 starts it at
zero. F3 persists boot flash separately.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

On a test cabinet change one field per run. Log write addresses and per-sector
hashes, then compare warm reset, cold boot, a second cart and each clear option
on disposable test data.

## Current implementation choice

The entire SRAM has a save file for each set, and the changes of the boot flash
have another one (U-5902). Leave layout and clear policy to the BIOS.
