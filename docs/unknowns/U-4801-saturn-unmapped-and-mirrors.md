---
system: saturn
component: "Address decode"
question: "What do reads of unmapped and write-only addresses return on the Saturn buses, and how far does each device mirror?"
impact: medium
impact_note: "software that reads write-only registers; stray pointers"
filed_from: "[address decode](../../crates/top-saturn/src/map.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4801 — Unmapped reads, write-only reads and mirror extents

- **Question** — What value does an SH-2 read get from an address with no device, from a write-only register of the SCU, VDP1, VDP2 or SMPC, from the even bytes of the SMPC and backup RAM windows, and from an empty cartridge slot? Is the area above work RAM low a mirror of it? How far do the VDP, SCSP and SCU windows repeat?
- **Why it matters** — Software that reads back a write-only register, or runs off the end of a buffer, behaves by what the bus returns.
- **What the references say** — The Saturn Overview Manual gives the memory map by window; the chip manuals mark registers as read or write only. None states the value of an undriven read or the mirror sizes inside a window (unknown).
- **How it could be settled** — A console program that reads each window at its edges and each write-only register after known bus traffic.
- **Current implementation choice** — One rule in the board crate (`top_saturn::bus::undriven`), a reading of the reference emulator: ones in the upper half of the work RAM low window, 0 on an empty B-bus address and otherwise what the last access left on the data lines. The chip crates return no value for write-only registers. A byte or word written to an SCU register is on every lane, as the processor drives it, and the register takes the whole long word. No document describes such a write.

## CD block mirrors

The [bus model](../../crates/top-saturn/src/bus.rs) follows the single
source in quirk 2. A long transfer-port read at `0581_8000h` consumes
two consecutive words. In the upper half of CS2 only the first strobe
reaches the device. Both tested BIOS revisions can transfer a synthetic
system area this way. That observation does not establish how the bus
is wired. Compare a four-byte SCU DMA from each alias on a console,
then read the next word. Use three distinct words to distinguish one
strobe from two. Repeat with SH-2 long reads.
