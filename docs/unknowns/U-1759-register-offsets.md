---
system: pcfx
component: "HuC6273 register and unsupported access behavior"
question: "What are the observable values for undocumented reset bits, unsupported access widths, reserved offsets and malformed command encodings?"
impact: low
impact_note: "unsupported accesses and diagnostics."
filed_from: "[PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md) report (S-FX-GA #668) on 2026-12-21"
---
# U-1759 — HuC6273 register and unsupported access behavior

## Question

What are the observable values for undocumented reset bits, unsupported access widths, reserved offsets and malformed command encodings?

## Why it matters

Guests can observe diagnostics and recovery paths even when ordinary operation avoids them.

## What the references say

The original Japanese register figures establish functional access directions, fields and documented reset values. The chip manual reserves offset `0x40` and the board table calls it a PE test register. The unpacked texture diagram and prose give inconsistent width annotations. FIFO overflow retention, zero-byte macros, test internals and undefined register reads remain unverified.

The [Aurora specification](../../crates/top-huc6273/src/lib.rs) identifies the sources and confidence levels.

## How it could be settled

Read the registers before initialization and probe reserved lanes, result writes and interrupted command streams on a card.

## Current implementation choice

Undefined front-end latches and unsupported access reads return zero after
power-on. Odd halfword writes, non-FIFO word writes, reserved offsets, and
unsupported diagnostic writes have no effect. A full FIFO drops the incoming
word and latches OVF. A zero-byte macro completes on its next service cycle.
An invalid header starts header search at the next word. An invalid required
terminator is consumed and sets CSE. A zero-length primitive keeps accepting
vertices until restart. The guest must allow the documented wait after either
reset. Writes during recovery are suppressed outside the reset register.
