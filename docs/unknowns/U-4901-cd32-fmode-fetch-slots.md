---
system: cd32
component: "Alice bit-plane and sprite DMA"
question: "Which colour clocks does Alice use for bit-plane and sprite fetches in each FMODE value and resolution?"
impact: high
impact_note: "every AGA title that sets FMODE; picture position and the slots left to the Copper, Blitter and processor"
filed_from: "[AGA chipset specification](../../crates/top-aga/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4901 — Fetch slot patterns of the AGA fetch modes

- **Question** — For `FMODE` bit-plane fetch values 1 to 3 (32-bit and 64-bit fetches) and for the sprite fetch values, which colour clocks inside a fetch unit carry a fetch, in what plane order, in low, high and super-high resolution? How do `DDFSTRT` and `DDFSTOP` round to the longer fetch units?
- **Why it matters** — The pattern decides where the picture starts, how many slots remain for the Copper, the Blitter and the processor, and so the speed of every program that uses a wide fetch mode.
- **What the references say** — The Amiga Hardware Reference Manual gives the slot diagram of the original chipset only (official). The AGA register guide defines the `FMODE` bits and their bandwidth factors but no slot diagram (official, silent on the question). WinUAE and Minimig-AGA agree on the clock and the plane of every fetch in all nine combinations of width and resolution, on the end of the fetch and on the sprite slots (consensus). Neither cites a measurement. They differ on three points:
  - Sprites while the bit planes are fetched: WinUAE and vAmiga take every sprite slot from the first clock of the fetch, Minimig only the slots a plane uses. The manual says that a fetch from `$30` disables sprite 7 and does not mention the number of planes, which supports the first reading.
  - More planes than the resolution and width have slots for: WinUAE fetches none, Minimig fetches those that have a slot.
  - `DDFSTRT` equal to `DDFSTOP`: WinUAE compares the stop first and runs to the hardware limit, Minimig stops after one unit.
- **How it could be settled** — Project test programs that time free slots with the Blitter in each mode, and show the three points above, on real hardware.
- **Current implementation choice** — `crates/top-aga/src/slot.rs` has the agreed table and follows WinUAE on the three points. The references are in the header of `crates/top-aga/src/lib.rs`.
