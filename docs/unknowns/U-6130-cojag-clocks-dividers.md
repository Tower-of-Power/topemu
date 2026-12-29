---
system: arcade
component: "CoJag clock dividers"
question: "What exact divisors derive the R3041 CPU clock, TOM/JERRY PCLK, and TOM VCLK from the board oscillators?"
impact: medium
impact_note: "timer rates, audio pitch, and raster sync"
filed_from: "[Atari CoJag hardware research](../research/cojag/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6130 — Exact oscillator dividers for R3041, TOM/JERRY PCLK, and TOM VCLK

## Question

What exact clock divisors connect the 40 MHz (`A055451`), 50 MHz (`A053448`), 52 MHz, and 14.318181 MHz oscillators to the IDT 79R3041 core, MC68EC020 core, TOM/JERRY `PCLK`, and TOM `VCLK` pins?

## Why it matters

CoJag separates `PCLK` (GPU, DSP, PIT, JPIT, I²S `SCLK`) from `VCLK` (raster counters, `VI`, and lightgun H/V cadence) and from the host CPU clock. A factor-of-two error in R3041 or `VCLK` changes field timing, audio-to-video drift, and lightgun horizontal counts.

## What the references say

M1 48–50, 141–145, 217, 248–251, 1656–1673 and M2 30 list 52 MHz (divided by 2 → 26 MHz for TOM/JERRY), 50 MHz / 2 → 25 MHz for `MC68EC020FG25`, 40 MHz / 2 → 20 MHz for `IDT 79R3041-20J` (explicitly noting the divider is unverified and inferred from the 20 MHz speed grade), and 14.318181 MHz (`COJAG_PIXEL_CLOCK`, passed as `/ 2` to MAME's screen init while `m_pixel_clock` stores the full 14.318181 MHz for `tom_regs_w`). See [source key](../research/cojag/README.md#9-references); M1–M3 are `single-source (MAME)`.

## How it could be settled

Probe `PCLK`, `VCLK`, `CLK` on `79R3041`/`MC68EC020`, and `HSYNC`/`VSYNC` on both `A053538`+`A053448` and `A055451` boards with a frequency counter or logic analyzer, or inspect the TM-405 Chapter 5 clock schematic.

## Current implementation choice

No driver yet. Plan proposes `ClockRatio::new(81_900_000_000, 1)` with nominal 26 MHz `PCLK`, 25 MHz 68EC020, 20 MHz R3041, and `315/22 MHz` (or half-rate `315/44 MHz`) `VCLK` until measured.
