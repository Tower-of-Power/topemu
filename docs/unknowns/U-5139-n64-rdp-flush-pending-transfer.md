---
system: n64
component: RDP interface
question: "Does the flush flag of `DP_STATUS` also drop a command transfer that waits for the running one?"
impact: low
impact_note: "software uses the flag to reset a stuck transfer; it normally writes new addresses afterwards"
filed_from: "[RDP specification](../../crates/top-rdp/src/lib.rs) (family plan, ticket S0-RDP)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5139 — RDP flush and the waiting transfer

## Question

Command transfers are double-buffered. Setting the flush flag ends the
running one. Whether the waiting one is dropped too, and what the two pending
bits then read, is not known.

## Why it matters

A waiting transfer that survives would start as soon as another end address
is written, before the transfer the software meant to start.

## What the references say

The N64brew wiki page *Reality Display Processor/Interface* (read
2026-12-24, community documentation) says that all transfers "in progress or
started" end at once while the flag is set. It does not mention a waiting
transfer.

## How it could be settled

A test ROM that queues two transfers with the interface frozen, pulses the
flush flag, and reads the status and address registers.

## Current implementation choice

`Dp::write_status` in `top-rdp` ends the running transfer and keeps the
waiting one.
