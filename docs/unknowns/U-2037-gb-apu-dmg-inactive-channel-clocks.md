---
system: gb
component: "Inactive-channel clocks"
question: "Do all pre-CGB revisions keep CH1/CH2 frequency clocks running after length/sweep expiry and fetch the wave bus after pulsing CH3, and what drives AGB's CH3 length-expiry latch at countdown 9?"
impact: low
impact_note: "phase continuity after length expiry on DMG and CH3 residual buffer on AGB"
filed_from: "[Game Boy APU spec and M-GB × M-GBA cross-plan contract](../../crates/top-gb-apu/src/lib.rs) (issues #759 and #462) on 2026-12-20"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2037 — DMG inactive-channel clocking and AGB CH3 length-expiry sample latch

- System — `gb`
- Impact — low
- Source keys and contract — Game Boy APU specification (`crates/top-gb-apu/src/lib.rs`), R-APU #759, M-GB epic #742

## Question

Do all pre-CGB revisions (DMG-0/A/B/C, MGB, SGB, SGB2) keep CH1/CH2 frequency/duty dividers running after length or sweep expiry until DAC-off (`DUWO`/`DOME`, `GEXU`/`BUTA`) and continue fetching the pulled-high wave bus while CH3 is inactive after being pulsed, and what hardware mechanism produces AGB's CH3 length-expiry sample latch at `sample_countdown == 9`?

## Why it matters

These behaviors affect phase continuity when a pulse channel is retriggered after length expiry on DMG and the residual sample buffer seen on CH3 restart on DMG/CGB/AGB.

## What the references say

SameBoy (`ea667ad7`: `Core/apu.c:445–456, 761–775, 892–901, 974–1040, 1982–1992`) implements: (1) DMG pulse frequency dividers continuing to run and latching duty only on frequency clocks until DAC-off or APU-off (explicitly marked measured on one DMG of unconfirmed revision and assumed shared by all pre-CGB models); (2) a pulsed-inactive CH3 wave-bus fetch returning `$FF` on DMG or `wave[address_bus & $F]` on CGB (and a `bugged_read_countdown` delay); and (3) an AGB CH3 length-expiry quirk that reloads `current_sample_byte` from the next wave byte at countdown 0 or byte 0 at countdown 9 (marked with an explicit unexplained note). Gambatte, mGBA, and ares stop pulse and wave timers whenever a channel becomes inactive.

## How it could be settled

Audio/pin captures on DMG-0/A/B/C, MGB, SGB2, and AGB-A/AGS testing pulse phase after length-expiry retrigger and CH3 buffer retention after length expiry at every countdown offset `0..16`.

## Current implementation choice

SameBoy's behaviors are adopted as the `single-source (SameBoy)` contract for `Dmg`, `Mgb`, `Cgb0..CgbE`, and `AgbGbHost`.
