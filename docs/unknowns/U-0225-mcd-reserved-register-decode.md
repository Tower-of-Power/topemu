---
system: mcd
component: "Gate-array decode"
question: "Which reserved or mirrored register selects and lanes respond, and which version nibble does each revision expose?"
impact: medium
impact_note: diagnostic reads and aliased writes
---
# U-0225 — Reserved gate-array selects and driven lanes

## Question

Which addresses select a register outside the documented Sub window, and which lanes drive data on reserved Main and Sub reads? What version nibble does each named gate-array revision return?

## Why it matters

A mirror can issue a second write to a real register. A selected but undriven lane can return a different value from a register that actively drives zero.

## What the references say

The gate-array spec identifies the documented register ranges, reserved offsets and version field from the Mega-CD Hardware Manual, pp. 15, 20–22 and 55–59 (`official`). It records disagreement on the Sub selects beyond the canonical register window. The driven data and timing on reserved selects are `unknown`. See [the decode tables and divergences](../../crates/top-core/src/mcd/gate.rs).

## How it could be settled

On identified board revisions, read each lane with two different preceding bus values. Compare documented and proposed mirror addresses using a writable mailbox sentinel. Record the version field, strobes, chip select and DTACK.

## Current implementation choice

Step 5a stops a reserved register access with this entry. Its synthetic nominal profile has version nibble zero. Strict mode stops a read that would expose that unverified nibble.
