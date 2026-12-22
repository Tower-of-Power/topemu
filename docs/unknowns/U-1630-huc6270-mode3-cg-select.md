---
system: pce
component: "VDC mode-3 CG pair select"
question: "When does a mode-3 MWR D7 change select CG1, and what four palette entries appear on each console revision?"
impact: medium
impact_note: "rare two-plane BG mode."
---
# U-1630 — VDC mode-3 CG pair select

## Question

When does a mode-3 MWR D7 change select CG1, and what four palette entries appear
on each console revision?

## Why it matters

Two-plane background software can use the high plane pair and depend on
differently numbered colors.

## What the references say

The Hudson manual specifies a next-line CG pair select (official). The pce-devel
interpretation has the unused pair forced to zero and CG1 in pixel bits 2 and 3
(single-source). Pinned Mesen2 does not transfer the programmed CG select into its
active latch, so software selecting CG1 still sees CG0 (single-source). [HuC6270
spec, References][HuC6270 spec]

## How it could be settled

Set both plane pairs to distinct stripes with nonidentical entries 1, 2, 3, 4, 8
and 12. Toggle D7 at successive dot times and capture the 9-bit pixel bus on
HuC6270 and HuC6270A.

## Current implementation choice

Follow Mesen2's CG0-only result in quirk 5 of the [HuC6270 spec] until a hardware
result is adopted.

[HuC6270 spec]: ../../crates/top-huc6270/src/lib.rs
