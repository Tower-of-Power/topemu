---
system: ngp
component: "Stock BIOS boot audio"
question: "What do the stock BIOS images sound like from a virgin profile and where is the start-up jingle?"
impact: medium
impact_note: pinned digests prove stability, not correctness
---
# U-1356 — Stock BIOS boot audio

- System: `ngp`
- Component: stock BIOS sound driver, board mixer
- Impact: **medium**

## Question

What should the stock World BIOS images sound like from a virgin profile, and does the digest pinned by `stock_boot_sound` (SND3, #1056) match a real console? When does each image play its start-up jingle, and which of the sounds observed so far is it?

## Why it matters

The pinned digests make later sound changes visible, but they only prove that the emulated board is stable, not that it is right. A wrong PSG or DAC level, pan or timing would be pinned as if it were correct.

## What the references say

None were consulted: the implementer reads only the project specs. The sound specs (`T6W28`, board mixer, U-1348, U-1350, U-1351) say nothing about the content of the BIOS sound driver.

## What the stock images do today

Run on `System<Ngp>` with a virgin profile, the Power hold of `stock_video` (fields 90 to 119) and A presses of six fields at fields 330 and 390. Hashes are in `crates/top-core/src/ngp/mod.rs`.

- NGP, SHA-1 `470781ddb614d4eca11e5a3d8a97be0e04314af6`: silent through field 900 with no input. The Z80 starts near field 150 and the driver writes `$B8`/`$B9` repeatedly and writes each PSG port only four times in 900 fields, all with silent results. The second A press (field 390) produces one burst of about 11,300 non-zero pairs with a peak of 8192, then silence returns by field 480. The sound driver then stays quiet until field 1170, when a long stream starts and continues past field 2300 with the menu frame alternating between two images. Whether that late stream is the start-up jingle is not decided.
- NGPC, SHA-1 `edc13192054a59be49c6d55f83b70e2510968e86`: the Z80 starts near field 150 and sound begins at field 164 without any input. It continues through the language prompt and the following steps with peaks up to 22,040. Every output sample is at or above zero, so the output is unipolar. Both PSG ports and both DACs are written, and the Z80 writes its PSG ports thousands of times by field 900.

## How it could be settled

Record the headphone output of a console with a virgin profile (battery out for a day) and with a configured profile, for both models, and align the recordings to the power-on and key-press times. Compare onset, duration, pitch sequence and relative level with the emulated pairs. Capture the Z80 RAM and the bus writes during the start-up jingle with a logic analyser for a sample-exact comparison.

## Current implementation choice

Execute the original sound driver and pin the output. `stock_boot_sound` in `crates/top-core/src/ngp/tests.rs` runs behind `NGP_BIOS_DIR`, records the 48 kHz pairs of fields 0 to 480 in 60-field cuts and pins the index of the first non-zero pair, the peak and an xxh64 of the little-endian pairs for each model. Re-pin the digests, never relax the assertions, when a deliberate sound change moves them.
