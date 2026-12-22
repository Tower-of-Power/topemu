---
system: jaguar
component: "Session-2 addresses"
question: "Where are INDEX 00 and INDEX 01 on the conflicting Frog Feast and Robinson's Requiem entries?"
impact: high
impact_note: "exact TOC and track placement for both pressings"
---
# U-2868 — Frog Feast and Robinson's Requiem session-2 starts

## Question

Where do the session-2 INDEX 00 and INDEX 01 extents start on the documented
pressings of Frog Feast and Robinson's Requiem?

## Why it matters

The start determines the TOC address and the mapping of raw reads to stored sectors.

## What the references say

The [P0 media audit](https://github.com/Tower-of-Power/topemu/issues/533#issuecomment-7927308833)
records a 1,125-frame discrepancy between the published ranges and transition
notes on the [Frog Feast](https://redump.info/disc/80847) and
[Robinson's Requiem](https://redump.info/disc/80810) pages.

## How it could be settled

Capture a full TOC and INDEX 00/01 sub-Q across the transition from each original
pressing. Identify the pressings with verified track hashes and publish timestamps
and extent boundaries.

## Current implementation choice

Keep the catalogue geometry unresolved until an address source settles the
discrepancy. See the [media spec](../../crates/top-content/src/disc/model.rs).
