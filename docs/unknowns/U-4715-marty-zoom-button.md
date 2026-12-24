---
system: marty
component: "Input"
question: "Which input bit carries the Zoom button, under which output states, and what does the system software do with it?"
impact: low
impact_note: "the button does nothing"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4715 — The Zoom button of the Marty pad

**Question** — Which input bit carries the Zoom button, under which output states, and what does the system software do with it?

**Why it matters** — The button does nothing.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) returns it on bit 6 of the pad port. the *FM TOWNS Technical Databook* (3rd ed.) describes the computers' pad, which lacks it.

**How it could be settled** — The pad test of the public discs with a console pad.

**Current implementation choice** — Bit 6, active low, readable like the trigger buttons.
