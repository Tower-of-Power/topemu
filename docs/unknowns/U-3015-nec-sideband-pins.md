---
system: snes
component: "NEC sideband pin routing and acknowledgements"
question: "Which serial, interrupt and general-purpose pins are electrically usable on the cartridge PCBs?"
impact: low
impact_note: "Software that branches on serial acknowledgement or uses sideband signals can reveal different input state."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3015 — NEC sideband pin routing and acknowledgements

- System — `snes`
- Impact — low
- Source keys and contract — [S-SNES-NEC](../../crates/top-core/src/snes/chips/nec_dsp.rs), #908, M-SNES D1/D6 (#651)

## Question

Which serial, interrupt and general-purpose pins are electrically usable on the cartridge PCBs?

## Why it matters

Software that branches on serial acknowledgement or uses sideband signals can reveal different input state.

## What the references say

Mesen2 uses SIC/SOC for the modeled JP serial tests and holds
serial latches without wire activity (**single-source Mesen2**,
`Core/SNES/Coprocessors/DSP/NecDsp.cpp:496–499,528–592`).
ares/bsnes test separate acknowledge state
(`ares/component/processor/upd96050/instructions.cpp:201–205` and
`bsnes/processor/upd96050/instructions.cpp:206–210`).
MAME's standalone processor additionally models INT and some pin/logical
effects (`src/devices/cpu/upd7725/upd7725.cpp:275–288,313–330,527–531,557–562`).
NEC's data sheet specifies the generic pin interface. Physical cart routing
and reliable transitions have not been established for all specimens.

## How it could be settled

Continuity-test the pins on each PCB class and capture their state
while changing SR and the serial latches. Probe transitions at the
discernible serial clock and INT edges where the board exposes them.

## Current implementation choice

Use the Mesen2 serial latch and branch semantics in the cartridge
profile. Retain SR output/interrupt-enable bits as data without adding
serial, GPIO or external interrupt events.
