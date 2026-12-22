---
system: jaguar
component: "Jerry: interrupt controller"
question: "Do timer, serial, UART and DSP events set their `JINTCTRL` pending bit while their enable is clear, and does Tom's enable affect Jerry's latch?"
impact: low
impact_note: affects only software that polls a disabled source
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2850 — Jerry pending latches for disabled sources

- System — `jaguar`
- Impact — low — affects only software that polls a disabled source
- Source keys and contract — `crates/top-jerry/src/lib.rs`

## Question

Do timer, serial, UART and DSP events set their `JINTCTRL` pending bit while their enable is clear, and does Tom's enable affect Jerry's latch?

## Why it matters

A handler or polling loop would see different pending bits.

## What the references say

Virtual Jaguar latches timer, DSP and UART events only while enabled (timers also only while Tom's Jerry enable is set) and the external source always. MAME latches every source. The Technical Reference Manual rev. 8 says a read returns the pending interrupts and no more.

## How it could be settled

A console ROM that runs a timer with its enable clear, reads `$F10020`, then repeats with Tom's enable in both states.

## Current implementation choice

Latch only while Jerry's enable is set (external source always); Tom's enable does not affect Jerry's latch.
