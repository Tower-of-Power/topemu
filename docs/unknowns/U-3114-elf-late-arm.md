---
system: a2600
component: "ELF late Arm and queue limits"
question: "What does the 6507 read when the Arm is too slow to supply the next byte, and which run-ahead, back-pressure and coalescing constants are observable?"
impact: medium
impact_note: "what the 6507 sees when the Arm is late."
filed_from: "ELF cartridge and Cortex-M core specifications ([`elf.rs`](../../crates/top-a2600/src/cart/elf.rs), [`top-cortexm`](../../crates/top-cortexm/src/lib.rs), issue #1146) on 2026-12-18"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3114 — ELF late Arm and queue limits

- System — `a2600`
- Impact — medium
- Source keys and contract — issue #1146 (R-A26-ELF), `crates/top-a2600/src/cart/elf.rs`, `crates/top-cortexm/src/lib.rs`, M-A26 epic #317

## Question

What does the 6507 read when the Arm is too slow to supply the next byte, and which run-ahead, back-pressure and coalescing constants are observable?

## Why it matters

A program that computes longer than the 6507's budget is the central failure mode of the format. The emulation chooses what such a program sees, and the host-schedule constants (lead of 3 to 6 cycles, queue limit 10, capacity 16,384, coalescing of same-address entries) are part of determinism.

## What the references say

Hardware: the Arm spins until the address on the bus equals the awaited address, then drives; if the console got there first the data lines keep the previous output state or float (`vcsLib.c`, `InjectRomByte`; official, vendor source). Stella consumes a queued entry only when its address matches and its time stamp is due, otherwise keeps driving the last byte (`BusTransactionQueue.cxx`; `CartELF.cxx:446-466`; single-source). Gopher2600 streams bytes with a 200-entry boundary and a cycle-debt estimate of 150 per host call and treats a detected infinite loop in the Arm as a sync point (`elf.go:382-441`, `stream.go`; single-source).

## How it could be settled

Capture a deliberately slow program on hardware and read the data bus; compare the number of cycles of lag the references tolerate.

## Current implementation choice

Stella's rule with exact arithmetic: the head entry is consumable when due at the strobe of the cycle; the drive state is kept otherwise; constants fixed as in the ELF header section 6.3.
