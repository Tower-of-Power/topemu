---
system: mld
component: "Sub bus decode"
question: "Can Sub read aliases safely, and what drives the upper lane on byte and word cycles?"
impact: high
impact_note: "a wrong lane or alias can hang Sub"
filed_from: "[Mega LD](../../crates/top-core/src/mld/bridge.rs) (reference 791, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0860 — Mega LD Sub bus decode

- System — `mld`
- Impact — high
- Source keys and contract — [pac-bridge](../../crates/top-core/src/mld/bridge.rs) and P0

## Question

Can Sub read aliases safely, and what drives the upper lane on byte and word cycles?

## Why it matters

A mirrored access can touch Word RAM, return the wrong handshake or stall a
diagnostic.

## What the references say

R:185–225 and pin bus-internal.cpp:28–31,101–104 (single-source, ares) select
the low lane throughout $FDxxxx and return a zero-extended word. Nemesis
L:26–43,64–82 (single-source) reports $51 on even reads and possible hangs
outside $FDFE40–BF. BlastEm segacd.c:1540–1585 (single-source) returns FFFF for
words. The hardware result is `unknown`.

## How it could be settled

On S1 and S10, log address, UDS, LDS, data and DTACK. Probe I04, O00 and an A6
alias with distinct preceding bus values, then vary A8–15. Use an external
timeout and independent recovery for each suspect cycle. Compare a 1M Word RAM
sentinel.

## Current implementation choice

Use the pin’s full select ahead of the low-20-bit image. Upper-only cycles leave
the bus unchanged. No speculative stall. R1 is a spec only. No hack added.
