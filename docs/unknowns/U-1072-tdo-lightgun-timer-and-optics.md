---
system: tdo
component: "Light Gun (`0x4D` GameGun / ALG)"
question: "What are the real GameGun oscillator frequency, `PBCLK` reset edge, CRT luminance threshold, `LinePulseCount` falloff, PAL counter constants, and off-screen counter semantics? (Compare U-0014.)"
impact: medium
impact_note: "governs aiming accuracy, PAL light-gun support, and reload detection"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1072 — 3DO Light Gun oscillator rate, `PBCLK` reset edge, luminance threshold, and PAL constants

- System — `tdo`
- Component — Light Gun (`0x4D` GameGun / ALG)
- Impact — **medium** — governs aiming accuracy, PAL light-gun support, and off-screen reload detection
- Source keys and contract — 3DO Control Port / PBUS specification (`crates/top-machine-tdo/src/pbus.rs`), S-3DO-IO #448, M-3DO epic #422; compare Mega Drive [`U-0014`](U-0014-md-light-gun-latch-timing.md)

## Question

On a real American Laser Games GameGun (retail and arcade PCB revisions), what is the exact internal oscillator frequency and tolerance driving the 20-bit scan counter, which `PBCLK` edge resets the counter, what CRT luminance/color threshold triggers photodiode hits, how does the 5-bit `LinePulseCount` vary with brightness and aim distance, do PAL consoles match the SDK PAL constants (`XSCANTIME=1051`, `YSCANTIME=12796`, `TIMEOFFSET=-58995`), and do retail vs arcade guns differ in off-screen `counter` reporting (`0` vs stale/non-zero)?

## Why it matters

Unlike Mega Drive light guns ([`U-0014`](U-0014-md-light-gun-latch-timing.md)), which drive a `/HL` pulse into the VDP to latch console H/V counters, the 3DO gun runs an autonomous 20-bit timer inside the peripheral and shifts `(counter, LinePulseCount)` back over PBUS. Wrong constants break PAL light-gun aiming, and wrong reload/off-screen semantics cause titles that test `counter == 0` instead of `LinePulseCount == 0` to misclassify shots.

## What the references say

- **Portfolio OS / 3DO SDK** (`bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/input/includes/event.h:205-225`, `src/input/LightGunRom.c:130-137`, `src/examples/EventBroker/LightGun/lightgun.c:30-75,180-240`, `official (vendor source)`) — defines the 20-bit counter + 5-bit `LinePulseCount` (0 = no hit), gives NTSC (`1030 / 12707 / -12835 / 320`) and PAL (`1051 / 12796 / -58995 / 388`) defaults implying a ~20 MHz gun timer, and notes ~+/-3 pixel real-sensor jitter and splitter-induced `TIMEOFFSET` shift.
- **Opera libretro** (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_pbus.c:115-136,230-303`, `single-source (Opera)`) — uses NTSC constants unconditionally (even on PAL), reports `LinePulseCount = 0x1F` on screen, forces `counter = 0, hit_count = 0, trigger = 1` on retail reload, and reports `counter = 12835, hit_count = 0` on arcade holster.
- **MAME** (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do.cpp:275-303`, `single-source (MAME)`) — uses base offset `4947`, `1271` ticks/line, and `line_trigger = 1` (clearing outside `5970..308716`).

## How it could be settled

Run a self-displaying calibration disc on NTSC and PAL consoles with an original GameGun aimed at a CRT (or calibrated LED optical stimulus triggered from HSync/VSync), logging raw 5-byte PBUS packets across swept brightness levels, colors (white vs SDK blue CLUT flash vs black), and with/without a Control Port splitter. Blocked until real 3DO hardware and a GameGun are available (D13).

## Current implementation choice

Follow Opera (`crates/top-machine-tdo/src/pbus.rs` §6) for NTSC synthesis and `counter = 0, LinePulseCount = 0` retail off-screen reload, while supporting the SDK PAL constants when a PAL video profile is active.
