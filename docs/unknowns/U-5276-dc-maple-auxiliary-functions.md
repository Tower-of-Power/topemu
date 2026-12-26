---
system: dc
component: "Maple accessory functions"
question: "Which optional Maple inputs and vibration settings are actually implemented by retail devices?"
impact: low
impact_note: "extra mouse buttons, accessory detection and vibration duration"
filed_from: "[Maple research](../research/dc/maple.md) (#2908)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5276 — Maple accessory reports and vibration controls

- **Question** — Which mouse bit reports wheel click, and how is excess motion reported? Which vibration power field drives each direction, how do frequency and auto-stop scale, and what reads back? Is there an identifiable FT5 device with a documented exchange?
- **Why it matters** — A correct frame length alone can still give a wrong button, effect duration or advertised device.
- **What the references say** — [R-06, references 4, 15 and 16](../research/dc/maple.md#references) (`single-source` per interpretation). KOS and Flycast differ on the middle button and motor signs. DreamPicoPort and Flycast use different frequency estimates. KOS names FT5 separately from FT7 without a condition layout.
- **How it could be settled** — Capture status and isolated switch presses, then large deltas in each direction. On a named pack vary one field at a time, read the setting back and measure motor direction and stop time. Seek an FT5 function sheet or a status capture before specifying that device.
- **Current implementation choice** — None of these devices is implemented yet.
