---
system: a2600
component: "ELF queue details"
question: "Does `put_at` move the sequential counter, which cycle completes a blocked read, and what does the queue show after a fault?"
impact: low
impact_note: "kernels that mix `vcsEndOverblank` with their own byte stream."
filed_from: "the ELF cartridge implementation (issue #425)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3125 — ELF queue details the specification left open

- System — `a2600`
- Impact — low
- Source keys and contract — issue #425, `crates/top-a2600/src/cart/elf.rs` (sections 4.4 and 5), M-A26 epic #317

## Question

Three details of the bus transaction queue are not fixed by the header: does `put_at` move the sequential counter, which 6507 cycle completes a blocked `vcsRead4`/`vcsRead6`, and does a fault empty the queue?

## Why it matters

A kernel that mixes `vcsEndOverblank` with its own `put` stream, or that reads an address the program also executes from, sees a different byte stream if the readings differ. A debugger shows a different queue after a fault.

## What the references say

The header's reset sequence queues `put_at($00, $1FFC)` and `put($10)` for the two vector bytes, which only works when the counter follows the address. Both emulators place those bytes at fixed addresses (single-source each, medium). The read protocol is "block until the 6507's read of ad, with an empty queue and the address matching"; neither emulator's source was opened by this implementation.

## How it could be settled

A hardware capture of a `vcsRead4` of an address that the 6507 also fetches from; a program that follows `vcsEndOverblank` with its own `put` stream.

## Current implementation choice

`put_at(b, a)` sets the counter to `a + 1` modulo `$2000`. A read completes on the first cycle that is an instruction data read (`LDA abs`'s last cycle), at the awaited address, with the queue empty. A fault empties the queue, as the header's section 8 says, so the debugger sees the empty queue and the fault record.
