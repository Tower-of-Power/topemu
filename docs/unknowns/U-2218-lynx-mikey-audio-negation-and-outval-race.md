---
system: lynx
component: "Mikey audio DAC"
question: "In direct mode, what does `AUDnVOL = $80` (`-128`) negate to when LFSR `data_in = 0` (`$7F` saturated vs `$80` wrapped), and how do same-tick `AUDnOUTVAL` writes resolve?"
impact: low
impact_note: "Corner case at minimum signed volume `$80`"
filed_from: "[Atari Lynx Mikey spec](../../crates/top-mikey/src/lib.rs) (issue #380) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2218 — Audio volume -$80 negation in direct mode and live AUDnOUTVAL write races

- System — `lynx`
- Impact — low
- Source keys and contract — Atari Lynx Mikey specification (`crates/top-mikey/src/lib.rs`), S-LYNX-MIKEY #380, M-LYNX epic #370

## Question

In direct (non-integrate) audio mode, what value is written to `AUDnOUTVAL` when `AUDnVOL = $80` (`-128`) and the LFSR feedback bit `data_in` is `0` (negated volume: `+127` saturated, `-128` wrapped, or one's complement `$7F`), and what happens if the CPU writes `AUDnOUTVAL` on the same tick an audio timer borrows?

## Why it matters

`AUDnVOL` is an 8-bit two's-complement signed integer `[-128, +127]`. Negating `-128` overflows 8-bit signed arithmetic; emulators disagree on whether silicon clamps to `+127`, uses one's complement (`~vol`), or wraps to `-128`.

## What the references say

Gearlynx (`29d44b80`: `src/mikey_inline.h:1563–1586`) computes `int v = data_in ? (int)vol : -(int)vol; v = CLAMP(v, -128, 127);` in direct mode, so `vol = -128` with `data_in = 0` yields `+127` (`$7F`), and uses saturating `CLAMP(acc + delta, -128, 127)` in integrate mode. Holani (`7871f5cc`: `src/mikey/timers/audio_timer_registers.rs:144–153`) uses `saturating_add`/`saturating_sub` in integrate mode (where `0i8.saturating_sub(-128)` yields `+127`), and `-volume` in direct mode (which overflows in debug Rust or wraps to `-128` in release Rust). Felix (`f5a9cda3`: `libFelix/AudioChannel.cpp:113–129`) uses one's complement `~mVolume` when `parity == 1` (inverted polarity relative to Gearlynx, Holani, and MAME) and clamps integrate mode to `[-128, 127]`. MAME (`043dda96`: `src/devices/sound/lynx.cpp:259–268,313–314`) clamps integrate mode to `[-128, 127]` and assigns `-channel->reg.volume` (wrapping `-128` to `-128`) in direct mode. `lynx-tests` (`a920f011`: `audio/tests.s:86–395`) verifies `$7F`, `$FF`, `$1F`, and `$3F` volumes and clamping to `+$7F` / `-$80`, but does not explicitly probe direct-mode `AUDnVOL = $80`.

## How it could be settled

A short hardware probe on Lynx I and Lynx II setting `AUD0VOL = $80` in direct mode with `AUD0FEED = $01` and `AUD0SHIFT = $01` (forcing `data_in = 0`), clocking once via `AUD0MISC.1`, and reading back `AUD0OUTVAL`.

## Current implementation choice

Gearlynx's model: direct mode computes `data_in ? vol : -vol` in signed integer arithmetic and clamps to `[-128, +127]` (`vol = -128`, `data_in = 0` produces `$7F`); integrate mode accumulates `output ± vol` and clamps to `[-128, +127]`. Same-tick CPU writes follow the tie-case table (CPU write after synchronizing prior ticks).
