---
system: arcade
component: "NSS CN4/CN5 and sound module gating"
question: "How are NSS CN4/CN5 wired, and how do Z80 $01.W bits 5, 1 and 0 gate the S-SMP, S-DSP and DAC?"
impact: medium
impact_note: "MAME attributes NSS continue bugs and imperfect sound to S-SMP/S-DSP halt and reset wiring."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6194 — NSS CN4/CN5 and sound module gating

## Question

What signals are carried on `CN4` (8-pin) and `CN5` (7-pin, 5-bit input on
Z80 `port $02.R[7:3]`), and exactly how do Z80 `port $01.W` bits 5 (mute),
1 (`HALT`/pause) and 0 (`RESET`) affect the `SHVC-SOUND` module (`S-SMP`,
`S-DSP`, `NEC µPD6376`, `AN5836`)?

## Why it matters

MAME `nss.cpp` explicitly lists sound-CPU halt/reset lines and game continue
behaviour as unresolved `TODO`s, and notes the board resets when entering
attract mode without the sound module plugged into `CN6`.

## What the references say

- `single-source` (MAME `nss.cpp:10–13,128–130,570–578`): drives `HALT` and
  `RESET` on both `5A22` and `S-SMP`, calls `m_s_dsp->reset()` when bit 0 is
  low, and sets DSP volume to `0.0` when bit 5 is high. Notes continue
  behaviour may break from wrong sound CPU halt/reset wiring.
- `single-source` (`fullsnes.htm:23069–23073,23154`): reports `$01.W` bit 5
  mutes audio for demo mode, `$01.W` bit 4 routes P2 controls to `CN4` (when 0)
  vs normal joypad 2 (when 1), and `$02.R[7:3]` reads 5 external bits from
  `CN5` (normally unconnected, pulled high reading 0 after inverter).

## How it could be settled

Trace `CN6` pin lines from `IC39` (`$01.W`) to the sound module reset/mute pins
and `AN5836` mute pin, and test mid-game pause/continue and demo mute on real
hardware.

## Current implementation choice

No NSS driver yet. Gate audio output at the `AN5836`/post-DAC stage for
`$01.W.5` (keeping the S-SMP/S-DSP running) and pause/reset only the lines
confirmed by schematics or hardware testing.
