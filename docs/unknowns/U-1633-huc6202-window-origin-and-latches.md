---
system: pce
component: "VPC window origin and latches"
question: "What is the physical origin of the window compare, the minimum width, and when do width writes update a window already in progress?"
impact: medium
impact_note: "SuperGrafx window boundaries."
---
# U-1633 — VPC window origin and latches

## Question

What is the physical origin of the window compare, the minimum width, and when do
width writes update a window already in progress?

## Why it matters

Window differences reveal seams or the wrong VDC, particularly near the left edge,
or when writing one width byte mid-line.

## What the references say

Mesen2 compares the full-line dot index to the 10-bit width minus 16 and updates
subsequent pixels immediately (single-source). Geargrafx makes widths below $40
inactive and uses its native pixel coordinate (single-source). Mednafen loads a
width-dependent counter at /HSYNC rise, with a divider-dependent addition and a
$40 terminal threshold (single-source). They agree on the four nibble assignments.
[HuC6202 spec, References][HuC6202 spec]

## How it could be settled

Give each window combination a distinct visible layer/color. Sweep widths near
$10, $40 and the visible start for every divider, then change one lane mid-line.
Record the first and last covered dots relative to VCE /HSYNC.

## Current implementation choice

Use the origin, exclusive end and immediate writes in quirk 3 of the [HuC6202
spec].

[HuC6202 spec]: ../../crates/top-huc6270/src/vpc.rs
