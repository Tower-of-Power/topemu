---
system: snes
component: "Copier prefix variants"
question: "Which alternate SMC, SWC and FIG descriptors and multipart combinations can be recognized without guessing?"
impact: medium
impact_note: "Authentic legacy dumps can include extended copier metadata or split-file ordering."
---
# U-1570 — Copier prefix variants

## Question

Which alternate SMC, SWC and FIG descriptors and multipart combinations can be
recognized without guessing?

## Why it matters

Authentic legacy dumps can include extended copier metadata or split-file
ordering.

## What the references say

uCON64 documents the FFE and FIG fields (single-source for multipart details).
MAME recognizes an FFE marker and additionally strips on matching size or
length residue. That fallback cannot prove the identity or order of split
pieces.

## How it could be settled

Record copier make, firmware version, part order, exact byte counts and per-
part hashes. Compare synthetic headers derived from the published descriptions
against named hardware.

## Current implementation choice

Use the single-file signatures in the content spec. Unrecognized or multipart
input requires an explicit layout or composition declaration.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
