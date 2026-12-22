---
system: pce
component: "HuC6280 CPU"
question: "Which value is held in the I/O buffer immediately after /RESET, and do writes to the two unused IRQ slots charge the latch on all revisions?"
impact: low
impact_note: "diagnostics and initial held bits."
filed_from: "[HuC6280 specification](../../crates/top-huc6280/src/lib.rs) (issue #472)"
---
# U-1608 — HuC6280 io buffer reset and unused writes

## Question

Which value is held in the I/O buffer immediately after /RESET, and do writes to the two unused IRQ slots charge the latch on all revisions?

## Why it matters

Software can read held bits with PSG, timer and IRQ reads, even before a conventional I/O write.

## What the references say

MacDonald's notes report partial readback and latching in the on-chip I/O range, but describe unused IRQ slot writes as having no function in the interrupt controller. Mesen2 and Geargrafx both update the buffer for writes to these slots. Deterministic Mesen2 starts at zero while Geargrafx and Mednafen start at $FF (reference divergence).

Source revisions and locations are in the [HuC6280 specification](../../crates/top-huc6280/src/lib.rs).

## How it could be settled

Read the write-only PSG window before any I/O write after cold or warm reset. Write two different bytes to IRQ slots 0 and 1 and repeat the PSG and partial register reads.

## Current implementation choice

Use a zero initial buffer and take the complete byte on every write listed in note 10.
