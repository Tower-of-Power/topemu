---
system: a8
component: flash
question: "What are the remaining flash polling bits, completion latencies and command-window boundaries on the adopted AMD parts?"
impact: resolved
impact_note: "retired: hardware out of scope since 2026-12-23"
filed_from: "[Atari 8-bit cartridge specification](../../crates/top-cart/src/a8/mod.rs) (issue #1835)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3358 — Flash command boundaries

Retired: the Atari 8-bit computers left the product; the XEGS console does not have this hardware.

## Question

When do byte program, chip erase and queued sector erase become visible on
each chip, and what drives the polling bits and ID offsets?

## Why it matters

Software may decide when it can write again from the exact sequence of
flash reads.

## What the references say

The cartridge spec, note 7, gives sector-erase command windows for the
F010/F010B and F040B and specifies DQ6/DQ2 toggling (single-source, Altirra).
It gives geometry for the F002BT but leaves its timing open. U-3354 tracks
the chip selection and physical revisions.

## How it could be settled

Record polling reads and contents around command and completion edges
for each adopted part, including a second sector command and a reset.

## Current implementation choice

Use the F040B's 143-cycle command window for the F002BT. Commit queued
sectors together at the window deadline, extend the window on another
$30, and make program and chip erase effective on the final write. Start
DQ6/DQ2 clear, toggle on every real busy read, and carry the other bits
from the array. Decode ID bytes at low byte offsets zero and one and drive
zero elsewhere. Reset drops the uncommitted command queue and retains
working array changes.
