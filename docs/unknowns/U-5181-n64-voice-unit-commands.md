---
system: n64
component: Joybus voice unit
question: "What do joybus commands `0x09` to `0x0D` of the voice unit do?"
impact: low
impact_note: "two titles"
filed_from: "[Joybus specification](../../crates/top-joybus/src/lib.rs) (family plan, ticket S0-JOY)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5181 — Voice unit commands

## What is known

The joybus documentation attributes commands `0x09` to `0x0D` to the voice unit and does not describe them.

## Current code path

`top-joybus` does not decode them.

## How to settle

Parked with the voice unit (plan, section 1) until documentation exists.
