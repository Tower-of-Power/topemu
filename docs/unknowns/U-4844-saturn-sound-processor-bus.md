---
system: saturn
component: "68EC000 bus of the SCSP"
question: "How long does an access of the Saturn's sound processor take, and what does its bus do where nothing is mapped?"
impact: medium
impact_note: "speed of sound drivers"
filed_from: "[sound](../../crates/top-machine-saturn/src/sound.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4844 — Waits of the sound processor and its unmapped addresses

- **Question** — How many waits does an access of the 68EC000 to sound RAM and to the SCSP registers have, alone and against the slots, the DSP, the SCSP's DMA and the main processors? What do reads between the end of the sound RAM and the registers return? What happens above 1FFFFFh? Is the RESET output of the processor wired to anything?
- **Why it matters** — The waits set the speed of a sound driver and the time at which it changes a register.
- **What the references say** — The SCSP User's Manual (ST-077-R2, section 3.2) gives an order of priority with the sound processor last and 128 memory cycles in a sample, two of them for refresh and up to 64 each for the slots and the DSP (official). It gives no length for an access. Mednafen (reading of its source): six clocks for each access, whatever else uses the memory; ten for an interrupt acknowledge; 0 between the RAM and the registers; no answer above 1FFFFFh, so that the processor stops until a reset; the RESET instruction resets the processor itself.
- **How it could be settled** — A sound program that times loops of accesses with a timer of the SCSP, with no slot, with all slots and with a DSP program running; and one that runs a RESET instruction and counts its starts.
- **Current implementation choice** — The reading of Mednafen. The effect of an access falls on its start, two to four clocks earlier than there.
