---
system: gamecom
component: "Cartridge"
question: "Do the two cartridges that came with the serial kits hold anything besides ROM?"
impact: low
impact_note: "only the two serial-kit cartridges"
filed_from: "[Game.com research note](../research/gamecom/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4452 — Contents of the serial-kit cartridges

- **Question** — Do the two cartridges that came with the serial kits hold anything besides ROM?
- **Why it matters** — Extra RAM or logic on them would need its own board model.
- **What the references say** — No description of either board was found. The research note lists both kits only by their function.
- **How it could be settled** — Photographs of both boards, or a dump with a test for writable addresses.
- **Current implementation choice** — Every cartridge is plain ROM.
