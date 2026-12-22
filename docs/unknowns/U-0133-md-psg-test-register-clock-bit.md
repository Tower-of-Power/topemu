---
system: md
component: "PSG debug clock selection and volume override"
question: "Which VDP/ASIC revisions expose the alternate PSG clock and what is their override gain and switching phase?"
impact: medium
impact_note: "measure clock-switch transients and selected DAC amplitude"
---
# U-0133 — PSG debug clock selection and volume override

- System: `md`
- Component: PSG debug clock selection and volume override
- Impact: **medium**

## Question

Which VDP/ASIC revisions expose the alternate PSG clock and what is their override gain and switching phase?

## Why it matters

Homebrew can observe the altered tone frequency, phase and selected volume. VDP debug effects vary by ASIC.

## What the references say

- BlastEm@930f80483cee `genesis.c:1121–1132` changes the PSG/Z80 input divider from 15 to 7 on test index 1 bit 0. Nuked-MD@594ca2a494 `fc1004.c:233–240,279–283` and `vdp.c:80–96` switch to external VCLK. R42 mechanically checked the divider/mux in the latter model (`consensus` for the model behaviour).
- [Kabuto's notes](https://www.plutiedev.com/mirror/kabuto-hardware-notes) report the volume selection on test index 0, bits 9–11, crediting other hardware investigators. Nuked-MD@594ca2a494 `vdp.c:6001–6004,6210–6243` selects one DAC contribution. ares@1875ec6ec4 `ares/md/vdp/psg.cpp:17–32` repeats the selected level at each of four mixer inputs. These leave the gain and case matrix open.

## How it could be settled

Extend [U-0003](U-0003-md-vdp-debug-register-per-revision.md) with a fixed-period audio probe and simultaneous Z80 clock observation. Check frequency and phase on each clock switch, and absolute override output for each selected channel and attenuation.

## Current implementation choice

No code change or hack. The profile's source and volume selection are documented separately from the hardware coverage question. See [PSG spec](../../crates/top-psg/src/lib.rs) and R42 review.
