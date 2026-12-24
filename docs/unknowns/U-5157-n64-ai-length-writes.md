---
system: n64
component: Audio interface
question: "What does a write to the audio length register do when two buffers are already held, and what does a length of zero do?"
impact: low
impact_note: "software waits for the full bit before it writes; a wrong rule shows only in software that does not"
filed_from: "[Nintendo 64 board specification](../../crates/top-n64/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5157 — Audio length writes without room or with zero

## What is known

The *Audio Interface* page of the N64brew wiki (revision 5924) describes the queue of two buffers, but not a length written while both are held, nor a length of zero.

## Current code path

`Ai::write` in `crates/top-n64/src/ai.rs` drops both writes, and with two buffers held it drops the address write as well.

## How to settle

A test ROM on a console: write a third buffer of recognisable samples, and a zero length, and record the status, the length readback and the output.
