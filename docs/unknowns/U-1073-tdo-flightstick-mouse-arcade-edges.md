---
system: tdo
component: "PBUS peripherals (Flightstick, Mouse, Arcade)"
question: "What are the Flightstick 10-bit calibration range and 24-bit output bits, Mouse 10-bit delta overflow/sign polarity vs Orbatak trackball, and retail 6-button/arcade stick IDs?"
impact: low
impact_note: edge cases in analog calibration, fast mouse motion, and rare controllers
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1073 — Analog Flightstick calibration/output, Mouse overflow/sign, and 6-button/arcade pad IDs

- System — `tdo`
- Component — PBUS peripherals (Flightstick, Mouse, Arcade Sticks)
- Impact — **low** — edge cases in analog range, high-speed mouse movement, and rare third-party controllers
- Source keys and contract — 3DO Control Port / PBUS specification (`crates/top-machine-tdo/src/pbus.rs`), S-3DO-IO #448, M-3DO epic #422

## Question

On real hardware: (1) what are the physical min/center/max 10-bit ADC readings and 24-bit outgoing command semantics (including `StickTurbulence` bit 0) of the CH Products Flightstick Pro (`0x01 0x7B 0x08`); (2) does the 3DO Mouse (`0x49`) saturate or wrap on signed 10-bit delta overflow (`-512..+511`), and are its X/Y signs inverted relative to the Orbatak arcade trackball; and (3) did any retail 6-button fighting pad or arcade stick ship with PBUS ID `0xA0` or `0xC0` instead of `0x80`?

## Why it matters

Affects analog deadzone/scaling in flight-sim titles (*Wing Commander III*, *Star Fighter*, *Shockwave 2*), cursor direction in mouse titles (*Myst*, *Policenauts*, *Lemmings*), and compatibility with fighting sticks.

## What the references say

- **Portfolio OS** (`bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/input/StickDriver.c:124-165`, `src/input/MouseDriver.c:135-160`, `src/input/includes/event.h:250-265,795-815`, `official (vendor source)`) — unpacks 10-bit unsigned X/Y/Z (`0..1023`) with `FUZZ_VAL = 1` for `0x01` sticks, unpacks signed 10-bit Y then X for `0x49` mice, and defines `0x80`/`0xA0`/`0xC0` pad classes.
- **Opera libretro** (`ad9d717a44076282f059830ddf52f716bbd844d2`, `libopera/opera_pbus.c:92-104,170-226`, `single-source (Opera)`) — maps signed 16-bit host axes linearly to `0..1023` with capability bits `0x02`, and masks mouse deltas to 10 bits without clamping.
- **MAME** (`043dda967f580d5d926124c2f866b9e5ce46f663`, `src/mame/misc/3do.cpp:261`, `single-source (MAME)`) — comments that the retail 3DO mouse maps trackball axes with reversed direction compared to *Orbatak*.

## How it could be settled

Capture raw PBUS packets from an authentic CH Products Flightstick Pro, Panasonic 3DO Mouse (`FZ-JM1`), Capcom 6-button pad, and Hori Fighting Stick 3DO on a real console. Blocked until real hardware peripherals are available (D13).

## Current implementation choice

Follow Opera (`crates/top-machine-tdo/src/pbus.rs` §§5, 7, 8): 10-bit unsigned `0..1023` (center `512`) with capability `0x02` for Flightstick, signed 10-bit clamped `-512..+511` Y-then-X deltas for Mouse, `0x80` for retail pads and fighting sticks, and `0xC0` for Orbatak arcade buttons.
