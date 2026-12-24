---
system: cd32
component: "Alice light-pen latch"
question: "At which colour clock does the light-pen latch change state at either end of internal vertical blank?"
impact: low
impact_note: "Beam-position reads or controller edges at a blank boundary with LPEN enabled"
filed_from: "[Alice light-pen latch](../../crates/top-aga/src/light_pen.rs) (issue #3568)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4982 — CD32 light-pen latch at blank edges

- **Question** — What coordinates and edge priority does Alice use when it automatically freezes or releases a position at blank, including pen edges or `LPEN` writes in the same colour clock?
- **What the references say** — Chapter 8 of the Amiga Hardware Reference Manual specifies the end-of-field fallback and release at the end of internal vertical blank. The AA chipset specification allows `VARVBEN` to select the blank comparator. [Pinned WinUAE](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/custom.cpp#L5710-L5737) checks blank transitions at its line callback and captures clock 1 at the fallback. It also [captures immediately](https://github.com/tonioni/WinUAE/blob/07491870b61a20a4b6febf977dacbc2bec25437e/custom.cpp#L3698-L3708) on an enabled `BPLCON0` write during blank if the latch is empty. The precise comparator-to-read and pin-to-read delays lack a CD32 trace.
- **Implementation** — Take the position at the supplied colour clock when internal blank first becomes active with the latch empty. Release at the supplied end-of-blank position. An active latch survives `LPENDIS`, which changes the register readback selection.
- **How it could be settled** — Sample reads around blank start and stop with the controller 2 fire line driven at known colour clocks. Repeat with programmed blank and with `LPEN` changed in the same clock.
