---
system: ngage
component: "LCD panel"
question: "What is the refresh rate of the 176x208 panel, and does a frame-buffer update tear?"
impact: medium
impact_note: "presentation cadence; no game can read it"
filed_from: "[N-Gage research](../research/ngage/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5300 — LCD panel

- **Question** — What is the refresh rate of the 176x208 panel, and does a frame-buffer update tear?
- **Why it matters** — Presentation cadence; no game can read it.
- **What the references say** — Service-manual excerpts name no LCD controller and give no timing. No API of the OS version lets a game wait for vertical blank.
- **How it could be settled** — Measure a real phone with a high-speed camera, or find the panel datasheet.
- **Current implementation choice** — Not implemented. The plan presents each completed frame-buffer update at host cadence and records no tearing.
