---
system: odyssey2
component: "Intel 8244 / 8245"
question: "How many chip clocks pass between the processor's write strobe for an external write and the first pixel drawn with the new register value, for colour, control, position and shape registers?"
impact: high
impact_note: "every mid-line and mid-frame register change"
filed_from: "[Odyssey² research note](../research/odyssey2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4191 — Latency from an external write to the first affected pixel

- **Question** — How many chip clocks pass between the processor's write strobe for an external write and the first pixel drawn with the new register value, for colour, control, position and shape registers?
- **Why it matters** — A machine cycle is 10 chip clocks on NTSC and 9 on PAL, so an error of one strobe position moves a colour split by several pixels. This is the main accuracy figure of the system.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) gives approximate durations only (blanking lengths in microseconds). The MCS-48 manual gives the position of the write strobe inside the machine cycle (`official`, timing figures not yet read: U-4203). No source read gives the chip-side delay. [MAME's video chip source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/i8244.cpp) applies a write at the beam position of the access, without a delay.
- **How it could be settled** — A test program that writes the colour register at a counted cycle after the line interrupt, captured on hardware; or the reference emulator's behaviour as the contract.
- **Current implementation choice** — The half dot after the write is the first one drawn with the new value. The board decides where in the machine cycle the write falls (U-4203).
