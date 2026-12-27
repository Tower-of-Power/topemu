---
system: pyuta
component: "System ROM"
question: "Which firmware identities, RAM startup values and controller-dependent prompts occur on production revisions?"
impact: medium
filed_from: "[Pyūta Jr. board](../../crates/top-pyuta/src/lib.rs) ([Q7](../research/pyuta-jr/README.md#9-open-hardware-questions))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5826 — Pyūta Jr. firmware revisions and cold starts

- **Question** — Which firmware identities, RAM startup values and controller-dependent prompts occur on production revisions?
- **Why it matters** — A different revision could change boot behaviour, editor input and Japanese text display even with the same cartridge.
- **What the references say** — MAME [M6] identifies one Jr. system ROM by hash (single-source). The photographed 2.2 display [J] does not tie that particular machine to the hash. Reports [J, L, M1] differ on playability with missing keyboard keys.
- **How it could be settled** — QA1 should hash authorised images locally, note board markings and compare repeated cold starts, panel prompts, character rendering and both handsets by digest. Keep all media and memory contents outside the repository.
- **Current implementation choice** — Recognise only the documented 16 KiB identity in the content-supplied metadata. Leave initial storage to the chips and test the board with authored programs. No revision or compatibility is inferred from the photograph.
