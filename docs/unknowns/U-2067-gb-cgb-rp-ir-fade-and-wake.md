---
system: gb
component: "CGB IR (`RP`)"
question: "What are the exact CGB-0..E `RP` (`$FF56`) warm-up delay, continuous-signal fade curve, `$00 -> $C0` ambient/bright wake glitch, self-reflection and CGB-E bit 4 readback?"
impact: medium
impact_note: "CGB IR games bit-bang tight pulse widths and homebrew probes read `RP`"
filed_from: "[Game Boy link, pair, IR and printer spec](../../crates/top-core/src/gb/pair.rs) (issue #769) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2067 — CGB RP ($FF56) signal fade, read-enable wake glitch and CGB-E bit 4

- System — `gb`
- Impact — medium
- Source keys and contract — Game Boy link, pair, IR and printer specification (`crates/top-core/src/gb/pair.rs`), R-LINK #769, M-GB epic #742

## Question

On real CGB-0 through CGB-E hardware, what are the exact warm-up settling time after writing `$C0` to `RP` (`$FF56`), the continuous-signal fade time as a function of pulse duration and distance, the mechanism behind the `$00 -> $C0` ambient/bright-light false-trigger quirk, whether local LED self-reflection occurs on every CGB shell/revision, and why `RP` bit 4 reads `0` on `CGB-E` while reading `1` on earlier CGB revisions?

## Why it matters

CGB infrared games (Pokémon Gold/Silver/Crystal Mystery Gift, Pokémon TCG Card Pop, Super Mario Bros. Deluxe, Pokémon Pinball, Bomberman Max) bit-bang tight microsecond pulse widths against `RP`; homebrew light-level probes also rely on the `$00 -> $C0` behaviour, and hardware-revision probes inspect unused register bits.

## What the references say

SameBoy models deterministic warm-up (`32,000` 8-MHz cycles), continuous-signal fade (`23,000` 8-MHz cycles, max `48,048`), a `2,048`-cycle noise band derived from divider and display counters, local LED self-reflection (`Core/timing.c:127–194`), bit 4 reading `0` only on `CGB-E`, and bit 1 fixed at `1` on AGB/GBP (`Core/memory.c:721–731`). Pan Docs reports ~3 ms continuous-signal fade at 3–3.5 inches, shorter fade when shells physically touch, a multi-hundred-cycle settling delay after writing `$C0`, and the `$00 -> $C0` ambient/bright-light table (`src/IR.md:41–63`). Gambatte models an ideal zero-fade optical beam with a fixed 128-tick bus latency and returns `(written | $3E)` without CGB-E/AGB differences (`libgambatte/src/gambatte-memory.cpp:680–689,1174–1183`; `libgambatte/libretro/link_infrared.cpp:25–30`). mGBA leaves `RP` unimplemented (`src/gb/io.c:65`) and ares returns a constant `$02` (`ares/gb/cpu/io.cpp:104–108`). Single-source (SameBoy) for the numeric model and CGB-E bit 4.

## How it could be settled

A hardware test ROM run on CGB-0, CGB-A..D, CGB-E and AGB that reads `RP` across all written bit patterns, measures `RP.1` latency after `$00 -> $C0` under controlled dark/ambient/bright illumination, sweeps continuous IR pulse widths with an external calibrated 940 nm emitter, and checks local self-reflection with the top window covered vs uncovered.

## Current implementation choice

SameBoy's deterministic warm-up (`64,000` ticks), fade (`46,000` ticks, max `96,096` ticks), noise band (`4,096` ticks), self-reflection, CGB-E bit 4 and AGB absence per `crates/top-core/src/gb/pair.rs` §7, with deterministic dark ambient by default.
