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

None yet. The specification defines the documented behavior.
