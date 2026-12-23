---
system: n64
component: PIF joybus frame
question: "What does the PIF do with a joybus frame whose transmit and receive lengths run past the end of PIF RAM?"
impact: low
impact_note: "only malformed frames; test ROMs may probe it"
filed_from: "[Joybus specification](../../crates/top-joybus/src/lib.rs) (family plan, ticket S0-JOY)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5168 — Joybus frames that overrun PIF RAM

## What is known

A frame is a sequence of transfers, each with a transmit length, a receive
length, the bytes to send and room for the answer, inside the first 63 bytes
of PIF RAM. The documentation read while the skeleton was written describes
well-formed frames only.

## Current code path

`top_joybus::parse` stops at the first transfer whose bytes would pass the
end of the frame area and reports the transfers before it. This is not
asserted as hardware behaviour.

## How to settle

Ticket R-SPEC-PIF re-reads the PIF documentation. If it is silent, the
reference emulator's behaviour is taken through a research thread and a
hardware test is proposed.
