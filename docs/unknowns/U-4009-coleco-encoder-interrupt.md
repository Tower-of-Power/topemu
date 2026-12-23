---
system: coleco
component: "controller encoder"
question: "Which edge of pin 9 fires the one-shot, how long is the interrupt pulse, which rotation is positive, and what do D4 and D7 read while turning?"
impact: high
impact_note: "steering, speed roller and trackball titles"
filed_from: "[top-coleco](../../crates/top-coleco/src/controller.rs) (ColecoVision skeleton)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4009 — Encoder interrupt pulse, direction sign and read-back bits

- **Question** — Which edge of pin 9 fires the one-shot, how long is the interrupt pulse, which rotation is positive, and what do D4 and D7 read while turning?
- **Why it matters** — Software counts interrupts and samples the direction bit inside the handler, so the pulse timing decides whether steering works.
- **What the references say** — The technical manual says one input interrupts the processor and the phase gives the direction. A schematic redraw shows a capacitor-coupled one-shot per connector. A second-hand table names D4 as the interrupt bit and D5 as the direction.
- **How it could be settled** — The reference emulators (plan ticket R0), then a logic capture of pin 9 and the interrupt line.
- **Current implementation choice** — The encoder reports every pin 9 edge. The board keeps the one-shot and is given the pulse width by the machine assembly.
