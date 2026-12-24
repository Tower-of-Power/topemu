---
system: gamecom
component: "SM8521 UART"
question: "Which UART settings do titles use, and how does the link cable connect two consoles?"
impact: medium
impact_note: "two-console play is not possible"
filed_from: "[Game.com research note](../research/gamecom/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4455 — Serial settings, link wiring and protocol

- **Question** — Which UART settings do titles use, and how does the link cable connect two consoles?
- **Why it matters** — Two machines can only be linked when the frame format, the rate and the crossed lines are known.
- **What the references say** — MAME (commit `43299ee947b3`) does not emulate the serial port and lists it as unresolved. The research note found the uses of the port and no electrical description.
- **How it could be settled** — The register writes that a title makes before it starts a link game, and a continuity test of an original cable.
- **Current implementation choice** — Nothing is implemented. The port has no partner.
