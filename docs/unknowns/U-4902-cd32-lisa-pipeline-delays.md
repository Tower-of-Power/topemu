---
system: cd32
component: "Lisa display pipeline"
question: "How many pixels after a register write does Lisa show its effect, for colour, control, scroll and sprite position registers in each resolution?"
impact: high
impact_note: "horizontal position of every mid-line colour and mode change"
filed_from: "[Lisa specification](../../crates/top-aga/src/lisa.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4902 — Lisa register-to-pixel delays

- **Question** — A write that reaches Lisa in a given colour clock becomes visible some pixels later, and the delay differs between colour registers, `BPLCON0..4`, the scroll register and sprite positions, and between low, high and super-high resolution. The values for Lisa are not published. The order in which the two halves of a 24-bit colour become visible when written in consecutive slots is part of the question.
- **Why it matters** — Copper-driven colour splits, mid-line mode changes and sprite multiplexing place writes to the pixel; a wrong delay shifts every such effect horizontally.
- **What the references say** — The Amiga Hardware Reference Manual gives the register semantics and the bit-plane to display delay for the original chipset in general terms (official). The AGA register guide gives the new bits without timing (official, silent on the question). WinUAE has a separate delay per register for this chipset, to the super-high-resolution pixel, without citing a measurement. Minimig-AGA gives all registers one delay except `BPLCON4`, whose delay it marks as unverified. The two disagree, so the values rest on a single source.
- **How it could be settled** — Project test programs that step a write one colour clock at a time and capture the picture on real hardware.
- **Current implementation choice** — The delay table in the header of `crates/top-aga/src/lisa.rs`, from WinUAE, applied by `crates/top-aga/src/lisa/pipeline.rs` and `crates/top-aga/src/lisa/chip.rs` per super-high-resolution pixel alongside the shifters' load-to-picture delay. `CLXCON` and `CLXCON2` (absent from the table) take effect at the bus write, and line strobes reset Lisa's horizontal counter 32 super-high-resolution pixels later to match `2c - 6`.
