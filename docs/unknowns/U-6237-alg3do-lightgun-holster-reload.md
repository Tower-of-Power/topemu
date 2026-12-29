---
system: arcade
component: "ALG 3DO arcade light gun holster and timing"
question: "What 20-bit counter and LinePulseCount values do ALG arcade light guns report during off-screen reload, holster switch press, and CRT flashes?"
impact: medium
impact_note: "affects reload reliability and aim calibration on arcade monitors"
filed_from: "[ALG 3DO arcade research](../research/tdo-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6237 — ALG 3DO arcade light gun holster/reload values and CRT flash timing

## Question

Compared to the retail orange `GameGun` (tracked in [`U-1072`](U-1072-tdo-lightgun-timer-and-optics.md)), what exact 20-bit `counter` and 5-bit `LinePulseCount` values do ALG's commercial arcade light guns emit over PBUS on (a) off-screen shots, (b) holster switch activation, and (c) on-screen CRT flashes? Do arcade guns share the ~20 MHz oscillator and SDK NTSC constants (`XSCANTIME=1030`, `YSCANTIME=12707`, `TIMEOFFSET=-12835`)?

## Why it matters

Titles that test `counter == 0` versus `LinePulseCount == 0` behave differently between retail reload and arcade holster synthesis, and an oscillator/offset difference shifts arcade calibration points.

## What the references say

- **Opera libretro** (`crates/top-machine-tdo/src/pbus.rs:624-631`, `single-source (Opera)`) — forces `counter = 0, LinePulseCount = 0, trigger = 1` for retail reload, but reports `counter = 12835, LinePulseCount = 0` for arcade holster.
- **MAME `src/mame/misc/3do.cpp`** (`crates/top-machine-tdo/src/pbus.rs:632-635`, `single-source (MAME)`) — uses empirical offset `4947`, `1271` ticks/line, and `line_trigger = 1` cleared outside `5970..308716`.
- **Portfolio SDK** (`crates/top-machine-tdo/src/pbus.rs:607-615`, `official (vendor source)`) — specifies NTSC `1030 / 12707 / -12835` and `LinePulseCount == 0` for no hit, without documenting ALG arcade gun PCB variants.

## How it could be settled

Log raw 5-byte PBUS packets from an authentic ALG arcade gun wired through a Coyote board while aiming at calibration targets, shooting off-screen, and resting the gun in the holster switch.

## Current implementation choice

No arcade driver yet. Existing `top-tdo/src/pbus_chain/gun.rs:58-76` uses SDK NTSC/PAL constants and emits `optical = 0` when `hit` is `None`.
