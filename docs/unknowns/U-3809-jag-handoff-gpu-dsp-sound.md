---
system: jag
component: "Firmware handoff"
question: "What GPU, DSP, `SMODE`, `SCLK`, Jerry timer and joystick state does a retail boot ROM leave, and does any cartridge rely on it?"
impact: medium
impact_note: "an open ROM that never starts the GPU leaves a different state"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3809 — GPU, DSP, sound and joystick state at handoff

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

What GPU, DSP, `SMODE`, `SCLK`, Jerry timer and joystick state does a retail boot ROM leave, and does any cartridge rely on it?

## Why it matters

The retail check runs on the GPU and the retail ROM plays a startup sound. A cartridge could depend on a running clock, a loaded table or a flag left by either.

## What the references say

Note 6 says firmware uses the GPU and initializes sound. The [Jerry specification](../../crates/top-jerry/src/lib.rs) describes reset state and leaves the `SMODE` and `SCLK` reset values to U-2851. No specification describes the state after the ROM has finished.

## How it could be settled

Read the registers and stopped-core state at the first cartridge instruction of a stock boot. Then run the project's test cartridges under the open ROM and look for differences.

## Current implementation choice

None. Stock firmware decides. The open ROM design leaves both processors and the timers stopped.
