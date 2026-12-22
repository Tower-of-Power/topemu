---
system: snes
component: "NEC DSP reset retention and phase"
question: "Which DSP latches, RAM words and clock phases persist through an SNES console reset?"
impact: medium
impact_note: "A reset in the middle of a handshake or shared-RAM command can change the next observed byte or completion time."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3016 — NEC DSP reset retention and phase

- System — `snes`
- Impact — medium
- Source keys and contract — [S-SNES-NEC](../../crates/top-core/src/snes/chips/nec_dsp.rs), #908, M-SNES D1/D6 (#651)

## Question

Which DSP latches, RAM words and clock phases persist through an SNES console reset?

## Why it matters

A reset in the middle of a handshake or shared-RAM command can change the next observed byte or completion time.

## What the references say

Mesen2 resets its architectural state and master counter while
retaining the allocated RAM and stack backing (**single-source Mesen2**,
`Core/SNES/Coprocessors/DSP/NecDsp.cpp:76–77,119–134,152–179`,
`Core/SNES/SnesMemoryManager.cpp:79–85`,
`Core/SNES/SnesConsole.cpp:87–106`).
Its separate polling-loop shortcut is stored outside architectural
state. The NEC µPD77C25 data sheet specifies a pin reset of selected
registers only. MAME follows a narrower reset than Mesen2
(`src/devices/cpu/upd7725/upd7725.cpp:165–181`), and nocash reports RP
set to $3FF on pin reset. Oscillator phase at the first reset-relative
host strobe is unknown.

## How it could be settled

Observe the reset signal and first host strobes while interrupting
repeatable transactions with seeded registers and battery RAM.
Distinguish cold power, console reset and an isolated reset-pin pulse.

## Current implementation choice

Zero architectural registers on reset, keep the RAM and stack
backing, and define the phase at the new master epoch. Re-establish
polling-loop eligibility from the post-reset instruction stream.
