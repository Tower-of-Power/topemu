---
system: gba
component: "Native AGB PSG"
question: "In native GBA mode, how do dual-bank Wave RAM start/wrap order, mid-playback bank switches, envelope re-enable, zombie mode, and SOUNDBIAS PWM quantization behave on AGB/AGS silicon?"
impact: medium
impact_note: "settled against NanoBoyAdvance when M-GBA extends `Variant::AgbNative` in #495"
filed_from: "[Game Boy APU spec and M-GB × M-GBA cross-plan contract](../../crates/top-gb-apu/src/lib.rs) (issues #759 and #462) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2038 — Native AGB PSG divergences (wave RAM banking, envelope re-enable, SOUNDBIAS quantization)

- System — `gba`
- Impact — medium
- Source keys and contract — Game Boy APU specification & M-GB × M-GBA cross-plan contract (`crates/top-gb-apu/src/lib.rs`), R-APU #759, #462

## Question

In native GBA mode (`Variant::AgbNative`), what is the exact starting bank and wrap order in 64-sample dual-bank Wave RAM mode (`SOUND3CNT_L` bit 5 = 1), what happens when software writes `SOUND3CNT_L` bank/dimension bits mid-playback, how do `NRx2` live writes / dead-envelope re-enable behave compared to CGB, and how does `SOUNDBIAS` clamp and quantize the summed PSG + Direct Sound stream to 9/8/7/6-bit PWM?

## Why it matters

M-GB creates `crates/top-gb-apu` with the shared `AgbNative` interface hooks agreed in #462, and M-GBA (`C-SOUND` #495) implements the native AGB variant in place. Settling these divergences against NanoBoyAdvance (M-GBA's reference authority) and GBA hardware tests ensures `top-gb-apu` does not need a breaking API change when M-GBA lands.

## What the references say

mGBA (`568c431e`: `src/gb/audio.c:616–640, 914–975`, `src/gba/audio.c:155–175, 236–260, 323–365`) models dual-bank Wave RAM by rotating all eight 32-bit words across both banks when `size = 1`, checks `style == GB_AUDIO_GBA` to reload `envelope.nextStep` when reviving a dead envelope (marking exact conditions TODO), and clamps `sample + bias` to `[0, 0x3FF]` without bit-truncating the low PWM bits in `_applyBias`. ares (`f14ca405`: `ares/gba/apu/wave.cpp:1–70`, `ares/gba/apu/apu.cpp:45–79`, `ares/gba/apu/square1.cpp:35–75`) starts dual-bank playback at bank 0 (`patternbank = mode ? 0 : bank`) and toggles bank on 32-sample wrap, omits envelope zombie mode, and masks the clamped 11-bit signed output by `~0`/`~1`/`~3`/`~7` for PWM resolutions `0..3`. Both agree on `SOUND3CNT_L` bits 6..5, `SOUND3CNT_H` bit 15 force-75% volume, CPU access to the non-selected bank (bank 1 when `SOUNDCNT_X.7 == 0`), `SOUNDCNT_H` 25%/50%/100% PSG scaling, and zero readback of unused GBA register bits. NanoBoyAdvance was not present in the M-GB pinned research mirrors and will settle these points under M-GBA #495.

## How it could be settled

Inspecting NanoBoyAdvance (M-GBA's designated reference authority) and running GBA sound test ROMs (such as `gba-tests/sound` and `ags_aging` / `mGBA` suite) on AGB/AGS hardware during M-GBA `C-SOUND` (#495).

## Current implementation choice

`crates/top-gb-apu` reserves `Variant::AgbNative` and the 32-byte banked Wave RAM / 75% CH3 / zero-mask readback interface hooks per #462; M-GBA fills in and pins the NanoBoyAdvance-settled `AgbNative` internals in place under #495 (using M-GBA's `U-2645..U-2654` block if any silicon questions remain).
