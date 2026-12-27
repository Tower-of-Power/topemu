---
system: cd32
component: "68EC020 bit and bit-field instructions"
question: "What are the exact cache-case clocks and operand-dependent timings for single-bit and bit-field instructions, including BFFFO scan length, five-byte splits and the manual's BFCLR example discrepancy?"
impact: medium
impact_note: "raster timing in routines using bit tests or bit-field extraction and insertion"
filed_from: "[68EC020 bit and bit-field dispatch](../../crates/top-m68020/src/cpu/dispatch/bit.rs) (C-10)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4973 — Bit and bit-field instruction timing on the 68EC020

- **Question** — For single-bit (`BTST`, `BCHG`, `BCLR`, `BSET`) and bit-field (`BFTST`, `BFEXTU`, `BFCHG`, `BFEXTS`, `BFCLR`, `BFFFO`, `BFSET`, `BFINS`) instructions running from cache or uncached memory: (1) does `BFFFO` vary in clock count with the position of the first set bit or an all-zero field, or take a fixed count; (2) how do dynamic register offsets/widths, three-byte `SIZ` transfers, and five-byte two-transfer read/write sequences overlap with surrounding instructions; and (3) for the manual's worked `BFCLR $6000{0:8}` example in §8.2, does the effective-address calculation cost 4 clocks (table 8.2.4) or 5 clocks (printed in the example)?
- **Why it matters** — Bit-field instructions are common in chunky/planar conversion, sprite/icon blitting and bitstream parsing; a per-instruction clock discrepancy or wrong overlap tail shifts subsequent Chip RAM accesses across display slots.
- **What the references say** — The Motorola *MC68020 / MC68EC020 Microprocessors User's Manual*, §§8.2.13–8.2.14, publishes `BC`/`CC`/`WC` rows for bit manipulation and bit-field instructions, splitting memory bit fields into `< 5 bytes` and `5 bytes` and pairing the extension word with the `#<data>.W` effective-address table rows (official). The [CD32 timing specification](../research/cd32/timing.md#7-entries-that-look-like-printing-errors) flags the §8.2 `BFCLR $6000{0:8}` example discrepancy (5 printed vs 4 in table 8.2.4) and adopts 4 for C-21. [U-4908](U-4908-cd32-ec020-timing-on-chip-bus.md) covers overlap tails and Chip RAM waits, and [U-4965](U-4965-cd32-ec020-reserved-second-word-bits.md) covers reserved bits in the extension word.
- **How it could be settled** — Time cache-resident unrolled loops on an MC68EC020 covering static and dynamic single-bit ops, all eight bit-field ops on registers and memory (spans of 1 to 5 bytes, immediate vs register offset/width, `BFFFO` with first-one at bit 0, bit 31 and all-zero), and `BFCLR xxx.W{0:8}` timed against a bus analyser or Copper line counter.
- **Current implementation choice** — C-10 sequences every single-bit and bit-field bus transfer (including unlocked reads before whole-byte `BFINS`, three-byte `SIZ` transfers, five-byte two-transfer sequences, and dynamic port splitting) with provisional internal step counts (`INTERNAL_STEP_CLOCKS`). C-21 is to apply the published §§8.2.13–8.2.14 table counts (using 4 for `#<data>.W,xxx.W` per `timing.md` §7) until hardware measurements refine them.
