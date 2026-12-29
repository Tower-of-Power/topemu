---
system: arcade
component: "Namco gun interface"
question: "When do the gun boards latch each coordinate and how does an offscreen shot expire?"
impact: medium
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6013 — Namco gun interface

- **Question** — When do the gun boards latch each coordinate and how does an offscreen shot expire?
- **Why it matters** — Beam phase and stale coordinates affect aiming, reload and service calibration.
- **What the references say** — [Study sources](../research/psx-arcade/README.md#9-references), each `single-source`. N 560–611,663–669 and S 1656–1662,2086–2096 provide strobes and coordinate ports without optical capture deadlines.
- **How it could be settled** — Use a timed light source across both field parities. Sweep the acquisition strobe across a beam hit and repeat with the sensor covered and both guns present.
- **Current implementation choice** — No driver yet. Keep trigger, acquisition, hit, read and recoil separate. Do not substitute a console serial gun packet.
