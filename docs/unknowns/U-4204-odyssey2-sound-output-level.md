---
system: odyssey2
component: "Sound output"
question: "What level and what coupling does the console's sound output have after the 8244 or 8245, and is a step of the chip's volume the same at every volume?"
impact: low
impact_note: "loudness against The Voice and the offset of the waveform"
filed_from: "[Odyssey² machine specification](../../crates/top-machine-odyssey2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4204 — Level and coupling of the sound output

- **Question** — What level and what coupling does the console's sound output have after the 8244 or 8245, and is a step of the chip's volume the same at every volume?
- **Why it matters** — The stream needs a height for a volume step, and The Voice is mixed into the same output later (U-4196). A coupling capacitor removes the offset of the one-sided waveform and bends long pulses.
- **What the references say** — No schematic with values was read. The volume is a pulse width over 16 chip clocks ([8244/8245 specification](../../crates/top-i8244/src/lib.rs), note 7), which makes the average proportional to the volume before any analog part. [MAME's driver](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/philips/odyssey2.cpp) mixes the chip at a gain of 0.25 without a stated source, and its chip source models the pulse width, so equal steps.
- **How it could be settled** — The board's schematic, or a recording of a steady level and of a slow square wave at volumes 1, 8 and 15.
- **Current implementation choice** — Equal steps of 1,024, so volume 15 is 15,360 of 32,767. No coupling: the stream keeps the offset and the host removes it. The choice is revision 1 of the sound projection and part of the machine's identity.
