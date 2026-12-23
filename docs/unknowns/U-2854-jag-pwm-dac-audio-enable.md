---
system: jag
component: "Jerry: audio output"
question: "Are the PWM DAC outputs connected on a retail board, and does `JOYSTICK` bit 8 clear mute the console?"
impact: low
impact_note: no known retail software depends on either
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2854 — PWM DACs and the joystick audio-enable bit

- System — `jaguar`
- Impact — low — no known retail software depends on either
- Source keys and contract — `crates/top-jerry/src/lib.rs`

## Question

Are the PWM DAC outputs connected on a retail board, and does `JOYSTICK` bit 8 clear mute the console?

## Why it matters

A mute would silence software that never sets the bit.

## What the references say

The Jerry hardware manuals do not list bit 8; both emulators mention it in notes and do not mute. Both ignore PWM DAC writes.

Atari's *Technical Reference Manual* V10, p. 4, does list the `JOYSTICK` bit: audio is mute after a
power-on reset until a program sets bit 8 (official). Both retail console ROMs set it before they enter a
cartridge on the normal path (observed in an emulator, [hand-over
specification](../specs/jag/cartridge-handoff.md)). What the PWM DACs do on a retail board stays open.

## How it could be settled

A console ROM that plays a tone with bit 8 in both states, and one that drives only the PWM DACs.

## Current implementation choice

No mute; PWM writes are silent.
