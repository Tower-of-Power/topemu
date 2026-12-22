---
system: neogeo
component: "S ROM beyond the loaded data"
question: "What does the fix layer read beyond the loaded S data, and what do the extra bytes of an S region declared larger than its member hold?"
impact: low
impact_note: "Zero fill, as in MAME"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2423 — S ROM beyond the loaded data

- System — `neogeo`
- Impact — low
- Source keys and contract — layout.rs quirk 8, region list; S-NG-CART #840, M-NG epic

## Question

What does the fix layer read beyond the loaded S data, and what do the extra bytes of an S region declared larger than its member hold?

## Why it matters

The cartridge core and the importer must give the same bytes as a real
cartridge. A wrong choice shows only on titles or fixtures that reach this
case, and a wrong core would pass tests written from the same assumption.

## What the references say

The software list declares 256 KiB S regions for 128 KiB members (229 entries). MAME zero-fills the rest. A tile code up to 4095 reaches only 128 KiB without fix banking, so the padding matters only with a bank type (S-NG-AV, S-NG-PROT).

## How it could be settled

A fix tile read at a code above the member size on a real board.

## Current implementation choice

Zero fill, as in MAME.
