---
system: gb
component: "APU frame sequencer / DIV"
question: "Can toggling CGB double-speed mode generate a spurious DIV-APU edge independently of STOP resetting DIV, and how do the APU clocks behave across STOP on DMG, MGB, CGB and AGB?"
impact: medium
impact_note: "speed-switch and STOP phase alignment with length counters and envelopes"
filed_from: "[Game Boy APU spec and M-GB × M-GBA cross-plan contract](../../crates/top-gb-apu/src/lib.rs) (issues #759 and #462) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2030 — DIV-APU frame sequencer across CGB speed switch and STOP

- System — `gb`
- Impact — medium
- Source keys and contract — Game Boy APU specification (`crates/top-gb-apu/src/lib.rs`), R-APU #759, M-GB epic #742

## Question

Can toggling CGB double-speed mode (switching the frame-sequencer tap between system-counter bit 12 and bit 13) generate a spurious DIV-APU falling edge independently of STOP resetting the system counter, and how do the APU internal clocks and frame sequencer behave across STOP entry, stopped duration, and wake-up on DMG, MGB, CGB, and AGB?

## Why it matters

CGB games that enter double-speed mode while music is playing or that rely on exact phase alignment between `DIV`, length counters, and envelopes (such as `age-test-roms/speed-switch/spsw-ch2-lc-delay-cgbBCE.gb`) depend on how speed switches and STOP interact with the 512 Hz frame sequencer and the 2 MHz APU clock.

## What the references say

SameBoy (`ea667ad7`: `Core/timing.c:260–295`, `Core/apu.c:917`) clocks the frame sequencer on the falling edge of bit 12 (`0x1000`) in normal speed and bit 13 (`0x2000`) in double speed, leaves an explicit note questioning whether switching to double speed can itself trigger an event, stops the APU clock during STOP on DMG-family models, and keeps the APU clock running during STOP on CGB-family models while `DIV` stays frozen at zero. Pan Docs (`728441ad`: `src/Audio_details.md:62–76`, `src/Timer_Obscure_Behaviour.md:54–56`) confirms the bit 4 / bit 5 of visible `DIV` tap and DIV-write spurious steps, without detailing speed-switch-only transitions. mGBA (`568c431e`: `src/gb/timer.c:34–38, 85–87`) clocks the frame sequencer from `DIV` bit transitions in both speeds. Gambatte (`c29be25d`: `libgambatte/src/sound.cpp:54–62, 102–112`) and ares (`f14ca405`: `ares/gb/apu/apu.cpp:36–53`) run an independent 512 Hz counter rather than deriving frame-sequencer steps from `DIV` writes.

## How it could be settled

A hardware test ROM running on DMG-B, MGB, CGB-0/C/E, and AGB that toggles speed with varied `DIV` phases and enters/exits STOP while sampling `NR52`, `PCM12`/`PCM34`, and length expiry cycles.

## Current implementation choice

SameBoy's model: host board drives explicit rising and falling DIV-APU edges from bit 12 (normal speed) or bit 13 (double speed) of the 16-bit system counter; STOP resets `DIV` (firing a falling edge if the tapped bit was high) and gates the 2 MHz APU clock on pre-CGB models while keeping it running on CGB and AGB. No extra edge is emitted solely from changing speed.
