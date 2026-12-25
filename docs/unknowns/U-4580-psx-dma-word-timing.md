---
system: psx
component: "DMA"
question: "How many system clocks does one DMA word take on each channel?"
impact: medium
impact_note: "completion time of transfers and their interrupts"
filed_from: "[DMA specification](../../crates/top-psx/src/dma.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4580 — DMA clocks per word

- **Question** — How many system clocks does one DMA word take on each channel? The time per word differs per channel and device, and the CD-ROM channel is described with two different figures depending on the caller.
- **Why it matters** — Titles wait for DMA completion interrupts; streaming code is sensitive to when sector data becomes available.
- **What the references say** — The community hardware specification lists clocks per 256 words for each channel: `0x110` for the motion decoder, graphics and channel 6, `0x420` for sound, `0x1800` or `0x2800` for the CD-ROM by the bus settings, `0x1400` for the expansion port. It doubts its own figure for sound (`doc (psx-spx)`). One reference emulator uses 48 clocks for a sound word and states that the real average is nearer 69; it uses 9 for a CD-ROM word (`single-source (Mednafen)`).
- **How it could be settled** — Time each channel's transfer of a known length against a timer on a console.
- **Current implementation choice** — The figures of the specification, as a function of the channel and the word count. The list header cost of 10 or 15 clocks is that of the reference emulator.
