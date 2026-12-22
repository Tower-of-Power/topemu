---
system: gb
component: "Game Boy Printer (`MGB-007`)"
question: "What are the physical `MGB-007` print duration formula, margin-unit pixel scale and thermal exposure reflectance curve across `$00..$7F`?"
impact: low
impact_note: "Printer busy polling timeouts and presentation-layer thermal rendering"
filed_from: "[Game Boy link, pair, IR and printer spec](../../crates/top-core/src/gb/pair.rs) (issue #769) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2070 — Game Boy Printer physical print duration, margin feed scale and thermal exposure curve

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy link, pair, IR and printer specification (`crates/top-core/src/gb/pair.rs`), R-LINK #769, M-GB epic #742

## Question

On real `MGB-007` hardware, how long does printing actually take as a function of image height, sheet count, top/bottom margins and exposure value, how many pixel rows (or millimetres) does one margin nibble unit (`0..=15`) advance the paper, and what is the measured thermal-paper reflectance curve across exposure values `$00..$7F` and 2-bit shade levels `0..=3`?

## Why it matters

Titles poll `INQUIRY` (`$0F`) waiting for status `$06 -> $04` with a software timeout; presentation-layer strip rendering and continuous multi-band stitching also need a well-founded margin scale and exposure curve.

## What the references say

SameBoy approximates print duration as a flat `1.0 s` per 8-pixel tile row (`max(1, height_px × 2,048)` ticks at `16,384 Hz`, `Core/printer.c:25`, `Core/timing.c:216–234`), independent of sheets, margins or exposure, and maps shades `0..=3` to `$FF, $AA, $55, $00` (`Core/printer.c:30–33`). mGBA completes printing only when the host frontend calls a completion hook (`src/gb/sio/printer.c:175–237`). Pan Docs states that official documentation quotes −25% darkness at exposure `$00` and +25% at `$7F` (`$40` default), without a measured timing formula or margin-to-pixel conversion (`src/Gameboy_Printer.md:56–60`). Single-source (SameBoy) for print duration; presentation-only for reflectance and margin pixels.

## How it could be settled

Time `PRINT` → `$06` → `$04` transitions on a real `MGB-007` across heights (0, 16, 64, 144 px), sheet counts (0, 1, 2), margin nibbles (`$00`, `$13`, `$FF`) and exposures (`$00`, `$40`, `$7F`), and measure printed strips with a calibrated scanner/densitometer.

## Current implementation choice

SameBoy's `max(1,024, height_px × 2,097,152)` `2^24 Hz` tick duration (1.0 s per 8-pixel row) in `top-core` and canonical 2-bit shade + integer metadata staged to presentation for exposure mapping and margin feed per `crates/top-core/src/gb/pair.rs` §9.4 and §10.
