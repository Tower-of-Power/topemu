---
system: cd32
component: "Akiko chunky-to-planar converter"
question: "What do byte and word accesses to the converter do?"
impact: low
impact_note: "the few titles that call the converter directly"
filed_from: "[Akiko specification](../../crates/top-akiko/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4911 — Converter edge cases and bit order

- **Question** — The documented use is exactly eight long-word writes followed by up to eight long-word reads, plane 0 first. How byte and word accesses move the two positions is not known.
- **Why it matters** — Software that follows the contract is unaffected; software that pokes the register directly may rely on the edge behaviour.
- **What the references say** — `WriteChunkyPixels.doc` on the Amiga Developer CD 2.1 gives the contract (official) and nothing about misuse. WinUAE, MAME and Minimig-AGA agree on the pixel order, on both positions wrapping, on a write restarting the reads and on a read restarting the writes. They differ on narrow accesses: Minimig-AGA counts 16-bit words, WinUAE advances the write position on the byte at offset 0 and the read position once per access of any size, and MAME treats every access as a long word.
- **How it could be settled** — A project test program on real hardware that writes known patterns and reads all planes, including partial sequences.
- **Current implementation choice** — `ChunkyToPlanar` implements the rules the three share and takes long words only.
