---
system: md
component: "Low-ROM protection paging"
question: "Which revisions, port addresses and protection transitions apply to each paging model?"
impact: medium
impact_note: startup and bank selection
---
# U-0264 — Protection-dependent low-ROM paging profiles

- System: `md`
- Impact: **medium** — startup and bank selection on unlicensed boards

## Question

Which revisions use the 32 KiB OR-address model and which use the 64 KiB
repeated-bank model? What are their register addresses, write qualifies,
read-drive masks and reset or protection prerequisites?

## Why it matters

Both formulas remap the first MiB. Incorrect qualification can change the
next instruction fetch or leave the expected bank unreachable.

## What the references say

[Cartridge spec G4/G8](../../crates/top-cart/src/mapper.rs)
describes the two mapping formulas and zero restoring default mapping
(`single-source`). It calls the register address profile-specific and
provides no revision identifiers or register addresses for these rows.
[U-0017](U-0017-md-unlicensed-protection-hardware-truth.md) tracks wider
protection uncertainty.

## How it could be settled

Identify each PCB and normalized revision. Capture the qualified writes
and data lines while reading tagged pages on both sides of the first MiB.

## Current implementation choice

These boards require explicit identification and wiring. No title or
header rule identifies them, so images without board metadata may look
like ordinary linear images to the loader.
