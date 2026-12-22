---
system: a2600
component: "CDF family"
question: "What is a CDF stream index relative to, and does the driver fill the data area at start?"
impact: medium
impact_note: "a wrong base shifts every stream byte."
filed_from: "the ARM cartridge implementation (issue #420)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1497 — Base of a CDF stream index and the initial contents of the data area

- System — `a2600`
- Impact — medium
- Source keys and contract — I-ARMCART (issue #420), `crates/top-a2600/src/cart/tier1/arm.rs`, M-A26 epic #317

## Question

Is a CDF data stream index relative to the start of the 4 KiB data area at `$4000_0800`, to the start of the SRAM, or to a value the driver adds, and does the driver fill the data area from flash at start?

## Why it matters

Every fast stream fetch, DSWRITE and jump stream read adds the index to a base. A wrong base reads the wrong byte on every title, and a data area that the real driver pre-fills would start non-zero.

## What the references say

The R-ARM header says the data area is SRAM `$4000_0800-$4000_17FF`, which is exactly 4 KiB, the size of a 12-bit index. It does not state the base the index is relative to or any initial fill (`crates/top-arm/src/drivers.rs`, CDF layout). Stella and Gopher2600 behaviour was not re-read for this item.

## How it could be settled

Read the CDF driver tables of a retail image against its first frames, or check the references with a research thread that is not the implementer.

## Current implementation choice

The index is relative to `$4000_0800` and the whole SRAM above the driver image starts as zero. CDFJ+ wraps a 16-bit index inside its 32 KiB SRAM (`arm.rs`, note 8).
