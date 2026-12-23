---
system: intv
component: "Intellivision II"
question: "What exactly does the Intellivision II Executive test in the cartridge header, and how does the AY-3-8900-1 differ from the AY-3-8900 for software?"
impact: low
impact_note: "the Intellivision II model profile"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4308 — Intellivision II: intellivision ii differences

- **Question** — What exactly does the Intellivision II Executive test in the cartridge header, and how does the AY-3-8900-1 differ from the AY-3-8900 for software?
- **Why it matters** — The Intellivision II model profile.
- **What the references say** — Wikipedia and the Intellivision Wiki say the changed Executive rejects some earlier third-party cartridges and that the later chips change some sound effects and the frame size slightly (consensus on the effect, no detail on the mechanism).
- **How it could be settled** — Run the affected cartridges on both console models with a bus trace; this needs no knowledge of the firmware's code because the firmware itself runs in the emulator.
- **Current implementation choice** — The model profile selects the firmware images and nothing else. The check is whatever the real firmware does when executed.
