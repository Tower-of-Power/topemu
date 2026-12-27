---
system: pyuta
component: "Slot peripherals"
question: "How do the TP 2501, RAM boards and banked cartridges decode the Jr. connector?"
impact: medium
filed_from: "[Pyūta Jr. board](../../crates/top-pyuta/src/lib.rs) ([Q8](../research/pyuta-jr/README.md#9-open-hardware-questions))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5827 — Pyūta Jr. recorder and nonstandard cartridges

- **Question** — How do the TP 2501, RAM boards and banked cartridges decode the Jr. connector?
- **Why it matters** — Incorrect assumptions could add writable memory to the base console or change ROM visibility for stock boards.
- **What the references say** — Tomy [J] documents a slot connection (official). The catalogue [L] reports additional RAM and a banked upper window on third-party boards (single-source). Tutor tape routing [D] does not establish a Jr. equivalent.
- **How it could be settled** — CART1 follow-up work should identify each peripheral revision and trace memory selects, bank writes, serial lines and tape interrupt gating independently.
- **Current implementation choice** — Leave the base expansion region empty. Accept only the three stock ROM geometries and the empty slot. No built-in recorder, RAM cartridge or bank register is assumed.
