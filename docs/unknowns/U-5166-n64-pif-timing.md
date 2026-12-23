---
system: n64
component: PIF
question: "How long do a joybus frame, each transfer and the boot-phase window of the PIF take, in RCP clocks?"
impact: medium
impact_note: "input latency and the serial interrupt time; the boot window decides when a console without the terminate command halts"
filed_from: "[Joybus specification](../../crates/top-joybus/src/lib.rs) (family plan, ticket S0-JOY)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5166 — PIF and joybus timing

## What is known

The documentation gives the boot window as about five seconds and describes the serial protocol's bit times. Durations in clock units were not collected.

## Current code path

`top-joybus` parses frames and has no timing.

## How to settle

Ticket R-SPEC-PIF and plan ticket JOY-12.
