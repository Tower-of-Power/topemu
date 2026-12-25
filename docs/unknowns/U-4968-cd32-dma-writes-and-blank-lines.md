---
system: cd32
component: "Alice DMA registers and vertical blank"
question: "Does a register write one slot before the DMA access that uses it work, and which lines have which vertical blank strobe?"
impact: low
impact_note: "programs that write a DMA pointer while its channel runs, and sprites in the first visible line of NTSC"
filed_from: "[Late register writes](../../crates/top-aga/src/late.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4968 — Writes next to a DMA slot, and the lines of vertical blank

- **Question** — These details of Alice have one source or none, or the sources differ:
  1. Is a write to a bit-plane or sprite pointer lost when the next slot is a DMA access with that pointer? Does a write to a modulo in that slot miss the access?
  2. Two DMA channels in the same slot: WinUAE combines the two pointers with OR. The slot allocator grants a slot to one user, so this cannot happen in the model. Can it on the chip, other than by switching DMA on in the clock of the decision?
  3. What does the second slot of a sprite do when `SPRxPOS` or `SPRxCTL` is written between its two slots and changes the state of the sprite?
  4. Is line 19 or line 20 the last of vertical blank for NTSC, in which the sprites fetch their control words?
  5. In which lines is `STREQU` on the register bus, and in which `STRVBL`?
- **Why it matters** — Points 1 and 3 decide where a picture or a sprite is read from when a program writes the registers late. Point 4 moves the first line a sprite can use. Point 5 is visible only to software if Lisa treats the two strobes differently, which no source says.
- **What the references say** — The Amiga Hardware Reference Manual tells programs to write the pointers during vertical blank and does not describe the collisions.
  1. WinUAE and vAmiga lose the pointer write and apply the modulo from the next access. vAmiga has a switch for it. Minimig-AGA drops a waiting write to a bit-plane pointer when the channel uses it, and has no such rule for sprites. None cites a measurement.
  2. WinUAE only.
  3. WinUAE cancels the second slot when the write reaches the stop. vAmiga decides each slot by itself. Minimig-AGA decides once for both.
  4. WinUAE and Minimig-AGA use line 20, vAmiga line 19.
  5. WinUAE only. Its exact path ends `STREQU` after line 8, and after line 7 in a long field; its faster path ends it one line earlier, and tells PAL and NTSC long fields apart.
- **How it could be settled** — A project test on a real CD32 in which the Copper writes the pointer of a plane and of a sprite in each slot of a line, and one with an NTSC sprite list whose pointer changes between lines 19 and 20. The strobes need a logic analyser on the register address bus.
- **Current implementation choice** — `crates/top-aga/src/late.rs` loses the write to a pointer and delays that to a modulo. `crates/top-aga/src/sprites.rs` decides once for both slots. `crates/top-aga/src/counter.rs` ends vertical blank at line 20 for NTSC, and `crates/top-aga/src/beam.rs` follows WinUAE's exact path for the strobes.
