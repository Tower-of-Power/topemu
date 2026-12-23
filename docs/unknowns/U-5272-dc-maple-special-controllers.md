---
system: dc
component: "Maple special controllers"
question: "What are the device status blocks and condition formats of the fishing controller, the maracas controller and the twin stick?"
impact: low
impact_note: "three peripherals, a handful of titles"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5272 — Maple special controllers: condition formats

- **Question** — Function definition words, identification strings and the meaning of each analogue byte for the fishing controller (reel, motion sensor), the maracas controller (position of each maraca, shake switches) and the twin stick.
- **Why it matters** — Titles identify these devices by their status block and read axes the standard controller does not have.
- **What the references say** — Public write-ups list them as controller-function devices with other button masks; the axis meanings are described only loosely.
- **How it could be settled** — Captured status blocks and condition replies from the real devices (documentation of homebrew drivers records some).
- **Current implementation choice** — None yet.
