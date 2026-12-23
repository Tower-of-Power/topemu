---
system: jag
component: "Firmware handoff"
question: "Which cartridges use the sound program or other data that a retail boot ROM leaves in DSP RAM, GPU RAM or the workspace?"
impact: medium
impact_note: "those cartridges may have faulty sound under an open ROM"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3809 — GPU, DSP, sound and joystick state at handoff

- System — `jaguar`
- Impact — medium
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

Which cartridges use the sound program or other data that a retail boot ROM leaves in DSP RAM, GPU RAM or the workspace?

The register state, the other half of the first question filed here, is answered.

## Why it matters

The retail check runs on the GPU and the retail ROM plays a startup sound. A cartridge could depend on a running clock, a loaded table or a flag left by either.

## What the references say

The [hand-over specification](../specs/jag/cartridge-handoff.md) records it, observed on both retail ROMs in an emulator. Both processors are stopped with their flags clear and big-endian mode set. `SCLK` is `$13`, `SMODE` is `$15`, Jerry's timers are 0, and `JOYSTICK` has outputs and audio on. DSP RAM still holds the startup sound program.

Virtual Jaguar's source reports cartridges with faulty sound only when the stock ROM did not run, and says that copying the sound program alone did not repair them (`src/core/jaguar.c`, comments after the timer setup in the start without a console ROM; single-source).

## How it could be settled

Under a stock ROM, set a read and execute watch on DSP RAM and GPU RAM from cartridge entry to the cartridge's first write of each address. Then clear one area at a time before entry and listen for a difference.

## Current implementation choice

None. Stock firmware decides. The open ROM leaves both processors and the timers stopped and their RAM at fixed values.
