---
system: pce
component: "HuC6280 CPU"
question: "How broadly does the zero-data internal I/O rule apply to block-source reads, including IRQ mirrors and the external video and CD boundaries?"
impact: high
impact_note: "block copies and peripheral side effects."
filed_from: "[HuC6280 specification](../../crates/top-huc6280/src/lib.rs) (issue #472)"
---
# U-1605 — HuC6280 block io read suppression

## Question

How broadly does the zero-data internal I/O rule apply to block-source reads, including IRQ mirrors and the external video and CD boundaries?

## Why it matters

A block transfer can copy different bytes, leave different values in the I/O buffer, and trigger different controller or video side effects depending on which decoders are active.

## What the references say

MacDonald reports zero with preserved buffer for block reads from the named internal I/O groups on TurboGrafx-16 (hardware report). Mednafen pce, Geargrafx and ares suppress all four groups including mirrors (consensus). Pinned Mesen2 uses ordinary reads throughout (reference divergence).

Source revisions and locations are in the [HuC6280 specification](../../crates/top-huc6280/src/lib.rs).

## How it could be settled

Prime the buffer with a nonzero sentinel, then TAI or TII from each I/O group, from the last byte of each mirror and across the video/I/O and I/O/CD boundaries. Read the buffer after each transfer and repeat at both speeds.

## Current implementation choice

Use ordinary register effects for the pinned reference and keep the block source access distinct as in note 7.
