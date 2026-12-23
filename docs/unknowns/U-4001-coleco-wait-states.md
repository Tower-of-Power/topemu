---
system: coleco
component: "Z80 wait logic"
question: "Does every opcode fetch get one wait state, and for how many clocks does a sound-chip write stall the processor?"
impact: high
impact_note: "processor clocks available per frame; sound timing"
filed_from: "[top-coleco](../../crates/top-coleco/src/lib.rs) (ColecoVision skeleton)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4001 — Opcode-fetch wait state and length of the READY stall

- **Question** — Does every opcode fetch get one wait state, and for how many clocks does a sound-chip write stall the processor?
- **Why it matters** — Both change how much work software gets done per field, which shifts raster effects and music tempo.
- **What the references say** — The technical manual ties the sound chip's READY to the processor's wait input. A community schematic redraw shows a flip-flop on the M1 signal that also pulls the wait input, read as one wait per opcode fetch. TI's data sheet gives about 32 input clocks for the chip to take a byte.
- **How it could be settled** — The reference emulators (plan ticket R0), then a cycle-counting test cartridge on hardware.
- **Current implementation choice** — Not modelled in the family crate. The machine assembly takes both values from the reference emulator.
