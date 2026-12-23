---
system: intv
component: "Firmware"
question: "What are the SHA-1 identities of the Executive ROM, the GROM, the Intellivision II and Sears Executive variants, the ECS ROM and the Intellivoice resident ROM?"
impact: high
impact_note: "firmware gating at launch"
filed_from: "[hardware research](../research/intv/hardware.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4304 — Firmware: firmware image identities

- **Question** — What are the SHA-1 identities of the Executive ROM, the GROM, the Intellivision II and Sears Executive variants, the ECS ROM and the Intellivoice resident ROM?
- **Why it matters** — Firmware gating at launch.
- **What the references say** — One emulator's user documentation publishes SHA-1 values for the Executive ROM and the GROM (single-source, quoted in the research note). No documentation-class source read so far gives the other four.
- **How it could be settled** — Hash the images in the project's private firmware pool once the owner supplies them and compare with the published values and a preservation datfile.
- **Current implementation choice** — The machine refuses to start without an identified Executive and GROM. The identity table ships with the two published values marked provisional and the other entries absent.
