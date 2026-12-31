---
system: nes
component: "Discrete cartridge latches and Sachen readback"
question: "Which outputs do the unlicensed latches drive at reset, on ambiguous writes and during read contention?"
impact: medium
impact_note: "Initial bank, split-screen glyphs and protection reads can affect boot and rendering"
filed_from: "[Board specifications](../../crates/top-cart/src/nes/tier2/simple_latches.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3908 — Unlicensed latch wiring and reset

## Question and impact

What values survive reset or bus contention on the boards below? A different
initial bank changes the vectors on 244, 285 and 481. The other open points
affect graphics, mirroring or a software check of the latch.

## Evidence and current model

Reference numbers refer to the [module header](../../crates/top-cart/src/nes/tier2/simple_latches.rs).
Each board description is single-source. The database [9] identifies chip
populations but cannot establish logic levels.

- The documents give no cold levels or console reset behaviour. Start the
  latches at zero and retain them on CPU reset. Only 244 and 533 have
  documented write conflicts [2, 7]. Apply the shared ROM AND rule to those
  two. On 497 [5] explicitly rules out conflicts. Assume uncontended writes
  elsewhere until measured.
- Mapper 27 has two historical meanings. The last section of [1] describes
  a latch on D0 at $8000 and A0 elsewhere. Both census records [9] have
  the small 32 + 8 KiB layout. Accept only that layout. Whether both boards
  really combine the two write decodes remains open.
- For 244, Everynes [2] calls CHR permutation 6 unused. Leave the bank bits
  in their original order for that code.
- For 285.0 and 285.1, [3] labels the two outer bits in 16 KiB mode only.
  Keep the same 128 KiB block in paired mode. The unlicensed 128 KiB release
  of 285.1 lacks both lines, so only a larger multicart can distinguish the
  possibilities.
- For 497, [5] gives the A13 edge and excludes attribute fetches. The model
  samples A9:A8 even in modes 0 and 1, ignores the attribute area on an
  isolated rise and maps the 8 KiB work RAM in [9] at $6000–$7FFF.
- On 533 the software retries reads [7]. Drive the full latched nibble on
  every read at $E000–$EFFF. The strength of the ROM relative to the latch,
  and any variation between successive reads, are unmeasured.

## How to settle it

On each board record the ROM and CIRAM select lines at cold start and after
reset, then write opposite CPU and ROM data. On 27 vary A0 and D0
independently. On 244 sweep the three control bits for each one-hot bank.
On a 512 KiB JY-066 and A65AS hold the inner bank constant across mode changes.
On LOGO move from a pattern address straight to an attribute address,
then switch modes without a fetch and observe the next pattern address.
On 3014 sample D3:D0 for repeated reads where the latched and ROM nibbles
disagree. Record board revisions, timing and probe traces.
