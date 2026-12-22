---
system: 32xcd
component: reset retention
question: "What survives the MD button on each board when a CD grant or FIFO transfer is pending?"
impact: high
impact_note: restart during transfers
filed_from: "[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) (reference 792, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0801 — 32X CD reset retention

- System — `32xcd`
- Impact — high — restart during transfers
- Source keys and contract — [composition §3](../../crates/top-core/src/x32cd/mod.rs (notes 6-7))

## Question

What survives the MD button on each board when a CD grant or FIFO transfer is pending?

## Why it matters

A hot restart can resume old SH code, lose an unconsumed word or let Sub finish a pending write.

## What the references say

R pp. 29, 83–87 (`official`) describes VRES. P `32x/32x.c:241–249`
posts that interrupt. G `genesis.c:276–289` retains CD state on warm
reset. A `system/system.cpp:67–72,179–195`, `mcd/mcd.cpp:207–227` and
`m32x/m32x.cpp:46–59` restart both add-ons and preserve both H-INT
latches (each emulator `single-source`). Physical ordering is `unknown`.

## How it could be settled

Use independent Main, Sub and SH entry counters and sentinels. Sweep
button timing over PRG grant, RET, partial FIFO, DMA commit and drive
activity. Record the first bus cycle on each side before software clears
state. Repeat with adapter RES, SRES and RES0 as controls.

## Current implementation choice

Use A for the composed button event and keep each local reset separate. Track same-edge cancellation in [U-0123](U-0123-all-reset-between-grant-and-effect.md). This is an M6 specification decision. No new hack.
