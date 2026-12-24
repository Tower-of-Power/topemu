---
system: n64
component: RDRAM
question: "From which output current on can a memory module be read, and which words does a read without a module return?"
impact: low
impact_note: "the boot code searches the current itself; programs that read missing memory only look for its size"
filed_from: "[RDRAM module](../../crates/top-n64/src/rdram.rs) (ticket R-SPEC-IO)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5159 — RDRAM current limit and words without a module

## What is known

The N64brew wiki pages *RDRAM* and *RDRAM Interface* (community
documentation, read 2026-12-24) give the current field of the mode register and
say that the boot code searches a value for each module and stores it. They
give no limit. ares takes a random lower limit of 8 to 11 and an upper one of
14 to 17, and drops bits at random between the two.

The same pages say that a read without a module returns zero, except for some
words in the first 8 KiB of every 512 KiB. A dump of one console shows them;
some look like module registers. No rule is known.

They also do not say whether the automatic-current bit of the mode register is
inverted on a read. ares inverts it; we do not, because the page names only the
current field and the multiplier bit.

## Current code path

`NEEDED_CURRENT` in `crates/top-n64/src/rdram.rs` is one fixed limit: below it
a read gives zero, from it on the data. All reads without a module give zero.

## How to settle

A program on the console that lowers the current of one module step by step and
counts the wrong bits, reads the mode register in both current modes, and dumps
the first 8 KiB from 4 MiB on with different register contents.
