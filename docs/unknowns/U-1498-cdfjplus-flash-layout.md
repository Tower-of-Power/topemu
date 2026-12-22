---
system: a2600
component: "CDF family"
question: "Where do the banks of a CDFJ+ image sit in flash, and what does the larger flash cost?"
impact: medium
impact_note: "bank bytes and ARM time of large images."
filed_from: "the ARM cartridge implementation (issue #420)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1498 — CDFJ+ bank placement and larger-flash timing

- System — `a2600`
- Impact — medium
- Source keys and contract — I-ARMCART (issue #420), `crates/top-a2600/src/cart/tier1/arm.rs`, M-A26 epic #317

## Question

Where do the 4 KiB banks of a CDFJ+ image sit in its flash, and what do accesses above `$7FFF` cost on the larger LPC213x-class part?

## Why it matters

A 32 KiB CDFJ+ image shares the CDF layout, but the header says only that banks "follow" a 2 KiB driver. Images up to 512 KiB need a part with more flash, whose wait states and MAM are a placeholder in the references (U-1472).

## What the references say

`drivers.rs` gives banks at 4 KiB steps after the driver and the entry words at image offsets `$17F4` and `$17F8` inside bank 0. It gives no wait-state data for the larger part.

## How it could be settled

Compare a CDFJ+ image of each size against its hotspot behaviour on hardware, and read the NXP manual for the larger parts.

## Current implementation choice

Banks sit at `$1000 + 4 KiB x bank` as in CDF. Flash above `$7FFF` costs the same FC and MAM model as the first 32 KiB (`arm.rs`, note 7).
