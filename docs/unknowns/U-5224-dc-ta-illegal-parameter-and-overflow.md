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

## How it could be settled

A test program with small limits that reads the pointers and the memory behind the limit after an oversized list.

## Current implementation choice

The input stage (`crates/top-holly/src/ta.rs`) raises the illegal parameter interrupt, drops the 32-byte unit and reads the next one as a new parameter. It does the same for a vertex without a global parameter, a sprite in a modifier volume list, and floating colour with two volumes. Overflow is not implemented.
