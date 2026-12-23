---
system: cd32
component: "Akiko chunky-to-planar converter"
question: "What does the converter do outside its documented use: partial or extra writes, reads before a full write, byte and word accesses, and what is the exact pixel-to-bit order?"
impact: low
impact_note: "the few titles that call the converter directly"
filed_from: "[Akiko specification](../../crates/top-akiko/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4911 — Converter edge cases and bit order

- **Question** — The documented use is exactly eight long-word writes followed by up to eight long-word reads, plane 0 first. Whether the write position wraps, whether a write restarts the read sequence, what a read returns before eight writes, how byte and word accesses behave, and that the first byte written maps to bit 31 of each plane word, are not stated.
- **Why it matters** — Software that follows the contract is unaffected; software that pokes the register directly may rely on the edge behaviour.
- **What the references say** — `WriteChunkyPixels.doc` on the Amiga Developer CD 2.1 gives the contract (official) and nothing about misuse. The bit order is inferred from the result being directly displayable.
- **How it could be settled** — A project test program on real hardware that writes known patterns and reads all planes, including partial sequences.
- **Current implementation choice** — `ChunkyToPlanar` wraps both positions modulo eight, restarts reading on a write, and maps the first byte written to bit 31.
