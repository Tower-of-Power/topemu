---
system: jaguar
component: "Coprocessor reset"
question: "After a normal stock reset, on which controller edge can the first GPU, OP and blitter transfers run?"
impact: medium
impact_note: "ordering of initial GPU, Object Processor and blitter activity."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2802 — First coprocessor bus cycle after reset

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), S-JAG-SYS #537

## Question

After a normal stock reset, on which controller edge can the first GPU, OP and blitter
transfers run?

## Why it matters

This affects ordering of initial GPU, Object Processor and blitter activity.

## What the references say

[Atari Jaguar Technical Reference Manual, rev.
8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf) describes a reset lock (U-2806)
and gives no first-cycle timing. Virtual Jaguar and MAME model neither. The alignment remains
unmeasured.

## How it could be settled

Passively capture ordinary startup with stock firmware and a known-good retail cartridge.
Record reset and the first visible GPU, OP and
blitter bus activity.

## Current implementation choice

No reset gating. The first transfer runs on the first controller edge that grants the
requesting master. The lock described by the manual is U-2806.
