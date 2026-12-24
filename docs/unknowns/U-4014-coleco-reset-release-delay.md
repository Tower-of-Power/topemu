---
system: coleco
component: "Reset circuit"
question: "How long does the processor stay in reset after the reset button is released?"
impact: low
impact_note: "phase of the picture when the program restarts"
filed_from: "[top-machine-coleco](../../crates/top-machine-coleco/src/reset.rs) (issue #3651)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4014 — Reset release delay

- **Question** — How long does the processor stay in reset after the reset button is released?
- **Why it matters** — The video chip keeps running, so the delay decides where in the field the program restarts.
- **What the references say** — The schematic redraw shows a 1 µF capacitor with 91 kΩ and 1 MΩ on the button's node, read by a 74LS05: tens of milliseconds, with the exact time set by the input threshold. The two emulators read (Gearcoleco and MAME) model no delay.
- **How it could be settled** — A logic analyser on the button's node and on the processor's reset pin of a console.
- **Current implementation choice** — No delay, as in the reference emulator: `RESET_RELEASE_TICKS` is zero.
