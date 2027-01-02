---
system: a7800
component: "XG-1 sensor latency, aperture and threshold"
question: "What are the XG-1 sensor's delay from pixel emission, the size and shape of its sensitive area, the luminance it needs, its pulse length, and the same values in 2600 mode?"
impact: high
filed_from: "[Atari 7800 I/O specification](../../crates/top-a7800/src/io.rs) (S-A78-IO #588) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1843 — XG-1 sensor latency, aperture and threshold

- System — `a7800`
- Impact — high
- Source keys and contract — Atari 7800 I/O specification (`crates/top-a7800/src/io.rs`, issue #588), M-A78 epic #535

## Question

What are the XG-1 sensor's delay from pixel emission, the size and shape of its sensitive area, the luminance it needs, its pulse length, and the same values in 2600 mode?

## Why it matters

All five 7800 gun games and Sentinel on the 2600 derive the hit position from the first INPT read that sees light.

## What the references say

A7800: a radius-8 disc (pixels and lines) around the aim point, 28 pixels later than its own emission time, no picture test. js7800: from the aim line for 4 lines, to the end of each line, about 26 pixels late, no picture test. ProSystem and js7800 add per-title, per-region crosshair offsets. No reference models luminance.

## What the games say

The five 7800 games share one polling routine, and each subtracts its own constants from the result. U-6600 has the constants and the measured offsets. They differ by up to 15 lines between games that show the same white screen, so the games do not determine the window or the delay.

## How it could be settled

Photodiode or XG-1 capture on a real console against test patterns of known position and brightness; then run each title's calibration.

## Current implementation choice

Disc of radius 8, latency 56 MARIA clocks, lit for any colour byte other than `$00`, dark in blank; same in 2600 mode.

The 7800-mode board (`crates/top-a2600/src/gun.rs`, #685) also chooses:

- the pixel is judged against the aim in force when it is emitted;
- border dots left of the picture count, with negative columns; the dots after the last column are taken as the start of the next line and do not;
- "TIA picture selected" is read at the emitted dot, not latched per line;
- the sensor sees a line with display DMA off. MARIA shows on each line what it built during the line before, so the first line after DMA goes off can still show graphics, and the lines after it show the background colour. `CTRL` bit 3 can make the borders black. All five gun games draw the white screen of a shot with `CTRL` = `$7F`.

In 2600 mode (#731), the sensor uses the selected TIA colour code with the same window and a delay of 28 colour clocks. The TIA blanking flags suppress light.
