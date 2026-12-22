---
system: gb
component: "CH1 frequency sweep"
question: "What are the exact 1 MHz shift-add pipeline latencies, restart hold windows, and mid-calculation NR10 write corruptions across DMG, CGB-0..E and AGB?"
impact: low
impact_note: "cycle-exact sweep tests and mid-calculation NR10 rewrites"
filed_from: "[Game Boy APU spec and M-GB × M-GBA cross-plan contract](../../crates/top-gb-apu/src/lib.rs) (issues #759 and #462) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2031 — CH1 sweep 1 MHz shift-add pipeline and mid-calculation NR10 write glitches

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy APU specification (`crates/top-gb-apu/src/lib.rs`), R-APU #759, M-GB epic #742

## Question

What are the exact 1 MHz shift-add pipeline latencies, restart hold windows, and mid-calculation `NR10` write effects (pausing, re-reloading, zombie stepping, and CGB-0..C double-speed countdown corruption) across DMG, MGB, CGB revisions 0–E, and AGB?

## Why it matters

Normal sweep operation (overflow check, negate-to-positive disable, double calculation) is well established, but cycle-exact tests (`SameSuite` `channel_1_sweep`, `channel_1_sweep_restart`, `channel_1_sweep_restart_2`) and drivers that rewrite `NR10` immediately after triggering CH1 or on a 128 Hz sweep tick can hit the in-flight shift-add circuit.

## What the references say

SameBoy (`ea667ad7`: `Core/apu.c:648–695, 944–973, 1311–1378, 1825–1839, 1931–1957`, `Core/sm83_cpu.c:309–317`) models the iterative 1 MHz shift countdown, a reload-timer delay, a restart hold window that differs between DMG, CGB-D, and other CGB/AGB revisions, and an instance-specific corruption table for CGB-0 through CGB-C in double speed; it marks `DIV`-write alignment, CGB odd-mode behavior, and frequency-calculation impact on corrupted countdowns as unverified. Pan Docs (`728441ad`: `src/Audio_details.md:133–164`), Gambatte (`c29be25d`: `libgambatte/src/sound/channel1.cpp:32–87`), mGBA (`568c431e`: `src/gb/audio.c:976–1000`), and ares (`f14ca405`: `ares/gb/apu/square1.cpp:20–49`) all compute sweep updates instantaneously on trigger and 128 Hz ticks without a multi-cycle shift-add pipeline.

## How it could be settled

Cycle-stepped hardware captures writing `NR10` at every T-cycle offset after CH1 trigger and after 128 Hz sweep edges across DMG, CGB-0/A/B/C/D/E, and AGB, observing `NR52` bit 0 and `PCM12` output pitch.

## Current implementation choice

SameBoy's 1 MHz sweep calculation pipeline and revision-split `NR10` write handling are adopted as the `single-source (SameBoy)` contract for M-GB.
