---
system: pippin
component: "Audio codec"
question: "How do the attenuation, the command timing, the plugs and the inputs of the AWACS codec behave, and what is each output joined to?"
impact: medium
impact_note: "volume, and software that looks for headphones"
filed_from: "[AWACS specification](../../crates/top-awacs/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5050 — Details of the AWACS audio codec

- **Question** — (a) The size of a step of attenuation. (b) How long the busy bit of a command stays set. (c) What comes out when DMA has no sample. (d) Which connectors of the console the outputs A and C have, and what the four plug bits say. (e) The loop from the input to the output, which can carry the sound of the disc, and its level. (f) What the subframe fields and the two pins do.
- **Why it matters** — (a) sets the volume of every sound. (d) can make the system mute the output that is heard. (e) is the way of audio tracks to the speaker.
- **What the references say** — Linux v6.6 (`sound/ppc/awacs.{h,c}`) names the bits, waits for the busy bit, and calls A the headphones and C the speaker. MAME `43299ee9` (`src/mame/apple/awacs_macrisc.cpp`) uses output A alone, with linear steps of which the last is silent, reads no plug, and lists a CS4217 on the board (`pippin.cpp`). The data sheets of the CS4216 and CS4218, from the same maker, give steps of 1.5 dB for the output. DingusPPC `82aa59be` (`devices/sound/awacs.cpp`) has no volume.
- **How it could be settled** — A recording of a console at two volumes; the status register with and without headphones; the data sheet of the CS4217; the sound driver in the ROM.
- **Current implementation choice** — `crates/top-awacs`: (a) 1.5 dB; (b) not at all; (c) silence; (d) both outputs are given to the owner, and no plug is in; the Pippin machine plays output A; (e) no loop in the codec: the Pippin machine adds the sound of the disc to output A at the level that the drive gives out, as MAME joins the drive to the speaker (`pippin.cpp` 198-204); (f) they are stored.
