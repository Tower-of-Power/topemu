---
system: 32xcd
component: firmware copy boundary
question: "What happens at the page end, for malformed lengths and at COMM8 on each stock SH boot ROM pair?"
impact: high
impact_note: loader correctness
filed_from: "[32X CD composition](../../crates/top-core/src/x32cd/mod.rs) (reference 792, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0802 — 32X CD firmware copy boundary

- System — `32xcd`
- Impact — high — loader correctness
- Source keys and contract — [composition §4](../../crates/top-core/src/x32cd/mod.rs (note 8))

## Question

What happens at the page end, for malformed lengths and at COMM8 on each stock SH boot ROM pair?

## Why it matters

A copy ceiling exceeds the linear source span. A loader that assumes clean rejection may execute corrupted data.

## What the references say

R Figs. 5.2–5.3 pp. 81–82 (`official`) show the CD handshake and
suggest a checksum. The additional 32XDK master listing pp. 93–94
(`single-source`) shows a post-transfer ceiling of `$1FFE0` and a
ready path without a visible CD checksum store. S lines 65–83
(`single-source`) places the payload at `$38`, leaving `$1FFC8` bytes.
A `m32x/bus-internal.cpp:24–29` aliases subsequent reads
(`single-source`). Actual edge results are `unknown`.

## How it could be settled

Use an authored loader with safe entry stubs, bounded SDRAM destination,
a marked page prefix and independent timeout. Check lengths 0, 1, 4,
`$1FFC8`, `$1FFCC`, `$1FFE0` and `$1FFE4`. Report destination checksums,
guard changes, FM, token order and COMM8 per firmware hash.

## Current implementation choice

Run supplied firmware. Use positive aligned lengths inside the page for baseline success and leave malformed cases observational. This is an M6 specification decision. No new hack.
