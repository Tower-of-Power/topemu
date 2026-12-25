---
system: cdi
component: "SCC68070 DMA"
question: "What does a DMA channel do on a start with status bits set, on an abort while idle, and with a transfer count of zero?"
impact: low
impact_note: "drivers that recover from errors"
filed_from: "[SCC68070 DMA](../../crates/top-scc68070/src/dma.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4610 — DMA start rules

## Question

What does a DMA channel do on a start with status bits set, on an abort while idle, and with a
transfer count of zero?

## Why it matters

A driver that restarts a channel without clearing its status sees a different status value.

## What the references say

Philips Semiconductors, *SCC68070 Product specification*, April 1993, Table 44 calls a start with
status bits set a timing error (official). It does not say whether the operation-complete flag
is set too, nor what happens to an operation that is still running. Table 40 describes the abort
of a current operation only. The count is decremented for each operand and the operation ends at
zero; an initial zero is not mentioned.

## Current behaviour

`dma::DmaChannel` sets the error flag and code on such a start and lets a running operation go
on, ignores an abort while idle, and moves 65536 operands for a count of zero.

## How to resolve

A test program on a real player.
