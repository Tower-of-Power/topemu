---
system: pce
component: "Avenue Pad switches"
question: "Which buttons do the Avenue Pad turbo switches gate, and how does their counter behave?"
impact: low
---
# U-1654 — Avenue Pad switches

## Question

Which buttons do the Avenue Pad 3 and Pad 6 turbo switches gate, and does their counter behave as the standard pad's?

## Why it matters

A turbo switch on an Avenue pad changes what software reads on every scan.

## What the references say

Board note 10 describes two switches for I and II from the MAME counter model (single-source). Board note 12 does not describe turbo hardware on either Avenue pad. See the pinned reference list in [the PC Engine board spec](../../crates/top-core/src/pce/board.rs).

## How it could be settled

Capture scans from both pads with each switch position and each held button.

## Current implementation choice

Both Avenue pads carry the standard I and II switches and counter. III to VI are never gated. The switches start at Off, the Pad 3 wiring at Select and the Pad 6 at two-button.
