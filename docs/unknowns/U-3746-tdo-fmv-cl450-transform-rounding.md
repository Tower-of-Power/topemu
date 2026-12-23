---
system: tdo
component: "FMV cartridge, CL450"
question: "What exact inverse transform arithmetic does the CL450 use?"
impact: low
impact_note: "at most 1 per sample and picture, accumulating over P pictures"
filed_from: "[FMV cartridge specification](../specs/tdo/fmv-cartridge.md) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3746 — Rounding of the CL450 inverse transform

## Question

The MPEG-1 standard limits the error of the inverse transform and leaves the arithmetic open. What
are the constants, word widths and rounding points of the CL450, and does its colour conversion use
exact arithmetic that is documented?

## Why it matters

Decoded samples can differ by 1 from the real chip. Nothing in software is expected to depend on it,
but captures will not match bit for bit.

## What the references say

- CL450 manual (`official`): says that the chip applies the inverse transform, without its
  arithmetic.
- `crates/top-mpeg1/src/lib.rs`, quirk 6: the arithmetic that TopEmu uses and its accuracy.

## How it could be settled

Decode a stream of isolated coefficients on the chip in 24-bit mode and compare the pictures with
candidate arithmetic.

## Current implementation choice

The cartridge is not implemented. The shared decoder `top-mpeg1` uses its own documented choice,
which a CL450 model may have to replace.
