---
system: nes
component: "Early 2A03 / Dendy clones"
question: "What exact audio differences exist on revisionless RP2A03, RP2A03E, and Dendy UA6527P/UM6561 duty-swapped or ÷16 clone dies?"
impact: low
impact_note: "optional early-Famicom and famiclone revision profiles"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1135 — Early revisionless RP2A03 and Dendy / famiclone UA6527P audio variants

- System — `nes`
- Impact — low
- Source keys and contract — Ricoh 2A03 APU specification (`crates/top-apu/src/lib.rs`), S-NES-APU #504, M-NES epic #353

## Question

Beyond absent short-mode noise and the `$400E` period `$F` difference (`2046` vs `4068`), are there any other APU table or state-machine differences on revisionless `RP2A03` and `RP2A03E`, and which exact Dendy / famiclone `UA6527P` and `UM6561` mask revisions exhibit swapped pulse duty bits (`$4000/$4004` bits 7 and 6) or a ÷16 rather than ÷15 CPU clock divider?

## Why it matters

Accurate revision profiles for early 1983 Famicoms, arcade Vs. boards, and Russian/Eastern European Dendy clones require knowing which audio differences belong to stock silicon profiles versus optional clone-erratum variants.

## What the references say

Hardware surveys on NESdev report that revisionless `RP2A03` lacks noise mode 1 (bit 7 of `$400E` ignored) and uses a shorter `$400E` index `$F` noise period (`2046` CPU cycles instead of `4068`), while `RP2A03E` already supports noise mode 1 and standard NTSC tables. Mesen2 (`b9fa69dd`: `Core/NES/APU/NesApu.cpp:271-279`, `NoiseChannel.h:41`, `SquareChannel.h:150-152`, `NesCpu.cpp:563-566`) uses NTSC APU tables for Dendy with a ÷15 CPU divider (`26.6017125 MHz / 15 ≈ 1,773,448 Hz`), and exposes `DisableNoiseModeFlag` and `SwapDutyCycles` as optional configuration switches. ares (`f14ca405`: `ares/fc/system/system.cpp:69-74`, `ares/fc/apu/apu.hpp:180`) likewise pairs Dendy's ÷15 CPU divider with NTSC APU tables (`!Region::PAL()`) and does not swap pulse duty cycles by default. NESdev hardware documentation notes that many early `UA6527P` and `UM6561` clone chips swap pulse duty bits 7 and 6 (`25%` ↔ `50%`) and that older `UA6527P` variants used a ÷16 divider.

## How it could be settled

Audio and register-probe captures from verified revisionless `RP2A03`, `RP2A03E`, and dated `UA6527P` / `UM6561` specimens testing all 16 noise periods, mode 1, all 16 DMC rates, frame-counter lengths, and all four pulse duty waveforms.

## Current implementation choice

Standard `NTSC` (`RP2A03G`/`H`), `PAL` (`RP2A07`), and `Dendy` (`UA6527P` ÷15) profiles support noise mode 1 and standard pulse duty order (with Dendy using NTSC APU period/frame-counter tables). Expose explicit chip-profile options for `Rp2a03Rev0` (noise mode 1 disabled; `$400E` index `$F` = `2046` optional/profiled) and `DendySwappedDuty` (bits `7:6` swapped on `$4000/$4004`).
