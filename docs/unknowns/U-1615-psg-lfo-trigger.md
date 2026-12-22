---
system: pce
component: "HuC6280 PSG LFO"
question: "While `TRG` is set with `CTL` nonzero, does channel 1 entry 0 keep modulating channel 0, or does modulation stop? What is channel 1's counter phase on release, and does `TRG` reset channel 1 when `CTL` = 0?"
impact: low
impact_note: vibrato and effect notes
filed_from: "[HuC6280 PSG specification](../../crates/top-hucpsg/src/lib.rs) (S-PCE-PSG #477) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1615 — HuC6280 PSG LFO trigger hold and phase

- System — `pce`
- Impact — low — vibrato and effect notes
- Source keys and contract — [HuC6280 PSG
  specification](../../crates/top-hucpsg/src/lib.rs), #477

## Question

While `TRG` is set with `CTL` nonzero, does channel 1 entry 0 keep modulating
channel 0, or does modulation stop? What is channel 1's counter phase on
release, and does `TRG` reset channel 1 when `CTL` = 0?

## Why it matters

A wrong choice leaves channel 0 detuned after software parks the LFO, or
starts vibrato out of phase.

## What the references say

- The vendor manual (PB-6): `TRG` resets the LFO and the channel 1 address,
  and modulation is "halted with modulation data from address 0" (official,
  ambiguous on whether the data still applies).
- Mednafen, Geargrafx and the MiSTer RTL keep applying entry 0 (consensus).
  Mednafen and Geargrafx hold channel 1 with `CTL` = 0 too; MiSTer does not.
- Mesen2 and MAME disable modulation while `TRG` is set. Mesen2 does not reset
  channel 1 at all (single-source).

## How it could be settled

A hardware test: load a non-centre entry 0, set `TRG` with each `CTL`, and
record the pitch of channel 0 and the output of channel 1 before and after
release.

## Current implementation choice

Modulation continues with entry 0; the hold applies only when `CTL` is
nonzero; channel 1 reloads a full period at release (note 14).
