---
system: pce
component: "VDC sprite fetch and overflow"
question: "What are the exact SATB search and pattern read strobes and overflow edge when HBlank is too short to fetch all selected cells?"
impact: high
impact_note: "sprite visibility, collision and overflow."
---
# U-1627 — VDC sprite fetch and overflow

## Question

What are the exact SATB search and pattern read strobes and overflow edge when
HBlank is too short to fetch all selected cells?

## Why it matters

An incorrect threshold drops sprite halves, changes overflow IRQ timing, or
changes which pattern data a split displays.

## What the references say

The Hudson manual gives the sprite bus widths, width-dependent search limits, and
defines insufficient fetch time as an overflow reason (official). Charles
MacDonald documents the 16-cell limit and retained left half of a 32-wide sprite
when just one cell remains (single-source). Mesen2 caps search at 64 entries,
budgets 4/4/8/16 dots per cell, collapses sprite reads to a batch at the following
search, and does not assert OR solely for insufficient fetch time (single-source).
Its presentation crop can also suppress search work on uncaptured rows. [HuC6270
spec, References][HuC6270 spec]

## How it could be settled

Set up 15 narrow sprites followed by a wide sprite; vary sprite access mode and
HDE, HSW and HDS at each divider. Capture the fetched halves and the OR IRQ.
Change a plane word near the fetch boundary, and force a display start on
otherwise uncaptured lines.

## Current implementation choice

Use reference search, budget, overflow, and batched-read observable ordering from
quirk 6 of the [HuC6270 spec]. Execute chip timing independently of presentation
cropping.

[HuC6270 spec]: ../../crates/top-huc6270/src/lib.rs
