---
system: neogeo
component: "ADPCM-B end flag"
question: "When does the YM2610 set the ADPCM-B end flag: at every loop end of a repeating sample or only when a sample stops, is an end that happens while the flag is masked..."
impact: medium
impact_note: "drivers that poll flag B or repeat a sample"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2470 — ADPCM-B end flag

- System — `neogeo`
- Impact — medium
- Source keys and contract — OPNB cartridge amendment (`crates/top-opnb/src/lib.rs` §8), S-NG-AV #861, M-NG epic #816

## Question

When does the YM2610 set the ADPCM-B end flag: at every loop end of a repeating sample or only when a sample stops, is an end that happens while the flag is masked latched, and does a write to $1C with D7 set also clear the channel's internal end state?

## Why it matters

A driver that waits for flag B to end a sample, to restart music or to start the next stream sees a different timing or hangs.

## What the references say

Geolith sets the flag only when a non-repeating sample stops, latches an end during a mask and leaves the internal end state alone on $1C (ymfm_adpcm.c:626-710, ymfm_opn.c:936-941,1038-1041). ymfm and MAME set the flag at every loop end, latch during a mask and clear the internal end state on a $1C write (ymfm_adpcm.cpp:447-523, ymfm_opn.cpp:2025-2032). `FBNeo` sets it only at a stop and does not latch while masked (ymdeltat.c:528-545, fm.c:4233-4240). The Yamaha manual says a masked flag reads 0 and that flag B is set when the end address is reached. No capture.

## How it could be settled

A test ROM that plays a one-block sample with and without repeat, with and without a mask, and clears with $1C at different times, on a cartridge board.

## Current implementation choice

The Geolith rules.

## Implementation status (I-NG-OPNB2, #879)

Implemented as the contract: no flag at a repeat, a start clears the flag, `$1C` D7 clears and masks it, an end while masked is latched and shows when unmasked (`top-opnb` `AdpcmB`, vectors in `adpcm_b_tests.rs`). The MAME run of the tone fixture (`testroms/neogeo/oracle-adpcm-b.manifest`) does not exercise flags, so this stays open.
