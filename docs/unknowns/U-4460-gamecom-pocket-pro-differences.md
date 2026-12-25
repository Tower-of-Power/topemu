---
system: gamecom
component: "Console models"
question: "Does the Game.com Pocket Pro differ electrically from the first model beyond the slot count?"
impact: low
impact_note: "one model option"
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4460 — Pocket Pro differences

- **Question** — Does the Game.com Pocket Pro differ electrically from the first model beyond the slot count?
- **Why it matters** — A different crystal, microcomputer mask or light control would need a second profile.
- **What the references say** — Community sources describe one slot, two cells instead of four, a smaller screen and an optional front light, and call the hardware the same. No board-level comparison was found.
- **How it could be settled** — Board photographs of both models, and a dump comparison.
- **Current implementation choice** — `profile::Model` changes the slot count only.
