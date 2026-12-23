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
- **What the references say** — The Amiga Hardware Reference Manual gives the slot diagram of the original chipset only (official). The AGA register guide defines the `FMODE` bits and their bandwidth factors but no slot diagram (official, silent on the question). Community cycle diagrams exist for the original chipset (consensus); the research note found no documentation-class diagram for the AGA modes.
- **How it could be settled** — A research-only pass over the reference emulator (plan ticket R-4), then project test programs that time free slots with the Blitter in each mode on real hardware.
- **Current implementation choice** — No fetch engine exists yet. `crates/top-aga/src/beam.rs` holds only the fixed slots and the hardware fetch limits of the original chipset.
