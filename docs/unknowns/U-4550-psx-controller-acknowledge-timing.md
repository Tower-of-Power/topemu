---
system: psx
component: "Controllers and memory cards"
question: "How long after each byte does every device pull the acknowledge line, and for how long?"
impact: medium
impact_note: "controller drivers that wait with a short timeout"
filed_from: "[Controller port specification](../../crates/top-psx/src/sio0.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4550 — Acknowledge timing per device

- **Question** — How long after each byte does every device pull the acknowledge line, and for how long?
- **Why it matters** — The firmware driver waits for the acknowledge interrupt with a timeout. Too late means "no controller"; too early can hide the edge.
- **What the references say** — The register page of `psx-spx` ("Serial Interfaces") describes the acknowledge input and its interrupt without times (`doc (psx-spx)`). The controller pages have not been compared for this entry yet.
- **How it could be settled** — Record the acknowledge line of each device with a logic analyser.
- **Current implementation choice** — The port takes the level of the line from its caller. No device exists yet.
