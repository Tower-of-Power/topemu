---
system: marty
component: "Sound"
question: "Is the Ricoh RU6101MF on the console board an RF5C68 under another marking, and how does it differ from the RF5C164 that the Mega CD uses?"
impact: medium
impact_note: "small differences in PCM output or register behaviour"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4706 — The PCM chip marked RU6101MF

**Question** — Is the Ricoh RU6101MF on the console board an RF5C68 under another marking, and how does it differ from the RF5C164 that the Mega CD uses?

**Why it matters** — Small differences in PCM output or register behaviour.

**What the references say** — The MAME board drawing names the part. the *FM TOWNS Technical Databook* (3rd ed.) names the RF5C68 for the computers. the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) finds the documented RF5C68 register, interrupt and rate behaviour on a console.

**How it could be settled** — Recordings of known waveforms, and the PCM tests of the public discs. See also U-0022.

**Current implementation choice** — It behaves as an RF5C68 with a 10-bit output. `crates/top-audio/src/rf5c68.rs` lists the behaviour. It differs from our RF5C164 model in the step after a loop marker, the channel addresses while the chip is stopped, the rounding of negative products, the limiter, and the width of the output.
