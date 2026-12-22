---
system: pce
component: "VCE active palette-port contention"
question: "Which dots are displaced by an active-display palette read or write, and what GRB code is driven during CPU ownership?"
impact: medium
impact_note: "raster palette artifacts."
---
# U-1631 — VCE active palette-port contention

## Question

Which dots are displaced by an active-display palette read or write, and what GRB
code is driven during CPU ownership?

## Why it matters

Mid-line palette changes are useful and valid. Access to an unrelated palette
entry can also create a visible streak.

## What the references say

Furrtek describes the lookup mux giving CPU access priority from die inspection
and palette experiments (hw-measured mechanism). MagicKit warns of display snow
while reading or writing during display (single-source). Mesen2 updates each lane
from the access time with no extra bus-contention pixels (single-source). [HuC6260
spec, References][HuC6260 spec]

## How it could be settled

Use a constant picture entry and read or write an unrelated entry with a
contrasting color. Observe RGB and the VDC-to-VCE bus while stepping CPU phase
across the dot. Compare low and high reads and writes at all dividers.

## Current implementation choice

Implement the palette update and span split from quirk 2 of the [HuC6260 spec].
Preserve the exact bus-access time so a measured contention model can be added
later.

[HuC6260 spec]: ../../crates/top-huc6270/src/vce.rs
