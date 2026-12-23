---
system: 32xcd, 32x
component: "PRO bus ownership"
question: "When do C, byte writes and concurrent Main/SH accesses change selects or stored data?"
impact: high
impact_note: boot and corruption
filed_from: "[32X CD RAM carts](../../crates/top-cart/src/x32cd/ram_cart.rs and ../../crates/top-core/src/x32/pro.rs) (reference 798, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0821 — Mega EverDrive PRO bus ownership with 32X

- System — `32xcd` and `32x`
- Impact — high, boot select and memory corruption
- Pins and contract — [RAM carts §§2 and 4](../../crates/top-cart/src/x32cd/ram_cart.rs and ../../crates/top-core/src/x32/pro.rs)

## Question

On which PRO configurations does C change CART_IN? Which CTRL0 byte
writes and window 0 storage writes land? What data and delays result
from RV conflicts or overlapping Main writes and SH reads with W set?

## Why it matters

These differences affect launcher handoff, Word RAM copies and whether
an SH can safely fetch from a cartridge during a save.

## What the references say

[Large-ROM mappers §3](../../crates/top-cart/src/mapper.rs)
cites K lines 1–51 (**official** for the published word interface and C).
R 52–77,141 and E 4–44 report console observations including ineffective
C, failed writes and disturbed reads (**single-source**). F changes
bootability, admits byte writes with P, makes a register exception in
window 0 and models contention with an AND, a two-step invalid response
or a 1 µs overlap depending on the access (X 65–112, E 1509–1518,
1596–1651, F `bus/inline.hpp:15–29`, `m32x/bus-internal.cpp:39–54`,
**single-source**). Electrical boundaries and actual values are **unknown**.

## How it could be settled

Pin PCB, OS, FPGA image, launcher and adapter revisions. Use authored
bank markers and disposable storage. Capture CART_IN, /TIME, strobes,
data and completion with both C states, each lane and an address sweep
across the first window. Phase a Main write around one uncached SH read
with RV and W varied independently. Record returned and retained words
separately. Repeat with CD connected and disconnected.

## Current implementation choice

C9b uses the explicit emulator-only profile. The adapter checks RV for each
physical SH cart word. For a PRO read admitted with RV set, Tower returns
`$FFFF` after two SH clocks and skips overlap bookkeeping. This is the
project policy in [RAM carts §2](../../crates/top-cart/src/x32cd/ram_cart.rs).
Hardware confirmation is open.
