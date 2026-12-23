---
system: tdo
component: "CLIO audio output clock"
question: "Which clock feeds CLIO's `AUDOUT` divider on retail boards, and what exactly does `BITCLKR` divide?"
impact: low
impact_note: "the retail boot word is settled by software; only other words are affected"
filed_from: "[CLIO](../../crates/top-clio/src/lib.rs) specification (issue #2150) on 2026-12-23"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1058 — 3DO `AUDOUT` input clock and `BITCLKR`

## Question

Is CLIO's audio input clock 33.8688 MHz on retail boards, or is it 16.9344 MHz with a `BITCLKR` that divides by less than the specification says?

## Why it matters

Both readings give 44,100 Hz for the retail boot word `0xC005_0F0F`. They could differ for any other word. The known one is `0xC002_0F0F`, which the audio folio writes only when it is started with a clock option, and which a ROM diagnostic also writes.

## What the references say

- The Opera hardware specification (§3.13.1 p. 73–74, `official`) divides the input clock by `(BITCLKR + 1) * 2`. With `0xC005_0F0F` that is 768 clocks per stereo frame, so 44,100 Hz needs 33.8688 MHz.
- The FZ-1 Technical Guide (§3-1-8 p. 3-5, `official`) gives a 16.9344 MHz audio crystal, which is 384 clocks per frame.
- The FZ-1 US system ROM (SHA-1 `34bf189111295f74d7b7dfc1f304d98b8d36325a`) writes `0xC005_0F0F` at reset. Its audio folio sets 44,100 frames per second and a 565-tick DSPP budget whichever word is used, and changes no other register together with `0xC002_0F0F`.
- A parts list for the GoldStar 3DO also names a 16.9344 MHz oscillator (MAME `src/mame/misc/3do.cpp:118-134`, `consensus`).
- Opera and MAME store `AUDOUT` and never use it. Opera runs the DSP and MAME runs its DAC timer at a fixed 44,100 Hz (`libopera/opera_clio.c:802,877`, `libopera/opera_clock.c:13`, MAME `src/mame/misc/3do_clio.cpp:289-297,922-928`), so neither settles the divider.

## Hypothesis (`low`, inferred)

The folio's clock option describes a board whose audio input clock is half the retail one. With the specification's `8 * (BITCLKR + 1) * (WRDREL + 1)`, `0xC002_0F0F` is 384 clocks of 16.9344 MHz and `0xC005_0F0F` is 768 clocks of 33.8688 MHz. Both are 44,100 Hz, which explains why the folio keeps one rate whichever word it writes. Retail boards would then have a 33.8688 MHz input, the model's divider would be exact, and `0xC002_0F0F` on a retail board would run at double rate.

## How it could be settled

A schematic or service manual that gives the clock at CLIO's audio input would settle it. So would a hardware capture: measure the clock at CLIO's audio input pin and `AUDBCK` on an FZ-1 and an FZ-10. Then write `0xC002_0F0F` and measure `AUDWS`.

## Current implementation choice

One frame lasts `4 * (BITCLKR + 1) * (WRDREL + 1)` periods of 16.9344 MHz, which is the specification's divider on a 33.8688 MHz input. `0xC002_0F0F` therefore runs at 88,200 Hz.
