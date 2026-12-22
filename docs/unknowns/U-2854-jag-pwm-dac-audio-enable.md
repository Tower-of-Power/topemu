---
system: jaguar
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

Neither manual lists bit 8; both emulators mention it in notes and do not mute. Both ignore PWM DAC writes.

## How it could be settled

A console ROM that plays a tone with bit 8 in both states, and one that drives only the PWM DACs.

## Current implementation choice

No mute; PWM writes are silent.
