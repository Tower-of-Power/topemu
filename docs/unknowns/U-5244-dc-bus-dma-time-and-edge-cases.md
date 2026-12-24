---
system: dc
component: "Holly DMA"
question: "How long do the G1, G2 and graphics DMA channels take, and what do they do when a transfer is suspended, gated or aborted?"
impact: medium
impact_note: "loading times, sound streaming, and programs that wait for the end interrupt"
filed_from: "[bus DMA](../../crates/top-holly/src/bus_dma.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5244 — Holly: time and edge cases of the bus DMA

- **Question** — (a) How long do 32 bytes take on each channel, and how do the channels share the buses with the processor? (b) Which level has the G2 request line of the sound chip when nothing happens? (c) Does the suspend bit pause a transfer or end it? (d) Does an abort raise the end interrupt? (e) Does a transfer that would leave the allowed memory stop there, or not start at all? (f) Is a G2 channel disabled after an error?
- **Why it matters** — Programs stream sound and disc data while they draw. They wait for the end interrupt or read the busy bit.
- **What the references say** — The system architecture document (§2.6, §8.4.1.3 to §8.4.1.5, *official*) gives the registers, the errors and the clock of the G2 bus (25 MHz, 16 bits). (c) It says that suspend "suspends and terminates" the transfer. (e) It says both: §2.6 stops the transfer, and the text of `SB_PDLEN` does not start it. It says nothing about (a), (b), (d) and (f).
- **How it could be settled** — Test programs on a console with the processor's timer around transfers, and with suspend and abort in the middle of one.
- **Current implementation choice** — `top_holly::bus_dma` gives one step of 32 bytes at a time and leaves the time to its owner; `top-machine-dc` gives a step 192 bus clocks for the drive, 64 for the G2 channels (the 16 bits and 25 MHz of the document) and 4 for the graphics core, and does not slow the processor down. The request line starts as requesting, suspend pauses, an abort raises nothing, a transfer stops at the edge of the allowed memory, and a G2 channel stays enabled after an error.
