---
system: pyuta
component: "Analogue output"
question: "What gain, filtering and colour transfer does the RF output stage apply?"
impact: low
filed_from: "[Pyūta Jr. board](../../crates/top-pyuta/src/lib.rs) ([Q9](../research/pyuta-jr/README.md#9-open-hardware-questions))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5828 — Pyūta Jr. RF colour and audio transfer

- **Question** — What gain, filtering and colour transfer does the RF output stage apply?
- **Why it matters** — Audio levels and displayed colours can differ from chip output even when digital timing agrees.
- **What the references say** — The Jr. photographs [J] show the RF path and a modified unit (single-source). TI [S, pp. 2–4] and [V, §3.6] describe chip outputs (official), without specifying the console modulator or receiver.
- **How it could be settled** — AV2 should measure test colours and each attenuation step before modulation and at a calibrated receiver. Identify the board and receiver used.
- **Current implementation choice** — Select the discrete SN76489A and composite TMS9918A. Leave host mixing and presentation outside the board and apply no inferred RF correction.
