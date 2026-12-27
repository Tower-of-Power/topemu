---
system: pyuta
component: "Interrupts"
question: "Does the TMS9918A INT output reach a processor request or serial sense input?"
impact: high
filed_from: "[Pyūta Jr. board](../../crates/top-pyuta/src/lib.rs) ([Q2](../research/pyuta-jr/README.md#9-open-hardware-questions))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5821 — Pyūta Jr. VDP interrupt routing

- **Question** — Does the TMS9918A INT output reach a processor request or serial sense input?
- **Why it matters** — A wrong connection can divert code to a spurious interrupt handler or leave a program waiting indefinitely.
- **What the references say** — TI [V, §§2.1.6, 2.3] describes the frame latch and enable (official). No CPU route appears in [M5, E2, F1] (single-source per model). The Tutor account [D] assigns INT4 to tape, without establishing Jr. wiring.
- **How it could be settled** — AV1 should trace continuity and poll the request flags with INT enabled and disabled. Capture NMI, INT1, INT4, CRUIN and vector fetches across a status read with event mode off.
- **Current implementation choice** — Expose INT on the shared VDP for inspection. Use status polling and leave processor requests and external CRU sense disconnected.
