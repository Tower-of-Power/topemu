---
system: n64
component: VR4300 integer unit
question: "Does a partial LWR leave bits 63..32 of the register unchanged when the processor uses 32-bit addressing?"
impact: low
impact_note: "only 64-bit code that reads the upper half after a partial LWR can tell; the usual LWL and LWR pair always ends sign-extended"
filed_from: "[VR4300 load and store addressing](../../crates/top-vr4300/src/memory.rs) (family plan, tickets CPU-04 and CPU-05)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5106 — upper half of the register after a partial LWR

## What is known

NEC's manual (instruction page of `LWR`, read) gives two rules. In 64-bit mode
the merged word is sign-extended whatever the number of bytes loaded. In 32-bit
mode the upper half is "not affected" when fewer than four bytes are loaded.
The manual also says 64-bit operations are always valid in kernel mode, so
kernel code with `Status.KX` clear can see the difference.

## Current code path

`top_vr4300::memory::load_word_right` sign-extends the merged word in every
case.

## How to settle

A hardware test that fills the upper half, runs a partial `LWR` in kernel mode
with `KX` clear, and reads the register with `SD`.
