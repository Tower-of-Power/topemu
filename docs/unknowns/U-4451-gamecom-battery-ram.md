---
system: gamecom
component: "Console save memory"
question: "How large is the battery-backed RAM of the Game.com, where is it mapped, and does the Pocket Pro have it?"
impact: medium
impact_note: "scores and built-in application data"
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4451 — Battery RAM size and mapping

- **Question** — How large is the battery-backed RAM of the Game.com, where is it mapped, and does the Pocket Pro have it?
- **Why it matters** — Scores, the phone book and the calendar are lost without it.
- **What the references say** — Community sources say the console keeps its data with a lithium cell. A third-party summary of an emulator driver calls `E000h..FFFFh` extended RAM and I/O. Size, exact range and the Pocket Pro case are not stated. MAME (commit `43299ee947b3`) has 8 KiB of extended RAM at `E000h..FFFFh`, meant to be kept, but does not save it because the firmware then shows a message at each start.
- **How it could be settled** — A research read of the reference emulator, then a board inspection.
- **Current implementation choice** — 8 KiB at `E000h..FFFFh` for both models, one file for each model (ADR-0070), as a new console all zero. The console's real firmware has not run here with a kept file, only programs made for the tests: the message that MAME avoids may show at each start. A factory reset takes the file away.
