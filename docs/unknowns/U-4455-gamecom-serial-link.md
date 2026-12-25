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
- **What the references say** — Sharp's SM8521 data sheet (pp. 47 to 50) specifies the port of the chip: formats, flags, one interrupt, and a bit for each 32 matches of timer 0 (Fig. 25 draws `Timer 0 output / 16`, consistent with the toggle-on-match output of p. 31 and corroborated by SM8504/SM8506 p. 70 `TOUT2/16`, yielding 14,400 bps with `TM0C` prescaler `000` (`fCK/2`) and `TM0D = 12` on 11.0592 MHz). MAME (commit `43299ee947b3`) does not emulate it. The research note found the uses of the port and no electrical description of the connector.
- **How it could be settled** — The register writes that a title makes before it starts a link game, and a continuity test of an original cable.
- **Current implementation choice** — `top_sm8521::uart` implements the port to its two pins. Nothing is connected.
