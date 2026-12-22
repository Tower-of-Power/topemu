---
system: gb
component: "CH4 noise LFSR"
question: "What are the exact DMG feedback-latch edges, CH4 trigger alignment delays (including the $0055 seed case), and NR43 mid-flight clock-shift write glitches across DMG, CGB-0..E and AGB?"
impact: low
impact_note: "cycle-exact CH4 alignment and NR43 transition tests"
filed_from: "[Game Boy APU spec and M-GB × M-GBA cross-plan contract](../../crates/top-gb-apu/src/lib.rs) (issues #759 and #462) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2034 — CH4 noise LFSR DMG feedback latch, trigger alignment, and NR43 write glitches

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy APU specification (`crates/top-gb-apu/src/lib.rs`), R-APU #759, M-GB epic #742

## Question

What are the exact hardware mechanisms for the DMG feedback latch (`JOTO`), the CH4 trigger alignment delays (including the unexplained `$0055` LFSR seed on divisor 0 at alignment 3 and double-speed restarts on CGB-0..C), and the revision- and instance-specific LFSR corruptions caused by mid-playback `NR43` writes across DMG, CGB-0..E, and AGB?

## Why it matters

`SameSuite` noise tests (`channel_4_align`, `channel_4_delay`, `channel_4_freq_change`, `channel_4_frequency_alignment`, `channel_4_lfsr_restart`, `channel_4_lfsr_restart_fast`) exercise CH4 counter alignment and `NR43` clock-shift transitions directly via `PCM34`.

## What the references say

SameBoy (`ea667ad7`: `Core/apu.c:881–889, 1059–1069, 1218–1718, 2080–2159`) models: (1) a falling-edge feedback latch on DMG (measured on one DMG, assumed shared across pre-CGB); (2) alignment-dependent initial counter delays and a 6-tick DMG delayed start; (3) an empirical `$0055` LFSR seed on active divisor-0 retrigger at `alignment & 3 == 3` with an explicit note that its origin is unknown; and (4) extensive per-revision `NR43` clock-shift glitch tables for CGB-0..C (via `$FF` intermediate writes), CGB-D, CGB-E, and a rough AGB approximation, explicitly noting non-determinism and unit-to-unit variation. Gambatte (`c29be25d`: `libgambatte/src/sound/channel4.cpp:20–103`), mGBA (`568c431e`: `src/gb/audio.c:649–707`), and ares (`f14ca405`: `ares/gb/apu/noise.cpp:1–52`) model the nominal 15-/7-bit LFSR and divisor formula without `NR43` transition glitches or the DMG falling-edge latch.

## How it could be settled

Die-level gate extraction of the CH4 clock multiplexer and LFSR shift cells on DMG and CGB-D/E, combined with multi-unit verification on CGB-0..E and AGB.

## Current implementation choice

Nominal LFSR stepping and shift-14/15 freeze are `consensus`; SameBoy's DMG feedback latch, trigger alignment rules, and deterministic `NR43` glitch tables are adopted as the `single-source (SameBoy)` contract for M-GB.
