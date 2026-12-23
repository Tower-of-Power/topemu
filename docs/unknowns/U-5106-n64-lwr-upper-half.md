---
system: n64
component: VR4300 integer unit
question: "What does LWR leave in bits 63..32 of the register when it loads fewer than four bytes?"
impact: low
impact_note: "only 64-bit code that reads the upper half after a partial LWR can tell; the usual LWL and LWR pair always ends sign-extended"
filed_from: "[VR4300 load and store addressing](../../crates/top-vr4300/src/memory.rs) (family plan, tickets CPU-04 and CPU-05)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5106 — upper half of the register after a partial LWR

## What is known

`LWR` merges the low bytes of a word from memory into the low part of the
register. When the address is the last byte of the word, all four bytes are
loaded and the result is sign-extended to 64 bits. When fewer bytes are
loaded, bit 31 of the result comes from the old register value. The MIPS III
architecture text (recalled, not re-read) does not fix the upper half in
that case: it may be left unchanged or filled with copies of bit 31.

## Current code path

`top_vr4300::memory::load_word_right` sign-extends the merged word in every
case. This is a placeholder, not asserted as hardware behaviour.

## How to settle

Read NEC's instruction appendix for `LWR`, then the expected results of the
hardware-verified system test suite named in
`docs/research/n64/hardware.md` (section 5), and keep or replace the
placeholder.
