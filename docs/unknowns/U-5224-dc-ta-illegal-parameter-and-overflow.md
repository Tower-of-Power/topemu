---
system: dc
component: "Tile accelerator"
question: "What does the tile accelerator do after an illegal parameter, and when the object list or the parameter area reaches its limit?"
impact: medium
impact_note: "error interrupts and display lists that exceed their buffers"
filed_from: "[Holly specification](../../crates/top-holly/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5224 — Illegal parameters and overflow in the tile accelerator

## Question

After a control word with a reserved parameter type or list type: are the following units discarded until the next end of list, or parsed normally? When `TA_NEXT_OPB` reaches `TA_OL_LIMIT` or `TA_ITP_CURRENT` reaches `TA_ISP_LIMIT`: is the input dropped, and do the pointers keep counting?

## Why it matters

Programs that overflow their vertex buffer rely on the hardware dropping the excess without corrupting texture memory.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*: names the three error interrupts (illegal parameter, object list pointer overflow, ISP/TSP parameter overflow) and says writing stops at the limit (official, confidence medium on the wording).

- lxdream (<https://github.com/lxdream/lxdream>, `test/testta4.data`, `test/testta5.data`, `test/testta-fail.data`): expected results of a test program that ran on the console (measured by its author, confidence medium). They settle the limits of both areas, an end of list inside a strip, a strip that is too short and the first global parameter inside a strip. One sequence with three global parameters inside strips stores a second and a third piece made of copies of one vertex; the rule behind it is not clear. The cases for a reserved list type and for vertices without a global parameter show that the chip stores something instead of dropping the units.

## How it could be settled

A test program with small limits that reads the pointers and the memory behind the limit after an oversized list.

## Current implementation choice

The input stage (`crates/top-holly/src/ta.rs`) raises the illegal parameter interrupt, drops the 32-byte unit and reads the next one as a new parameter. It does the same for a vertex without a global parameter and a sprite in a modifier volume list. The output stage (`crates/top-holly/src/ta_bin.rs`, quirks 8, 9, 11 and 12) follows the measured results for the limits and for errors inside a strip. After a global parameter inside a strip it ignores the rest of the list.
