---
system: arcade
component: "Midway Zeus — C32 DMA address reload"
question: "Which address does the C32 use after a CPU write to a DMA address register during an outstanding access?"
impact: medium
filed_from: "[C32 peripheral bus](../../crates/top-tms320c3x/src/peripherals.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6346 — DMA address reload during a bus access

## Question

Does a CPU address reload take precedence over the DMA address step at
completion, and when can the CPU read the new value?

## Why it matters

The answer determines which word follows a stalled transfer when software
changes the source or destination of a running channel.

## What the references say

Texas Instruments, [TMS320C3x User’s Guide, SPRU031F](https://www.ti.com/lit/pdf/spru031f),
§12.3.3.2 (official), places address modification at the end of each
corresponding access. It does not specify the priority of a CPU reload
during that access.

## How it could be settled

Run code from internal RAM. Hold external ready inactive during a DMA
read, write a different source address, and capture register readback
and bus addresses before and after releasing ready. Repeat for writes,
both address directions, and a reload of the original address.

## Current implementation choice

The bus finishes the launched access with its original address, data and
width. Register reads reflect the latest CPU write. The next access uses
that value without first applying an increment or decrement.
