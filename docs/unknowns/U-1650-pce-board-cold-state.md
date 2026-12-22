---
system: pce
component: "Board revisions and cold state"
question: "Which HuC6280-family part is fitted to every retail board revision, and which RAM, latches and clocks have guaranteed electrical cold-start values?"
impact: medium
---
# U-1650 — Board revisions and cold state

## Question

Which HuC6280-family part is fitted to every retail board revision, and which RAM, latches and clocks have guaranteed electrical cold-start values?

## Why it matters

Useful for deterministic startup comparisons and revision-specific PSG output.

## What the references say

Board surveys identify CPU markings on some variants, with incomplete coverage of Shuttle, LT and Duo-family production runs. Mesen2 has deterministic and randomized initialization options for RAM and some CPU state. See the pinned reference list in [the PC Engine board spec](../../crates/top-core/src/pce/board.rs).

## How it could be settled

Inspect revision markings on boards and measure power-on contents before firmware initializes the devices.

## Current implementation choice

Use the documented model rows and explicit chip-revision selection. Apply the deterministic zero-fill reference and per-device defaults in board.rs.
