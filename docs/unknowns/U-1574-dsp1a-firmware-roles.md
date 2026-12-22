---
system: snes
component: "DSP-1A role digests"
question: "Which verified canonical program and data digests identify DSP-1A, independently of DSP-1 and DSP-1B?"
impact: medium
impact_note: "A PRG image can appear with multiple DSP revisions and a raw chip image may use padding different from the canonical split."
---
# U-1574 — DSP-1A role digests

## Question

Which verified canonical program and data digests identify DSP-1A,
independently of DSP-1 and DSP-1B?

## Why it matters

A PRG image can appear with multiple DSP revisions and a raw chip image may
use padding different from the canonical split.

## What the references say

MAME records marked DSP-1A parts and a larger dump representation (single-
source media facts). Mesen2 documents the DSP-family split sizes but exposes
no separate DSP-1A selection. ares distinguishes DSP-1 and DSP-1B without
proving DSP-1A canonical digests.

## How it could be settled

Correlate independently obtained, user-supplied DSP-1A dumps from photographed
boards. Publish role sizes, declared encoding and role hashes after
independently checking the split.

## Current implementation choice

Require verified component identity before constructing LLE. Keep both roles
separate and fail with a typed diagnostic when binding is incomplete.

Filed from the [content spec](../../crates/top-cart/src/snes/mod.rs) and
[cartridge bus spec](../../crates/top-core/src/snes/cart.rs) in #859.
