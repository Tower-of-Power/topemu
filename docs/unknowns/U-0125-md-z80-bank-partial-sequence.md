---
system: md
component: "Z80 bank register"
question: "Does each $6000 write shift the bank immediately, or only the ninth write commit it?"
impact: medium
impact_note: drivers that write the bank register a number of times other than nine
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0125 — Z80 bank register: shift every write, or commit on the ninth?

- System: `md`
- Component: Z80 bank register
- Impact: **medium** — any driver that writes the bank register a number of times other than nine
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Does each write to `$6000` shift the Z80 bank immediately, or do bits accumulate in a staging register that becomes the visible bank only on the ninth write? Complete nine-write sequences are not the question. Four-write and ten-write sequences are.

## Why it matters

The software manual's protocol is nine writes, bit 0 only, A15 first through A23. Every driver that follows it behaves the same under both models. A driver that probes with a short sequence, or that writes a tenth time, sees a different window. The open-bus byte at `$6000` is [U-0095](U-0095-md-z80-open-bus-exact-byte.md). This entry is only the commit rule.

## What the references say

- **crates/top-z80/src/lib.rs §20 D-12 and claim B-03** — ares, Genesis Plus GX, BlastEm, and jgenesis shift on every write (`ares` `apu/bus.cpp:28`, Genesis Plus GX `genesis.c:561-564`, BlastEm `z80_write_bank_reg`, jgenesis `bus.rs:50-52`, pinned revisions in that spec). Exodus stages bits and commits the visible bank on the ninth write (`08f388f:Devices/MD1600IO/MDBusArbiter.cpp:562-575`). Confidence: `official` plus `consensus` for a complete nine-write sequence (Sega software manual p. 78, sound manual p. 1, and those four cores). Partial sequences are `unknown`.
- **crates/top-z80/src/lib.rs §22** — The spec's N-02 list does not include this protocol. D-12's "N-02 family" tag was a filing hint, not a claim that the questions are the same. Reads of `$6000` do not shift, in the specified full-sequence rule.

## How it could be settled

Test E-1 from the Z80 spec, scored without assuming either model: write 4 times and 10 times as well as 9, read a known byte from the bank window, store the address that answered into save RAM. One hardware run distinguishes shift-now from commit-on-ninth.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-z80/src/lib.rs` §20 D-12): the shift model. Every write shifts immediately. E-1 records partial sequences against both models and is allowed to overturn the interim.
