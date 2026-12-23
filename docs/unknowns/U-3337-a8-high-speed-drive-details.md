---
system: a8
component: "High-speed drive details"
question: "Which delays change with the high rate, and what does the XF551 density change affect before a format?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "drive (issue #1836)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3337 — High-speed drive details

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

Do the status, PERCOM and `$3F` delays use the high-speed cell and byte period, and what does "applies the density at once" change on the XF551 after a PERCOM write?

## Why it matters

A fast loader with tight timeouts, or a density probe, could tell.

## What the references say

The drive specification gives `S` and `P` with the standard cell `T`, one delay for `$3F`, and says the XF551 applies a written density at once without naming the observable effect.

## How it could be settled

Capture the line of a real US Doubler and XF551.

## Current implementation choice

`S`, `P` and `$3F` use the same numbers at both rates. The XF551 stores the rewritten block; status bits and sector layout still come from the disk until a format.
