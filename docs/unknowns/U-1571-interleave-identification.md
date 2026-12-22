---
system: snes
component: "Interleave identification"
question: "Which headerless or oddly sized legacy interleaves can be recognized from independent evidence?"
impact: medium
impact_note: "An incorrect permutation produces different program bytes even when reset and map fields look plausible."
---
# U-1571 — Interleave identification

## Question

Which headerless or oddly sized legacy interleaves can be recognized from
independent evidence?

## Why it matters

An incorrect permutation produces different program bytes even when reset and
map fields look plausible.

## What the references say

uCON64 describes several explicit permutations (single-source). Mesen2 scores
internal headers and has no corresponding general deinterleave stage in its
loader. The evidence does not establish a universal format marker.

## How it could be settled

Collect copier outputs from project-authored test cartridges with unique half-
bank patterns. Record exact bank order and source hashes for each copier
configuration.

## Current implementation choice

Admit only the specified combinations with independent recognition or a
declared layout.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
