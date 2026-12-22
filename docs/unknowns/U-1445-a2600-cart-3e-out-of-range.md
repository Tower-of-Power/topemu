---
system: a2600
component: cartridge
question: "Does a ROM command with a bank number beyond the physical image wrap, expose open bus, or select RAM on each 3E-family board?"
impact: medium
impact_note: "Partial-sized images and malformed bank values can expose incorrect RAM or ROM."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1445 — 3E family out-of-range bank decode

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 cartridge specification (`crates/top-a2600/src/cart/mod.rs`), M-A26 epic #317

## Question

Does a ROM command with a bank number beyond the physical image wrap, expose open bus, or select RAM on each 3E-family board?

## Why it matters

Partial-sized images and malformed bank values can expose incorrect RAM or ROM.

## What the references say

Stella d3b63f6 shares an internal contiguous ROM/RAM bank namespace; out-of-range ROM commands therefore select RAM modulo the RAM-bank count (src/emucore/Cart3E.cxx:47–60, Cart3EX.cxx:21–29, Cart3EPlus.cxx:44–55 and CartEnhanced.cxx:255–304). Confidence is high for that baseline and low for each physical board revision.

## How it could be settled

Write every possible selector on multiple board types while tracking bank data, chip selects and RAM write strobes.

## Current implementation choice

Use the Stella selector and preserve the 3EX media-selected RAM count.
