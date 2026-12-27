---
system: tdo
component: "FMV cartridge, CL450"
question: "Which interrupt sources start enabled, and when does SetInterruptMask affect a pending event?"
impact: medium
impact_note: "lost or extra interrupts during playback and host acknowledgement"
filed_from: "[CL450 host interface](../../crates/top-cl450/src/lib.rs) (issue #903)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3751 — CL450 interrupt mask changes

## Question

What mask does the program install on load or Reset? Which argument bits
enable interrupts? If a picture completion lets the program execute
`SetInterruptMask`, which mask applies to that picture and to events
waiting for the host to acknowledge an earlier interrupt?

## Why it matters

If publication checks a newer mask, a completion the host is waiting for
can disappear. Enabling a source could also expose an earlier event.

## What the references say

The [cartridge spec](../specs/tdo/fmv-cartridge.md) §6, claim 13
(`official` for the standard program) lists the queued command, the eleven
mask bits and the status handshake. The survey does not specify the initial
mask, polarity or the order of sampling and dispatch. U-3741 tracks the
program version and U-3748 tracks command service and host memory layout.

## How it could be settled

Check the matching program documentation and trace the status word and
interrupt pin after load and Reset. Enable just picture completion, queue
a mask change before a picture finishes, then repeat with the previous
status held until after the change. Reverse the two masks and compare.

## Current implementation choice

The caller supplies the initial enables. Dispatch replaces them with the
set bits of the first argument, ignoring reserved bits. The decoder and
other event sources sample those enables as events occur, before any
dispatch made possible by that picture. Accumulated events survive later
mask changes. The sequence-only Reset operation has no interrupt effects.
