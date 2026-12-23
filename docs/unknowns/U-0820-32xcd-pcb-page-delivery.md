---
system: 32xcd
component: "PCB paging"
question: "Which /TIME writes reach the latches around RV changes, with ADEN set?"
impact: high
impact_note: wrong page overwritten
filed_from: "[32X CD RAM carts](../../crates/top-cart/src/x32cd/ram_cart.rs and ../../crates/top-core/src/x32/pro.rs) (reference 798, 2026-12-12)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0820 — Paged PCB register delivery through the 32X

- System — `32xcd`
- Impact — high, disc loaders can overwrite an earlier page
- Pins and contract — [RAM carts §§1–3](../../crates/top-cart/src/x32cd/ram_cart.rs and ../../crates/top-core/src/x32/pro.rs)

## Question

With ADEN set, which Main /TIME strobes reach the physical page
latches at RV=0 and across an RV transition? Do the partial address
decode and lock switch have the same effect on each board size?

## Why it matters

A missed selection can silently direct a complete 2 MiB copy into the
wrong bank. A previously cached SH read can hide the error.

## What the references say

F README-CD32X.md:279–288 describes unconditional page changes while
calling hardware delivery open. P 68–92 accepts upper strobes without
testing RV or the lock. X 101–112 prevents delivery at ADEN=1, RV=0
before the latch sees them. Each is **single-source**. The active
software path is settled. Physical delivery and edge timing are
**unknown**. This question is separate from the backup device in
[U-0806](U-0806-32xcd-backup-cart.md).

## How it could be settled

On identified 4, 8 and 16 MiB boards, preload disposable distinct page
markers. Vary ADEN, RV, lock, write width, alias and delay from the RV
edge. Observe /TIME and byte strobes at the cart. Read back through the
banked Main window and both SH cache-through aliases after releasing RV.

## Current implementation choice

R3 specifies the adapter gate followed by the board decoder. Tag tests
single-source. C9a models those strobes on the explicit emulator-only PCB.
