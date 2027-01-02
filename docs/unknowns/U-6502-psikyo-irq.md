---
system: arcade
component: "Psikyo vertical interrupt control"
question: "What do reads and partial writes of the vertical interrupt control do, and how does PS4 release level 4?"
impact: high
filed_from: "[Psikyo SH-2 research](../research/psikyo-sh2/README.md) (issue #5275)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6502 — Psikyo vertical interrupt control

## Question

What do reads and partial writes of the vertical interrupt control do, and how does PS4
release level 4?

## Why it matters

A lost rearm or a wrong status bit changes field pacing or leaves a game in a wait loop.

## What the references say

Single-source. S:367–380,531,544,566 mentions a speed-sensitive bit but models watchdog or
inert reads. F:367–372,460–464 accepts different byte lanes. D:165–168,275–277,534 holds a
request from the left head until acceptance. H §5 is official for the CPU only.

[Source keys and pinned revisions](../research/psikyo-sh2/README.md#references). The hardware answer is unknown.

## How it could be settled

Correlate IRL, both syncs and byte enables. Mask interrupts over two fields, vary write
lanes and values, then overlap a Yamaha timer expiry. Record readback and reassertion.

## Current implementation choice

`crates/top-arcade-psikyo-sh2/src/event.rs` keeps one pending bit per source. A write to byte
0305FFDD with bits 7 and 6 clear releases vertical blank (`src/bus.rs`). Reads of the register
return 0. No synthetic speed bit.

PS4 does the same at byte 03003FE5. The comparison ignores writes there and drops the request
when the CPU takes it. The level 4 handlers of the eight PS4 programs, or the routine that they
call first, have a byte write of 0 there. This is from their code, not from a board. Both
models give one interrupt for each field as long as the handler makes that write.
