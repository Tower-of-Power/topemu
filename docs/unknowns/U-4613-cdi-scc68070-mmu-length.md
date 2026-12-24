---
system: cdi
component: "SCC68070 MMU"
question: "Is a displacement equal to the segment length inside the segment, how is the length applied to a stack segment, and when is the MMU status cleared?"
impact: low
impact_note: "no player software is known to enable the MMU"
filed_from: "[SCC68070 MMU](../../crates/top-scc68070/src/mmu.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4613 — MMU length limit and status lifetime

## Question

Is a displacement equal to the segment length inside the segment, how is the length applied to a
stack segment, and when is the MMU status cleared?

## Why it matters

An operating system that uses the MMU would fault one block early or late.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, §7.3.2 calls the field the
number of 1 KB blocks, which makes a displacement equal to it the first one outside. Table 27
says that a violation is a displacement that exceeds the length, which makes it the last one
inside (both official). Table 24 allows 2048 blocks, which 11 bits can only express in the second
reading. §7.3.1 says that stack segments grow from high to low addresses and gives no rule for
the comparison. No text says when the status register is cleared.

## Current behaviour

`mmu::Mmu::translate` allows a displacement up to and including the length. In a stack segment it
counts the length from the highest displacement. The status keeps the last fault.

## How to resolve

A test program on a real player, or the manual of a memory access controller of the same family.
