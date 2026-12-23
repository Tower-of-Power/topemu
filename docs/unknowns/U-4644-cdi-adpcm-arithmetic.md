---
system: cdi
component: "ADPCM decoder"
question: "How does the player's ADPCM decoder round the predictor product, which value does it feed back, and what does it do with differing parameter copies or invalid parameters?"
impact: medium
impact_note: "low-order bits of every decoded audio sample; behaviour on damaged or non-conforming sectors"
filed_from: "[CD-i ADPCM audio](../../crates/top-xa-adpcm/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4644 — ADPCM decoder arithmetic and invalid input

## Question

How does the player's ADPCM decoder round the predictor product, which value does it feed back,
and what does it do with differing parameter copies or invalid parameters?

## Why it matters

The predictor is recursive: a one-unit rounding difference changes every later sample of the
channel, so audio hashes and comparisons with a reference diverge. Invalid parameters and
differing copies appear on damaged discs and on discs mastered outside the specification.

## What the references say

*CD-i Full Functional Specification* (Green Book), chapter IV, §5.3 gives the gain per range,
the four coefficient pairs and 16-bit two's-complement output with clipping (official). The
predictor sum appears only as a block diagram; the text does not state the word length of the
intermediate values, the rounding of the products, or whether the delay line holds the value
before or after clipping. §3.4 to §3.6 store each sound parameter two or four times and do not
say which copy a decoder uses. Filter numbers above 3 and ranges above 8 (8-bit samples) or 12
(4-bit samples) are outside the specification. No datasheet of the disc interface chip is
public.

## Current behaviour

`Predictor::step` sums both products in 1/64 units, floors the sum, adds the scaled sample,
clips, and feeds back the clipped value. `decode_unit` reads the first copy of a parameter and
returns `None` for an invalid one, leaving the choice to the caller.

## How to resolve

Record the digital or line output of a player for crafted sectors (maximum-amplitude input on
each filter, differing copies, out-of-range parameters) and compare sample by sample, or take
the reference emulator's arithmetic as the contract.
