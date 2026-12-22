---
system: neogeo
component: "VRAM access interval measurement"
question: "From which edge of the first access to which edge of the second are SNK's 12 and 16 cycle VRAM intervals counted, do they apply to the Neo Geo CD's LSPC with the same values, and what does an access inside the interval lose?"
impact: low
impact_note: "guest-fault detector only; completion to completion of equal word cycles, the larger reading"
filed_from: "Neo Geo guest-fault detectors ([`neo_analysis.rs`](../../crates/top-session/src/debug/neo_analysis.rs), issue #946) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2438 — Measurement points of SNK's VRAM access intervals

- System — `neogeo`
- Impact — low
- Source keys and contract — LSPC specification §1.1 (`crates/top-lspc/src/lib.rs`), the guest-fault detectors of `crates/top-session/src/debug/neo_analysis.rs`, issue #946 (T-NEO-DBG7), M-NG epic

## Question

SNK recommends at least 16 CPU cycles from an address change to a valid data read, 16 from a data write to an address write across the A15 zone, and 12 from a data write to the next data write or same-zone address write. From which edge of the first access to which edge of the second are those cycles counted, do the intervals apply to the Neo Geo CD's LSPC with the same values, and does an access inside the interval lose a write, return stale data, or only risk it?

## Why it matters

A detector that reports a program for ignoring the minimum must not report a program that keeps it. The two readings of "from one access to the next" differ by one bus cycle (four clocks for a word), so a count that reads wrong flags a correct program or misses a short one.

## What the references say

The SNK hardware manual gives the minimums but not the measurement points (pp. 7–8, official). The emulated LSPC models no spacing at all, and the CD slot phase, missed-write behaviour and stale-read values are already open in U-0730. The neogeodev wiki describes fast and slow VRAM slots without a number a program can test against.

## How it could be settled

A test ROM that writes the address and data ports at stepped intervals on a console and reads back what landed, on an AES, an MVS and a Neo Geo CD, to find the shortest interval that works and the failure each shorter one causes.

## Current implementation choice

The detector measures completion to completion of two word cycles of the same length, which equals start to start and is the larger of the two readings, so it reports a program only when even that reading is below the minimum. It applies the same three values to every board and reports nothing for byte accesses.
