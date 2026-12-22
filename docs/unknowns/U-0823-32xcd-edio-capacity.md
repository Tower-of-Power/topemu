---
system: 32x, 32xcd
component: "PRO EDIO capacity"
question: "Which replies, status, file position and partial data result when a write exceeds free space?"
impact: high
impact_note: silent save loss
filed_from: "[32X CD RAM carts](../../crates/top-core/src/x32cd/ram_cart.rs and ../../crates/top-core/src/x32/pro.rs) (reference 798, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0823 — Mega EverDrive PRO EDIO writes on a full card

- System — `32x` and `32xcd`
- Impact — high, silent save loss or a stalled FIFO
- Pins and contract — [RAM carts §§1 and 6](../../crates/top-core/src/x32/pro/edio.rs)

## Question

When a nonzero `$CC` write cannot fit, which block grants or errors does
the PRO send, what does `$10` report, where is the file position and
how much of the request survives?

## Why it matters

A writer waiting for a grant can hang. A false success can hide a
truncated save, and the next write may start at an unexpected offset.

## What the references say

**Single-source (F).** E 1614–1624 routes the FIFO to I. I 10–26,84–98
uses a host folder and stream with no card quota. I 61–78,108–118 grants
each block with zero for an open file and stores success at completion
regardless of short writes or flush errors. No deterministic partial
length or cursor is specified for host failure. Full-card behavior on
shipping firmware is **unknown**. See also [U-0822](U-0822-32xcd-pro-media.md).

## How it could be settled

Record firmware, FPGA and filesystem versions. On a disposable card
with known free clusters, compare an exact fit, a one-byte overrun and
a request that runs out after the first 1,024-byte block. Log each grant
and status, read a known marker without seeking to probe position, then
close and reopen to check length and contents. Repeat in append mode.

## Current implementation choice

C9b is pending. The [§6 proposal](../../crates/top-core/src/x32/pro/edio.rs)
would refuse the entire request before any payload with reply and status
`$04`. This virtual-card policy awaits orchestrator approval.
