---
system: 32xcd
component: "mailbox and FIFO timing"
question: "Which Sub replies reach Main in time for the next SH refill under contention?"
impact: high
impact_note: "same-line streaming"
filed_from: "[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) (reference 792, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0804 — 32X CD mailbox and FIFO timing

- System — `32xcd`
- Impact — high — same-line streaming
- Source keys and contract — [composition §6](../../crates/top-core/src/x32cd/mod.rs (notes 10-11))

## Question

Which Sub replies reach Main in time for the next SH refill under contention?

## Why it matters

A single late reply can change DREQ occupancy and delay the consuming SH by an entire line.

## What the references say

A `cpu/cpu.cpp:75–96`, `mcd/mcd.cpp:174–209` and
`m32x/sh7604.cpp:95–127` use local catch-up offers. G
`cd_hw/scd.c:1902–1969` bounds CPU runs by lines and timers (each
`single-source`). D `sega-32x.md:747–756` reports successful delivery
(`single-source`), without a timing golden. Physical visibility is `unknown`.

## How it could be settled

Sweep Sub status/RET across a Main poll, timer expiry and line end.
Pause the consumer at controlled FIFO occupancy. Compare first divergent
effect, delivered checksum and elapsed clocks under A, both Tower profiles
and a console with bus capture. Repeat in Mode 1 at the relocated base.

## Current implementation choice

Follow M6 D2 for Play. Keep the 10-clock combined Main cadence and CD slices. Record divergences before narrowing catch-up. This is an M6 specification decision. No new hack.
