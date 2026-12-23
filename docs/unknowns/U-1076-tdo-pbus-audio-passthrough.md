---
system: tdo
component: "Control Port audio passthrough"
question: "What is the exact 2-bit `HC4066` audio switch truth table across pad revisions, multi-pad attenuation, and do any retail titles send audio channel commands?"
impact: low
impact_note: "headphone-jack channel routing only; no known gameplay dependency"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1076 — Control Port `HC4066` audio passthrough truth table and multi-pad attenuation

- System — `tdo`
- Component — Control Port audio passthrough
- Impact — **low** — headphone-jack channel routing only; no known gameplay dependency
- Source keys and contract — 3DO Control Port / PBUS specification (`crates/top-machine-tdo/src/pbus.rs`), S-3DO-IO #448, M-3DO epic #422

## Question

What is the exact 2-bit outgoing command truth table inside the Panasonic `KYO` pad gate array (`HC4066` switch matrix) across retail pad revisions (`FZ-JP1X`, `FZ-JP2X`, GoldStar, Sanyo), how much signal attenuation or crosstalk occurs across 8 chained controllers, and does any shipped 3DO title actively send `GENERIC_AUDIO_SetChannels` commands?

## Why it matters

Documents the hardware meaning of the standard Control Pad's 2 outgoing PBUS bits and confirms whether any title relies on per-controller headphone channel muting/routing.

## What the references say

- **Panasonic FZ-1 Technical Guide §3-2 (p. 3-6) and Main Schematic Sheet 2** (`official`) — shows `PBLA`/`PBRA` fed via 100 ohm series resistors (`R903`/`R904`) into an `HC4066` analog switch matrix driven by 2-bit shift-register outputs from the `KYO` gate array.
- **Portfolio OS** (`bee7b0c8e4287083c73cb5497b658880c9e7af8e`, `src/input/includes/event.h:725-728`, `src/input/ControlPadDriver.c:10-12,116,229`, `official (vendor source)`) — defines `00=Mute`, `01=RightToBoth`, `10=LeftToBoth`, `11=Stereo` (default), with a December 1994 revision note fixing a bug where the driver had read the wrong command byte and always muted audio.
- **Opera libretro (`ad9d717a44076282f059830ddf52f716bbd844d2`) and MAME (`043dda967f580d5d926124c2f866b9e5ce46f663`)** — neither models the Control Port headphone audio path or outgoing 2-bit audio commands.

## How it could be settled

Send all four 2-bit outgoing codes (`00`..`11`) to a retail `FZ-JP1X` and GoldStar pad while injecting distinct left/right sine tones and measuring the pad's 3.5 mm headphone jack output across 1..8 chained pads. Blocked until real 3DO hardware is available (D13).

## Current implementation choice

Latch the 2-bit outgoing audio channel value per pad for debugger inspection (#895); console main RCA/stereo audio output is unaffected.
