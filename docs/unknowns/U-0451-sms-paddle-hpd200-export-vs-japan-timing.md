---
system: sms
component: "Paddle"
question: "What nibble clock and duty cycle does the Japanese HPD-200 generate?"
impact: medium
impact_note: paddle polling
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0451 — Sega Paddle Control clock and export polling

Filed 2026-12-07 for the `SMS/GG system spec` (`crates/top-core/src/sms/mod.rs`).

## Question

What nibble clock and duty cycle does the Japanese HPD-200 generate? Was the TH-strobed export protocol implemented on a physical retail or prototype paddle?

## Why it matters

Games can miss half of a paddle value when they sample TR at the wrong interval.

## What the references say

The [Paddle description](https://www.smspower.org/Development/Paddle) gives a free-running Japanese TR clock and a hypothetical export device (single-source). ares alternates nibbles at 18,000 transitions/s. GPGX cites about 62.5 µs and uses port reads to advance Japanese state. MAME models about 35,800 transitions/s and describes the physical pin 7 as disconnected. `ref: ares@99a40a4:ares/ms/controller/paddle/paddle.cpp:7-40`, `ref: Genesis-Plus-GX@2499cd3:core/input_hw/paddle.c:54-98`, `ref: mame@14a711c:src/devices/bus/sms_ctrl/paddle.cpp:14-33,88-94` (single-source each).

## How it could be settled

Scope TR, TH and data on an identified HPD-200. Measure the interval between edges as well as a full cycle.

## Current implementation choice

For the Japanese peripheral provisionally select 18,000 nibble transitions per second. TR low indicates low nibble, high indicates high nibble, TL is active-low fire. Keep the hypothetical export interface separate.

Libretro exposes the paddle position as left analog X and fire as the analog
button index with the RetroPad B ID. The core also accepts digital RetroPad B
from frontends that expose it. [Libretro input device definitions](https://raw.githubusercontent.com/libretro/RetroArch/master/libretro-common/include/libretro.h)
