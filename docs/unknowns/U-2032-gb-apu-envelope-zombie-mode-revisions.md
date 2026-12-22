---
system: gb
component: "Volume envelope"
question: "What exact volume counter and lock transitions occur on every live NRx2 \"zombie mode\" write on DMG, MGB, CGB-0..E and AGB, and which pre-CGB cases are non-deterministic?"
impact: medium
impact_note: "commercial and homebrew drivers using zombie mode for pop-free volume updates"
filed_from: "[Game Boy APU spec and M-GB × M-GBA cross-plan contract](../../crates/top-gb-apu/src/lib.rs) (issues #759 and #462) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2032 — Volume envelope "zombie mode" mutations across silicon revisions

- System — `gb`
- Impact — medium
- Source keys and contract — Game Boy APU specification (`crates/top-gb-apu/src/lib.rs`), R-APU #759, M-GB epic #742

## Question

What exact volume counter and envelope-lock transitions occur on every `NRx2` write while a channel is active (without disabling the DAC) on DMG-0/A/B/C, MGB, CGB-0 through CGB-E, and AGB, and which pre-CGB transitions are genuinely non-deterministic on silicon?

## Why it matters

Homebrew sound engines and a few commercial titles (notably *Prehistorik Man* and *Gauntlet II*) modify `NRx2` without retriggering the channel to alter volume smoothly without resetting wave phase or producing pops.

## What the references say

SameBoy (`ea667ad7`: `Core/apu.c:465–534`) models the envelope clock flip-flop (`clock`, `locked`, `should_lock`) and applies an inversion/step rule once on CGB-D/CGB-E/AGB and twice through an intermediate `$FF` state on DMG through CGB-C, noting that `$x0` writes on pre-CGB units are non-deterministic while `$x8` (period 0, increase) reliably increments volume by 1. Pan Docs (`728441ad`: `src/Audio_details.md:214–223`) documents the simplified CGB-02/CGB-04 formula (increment by 1 if old period 0 and active, else increment by 2 if old direction down, then negate mod 16 on direction change) and notes only `$08` is portable across units. Gambatte (`c29be25d`: `libgambatte/src/sound/envelope_unit.cpp:69–80`) implements that simplified formula for all models. mGBA (`568c431e`: `src/gb/audio.c:914–932`) uses a coarse DMG/CGB split and leaves a TODO to refine zombie mode. ares (`f14ca405`: `ares/gb/apu/io.cpp:200–205`) does not emulate zombie mode.

## How it could be settled

Exhaustive `(old_nrx2, new_nrx2, locked, clock_high)` test matrices run on multiple specimens of DMG-B, MGB, CGB-0..E, and AGB, reading `PCM12`/`PCM34` (CGB/AGB) or capturing analog step heights (DMG/MGB).

## Current implementation choice

SameBoy's envelope clock-latch and revision-split `NRx2` transition model (double transition via `$FF` for DMG/MGB/CGB-0..C, single transition for CGB-D/CGB-E/AGB) is adopted as the `single-source (SameBoy)` contract.
