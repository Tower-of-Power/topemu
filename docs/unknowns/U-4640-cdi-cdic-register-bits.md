---
system: cdi
component: "CDIC disc interface"
question: "What are the bits of each CDIC register and the command codes the command register accepts?"
impact: high
impact_note: "no disc read, no audio play and no boot is possible without them"
filed_from: "[CDIC disc interface chip](../../crates/top-cdic/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4640 — CDIC register bits and command codes

## Question

What are the bits of each CDIC register and the command codes the command register accepts?

## Why it matters

Every disc operation goes through the command, time, file and channel registers, and the buffer and control registers report what arrived. Without the bit meanings the system software cannot read a single sector.

## What the references say

cdifan, *cdichips*, `ims66490cdic.md` is the only public description. It was made by studying
the players' disc drivers, says that no datasheet or technical summary is public, and leaves
its register description section unwritten. It lists the register names and offsets and the buffer ranges only (write-up, single source).

## Current behaviour

`top_cdic::Cdic` stores every written word and returns it on read. No command runs and no status changes.

## How to resolve

Take the documented behaviour of a reference emulator as the contract, register by register, and confirm with a logic capture on a real board where the references disagree.
