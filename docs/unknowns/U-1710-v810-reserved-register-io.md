---
system: pcfx
component: "Reserved register 30 and misaligned port reads"
question: "Is ID 30 readback 6 invariant over reset, writes and V810 revisions, and which misaligned I/O accesses produce all ones without a port strobe?"
impact: medium
filed_from: "[V810 CPU specification](../../crates/top-v810/src/lib.rs) (S-FX-CPU #643)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1710 — Reserved register 30 and misaligned port reads

- System — `pcfx`
- Impact — medium
- Source keys and contract — [V810 header and references](../../crates/top-v810/src/lib.rs), S-FX-CPU #643

## Question

Is ID 30 readback 6 invariant over reset, writes and V810 revisions, and which misaligned I/O accesses produce all ones without a port strobe?

## Why it matters

These are board and revision differences that can surface in CPU tests and peripheral probes.

## What the references say

NEC reserves ID 30 and describes masking operand addresses (official). Mednafen reads reserved IDs as zero and calls the aligned port (single-source). FE_game hwtest4 page 8(a) read ID 30 as 6, and hwtest2 page 1 read all ones for misaligned timer-port IN.H/IN.W (hw-measured).

## How it could be settled

Probe all reserved IDs before and after masked writes on more than one CPU. Capture port bus strobes when reading odd and halfword-offset addresses in multiple devices.

## Current implementation choice

Use retail ID 30 readback and misaligned IN results in §§2 and register map. Discard reserved writes.
