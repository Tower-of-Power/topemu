---
system: jag
component: executable loading
question: "What video, Jerry and vector state does a development upload find, as left by the boot ROM and the upload tool?"
impact: medium
impact_note: development uploads only
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2878 — Machine state at executable entry

- System — `jag`
- Impact — medium
- Source keys and contract — [cartridge specification](../../crates/top-cart/src/microwire.rs), S-JAG-IO #571, M-JAG epic #523

## Question

What video, Jerry and vector state does a development upload find, as left by the boot ROM and the upload tool?

## Why it matters

Homebrew that sets up little itself shows a blank or garbled screen under a bare reset state.

## What the references say

Virtual Jaguar gives a high-level state with the stack at `$200000`. MAME sets the stack at `$1000` and jumps. Pins and line citations are in the specification.

## How it could be settled

Dump the registers from a program uploaded to a real console through a flash cartridge or Alpine board.

## Current implementation choice

Stack `$200000`, `SR` `$2700` (supervisor, interrupts masked), entry address; other state is what the board has when the sideload is applied.
