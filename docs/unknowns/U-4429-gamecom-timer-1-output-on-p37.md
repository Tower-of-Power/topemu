---
system: gamecom
component: "SM8521 ports"
question: "When P37 is an output, does it carry its latch or the output of timer 1?"
impact: medium
impact_note: "P37 selects a cartridge slot on this board"
filed_from: "[SM8521 peripherals](../../crates/top-sm8521/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4429 — Timer 1 output on P37

- **Question** — When P37 is an output, does it carry its latch or the output of timer 1?
- **Why it matters** — P3 bits 7 and 6 select the cartridge slot. A clock on P37 would switch the slot.
- **What the references say** — Sharp's SM8521 data sheet (p. 30) lists both output modes of P37 and P36 as "output/(timer 1 clock outputs through P37)", without a bit that chooses. The features list names an infrared carrier generator. MAME (commit `43299ee947b3`) uses the latch.
- **How it could be settled** — A test program on a console with timer 1 running and stopped.
- **Current implementation choice** — P37 carries its latch, as in MAME.
