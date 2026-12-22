---
system: jaguar
component: "DRAM timing"
question: "When does Tom close a page across bank swaps, ROM or I/O traffic, initial row access and refresh?"
impact: medium
impact_note: "page-hit and page-miss latency across changes in bank, owner or target."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2812 — DRAM bank and row retention

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar bus specification](../../crates/top-core/src/jag/bus.rs), S-JAG-BUS #541

## Question

When does Tom close a page across bank swaps, ROM or I/O traffic, initial row access and
refresh?

## Why it matters

This affects page-hit and page-miss latency across changes in bank, owner or target.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) pp. 7, 10–11 and 120
describes page timing and RAS (official). [Virtual Jaguar libretro
v3.16.0](https://github.com/libretro/virtualjaguar-libretro/tree/128e158ea460cdf0ff76b1341b7ff12f1bc6c78e)
uses separate access costs and a fitted CPU row history.

## How it could be settled

Capture bank RAS and CAS while alternating rows, banks and masters. Insert external I/O and
a refresh before reusing a row.

## Current implementation choice

Start with closed rows, track one physical row per bank and invalidate affected rows on
refresh. Charge the documented miss cost on cold access.
