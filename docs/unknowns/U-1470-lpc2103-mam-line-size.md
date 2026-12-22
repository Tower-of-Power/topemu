---
system: a2600
component: "LPC2103 MAM"
question: "Is the MAM line 16 bytes (128 bits) with a hit decided per line, as Gopher2600 does, or does the line behave like the 128-byte mask Stella applies?"
impact: high
impact_note: "hit rates decide the wait states of every ARM instruction fetched from flash."
filed_from: "ARM specification ([`top-arm`](../../crates/top-arm/src/lib.rs), issue #416) on 2026-12-17"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1470 — MAM line size and hit rule

- System — `a2600`
- Impact — high
- Source keys and contract — ARM specification (`crates/top-arm/src/lpc2103.rs`), M-A26 epic #317, issue #416

## Question

Is the MAM line 16 bytes (128 bits) with a hit decided per line, as Gopher2600 does, or does the line behave like the 128-byte mask Stella applies?

## Why it matters

Stella's buffers are eight times larger than the manual says, so its sequential code hits far more often. The stall of a frame of cartridge code changes with it.

## What the references say

The NXP errata sheet (official, opened) says three 128-bit buffers. Gopher2600 ad4c8d5 `cycles.go:86-90` masks 16 bytes. Stella d3b63f6 `Thumbulator.cxx:2983,3023` writes `addr &= ~0x7F` under the comment "128-bit address line", which is 128 bytes. Divergence: official and Gopher2600 against Stella.

## How it could be settled

Measure ARM cycles for a sequential loop crossing 16-byte and 128-byte boundaries on a Melody with a timer, or read UM10161 chapter 3 for the exact buffer width.

## Current implementation choice

16-byte lines.
