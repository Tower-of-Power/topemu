---
system: nes
component: "Bandai Oeka Kids (96.0)"
question: "Which PRG and CHR pages appear at power-on and does CPU reset change the PPU latch?"
impact: low
impact_note: "Reset vectors and initial pattern pages on two cartridges"
filed_from: "[Oeka Kids board](../../crates/top-cart/src/nes/tier2/oeka.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3906 — Oeka Kids latch levels at startup and reset

**Question.** What levels do the CPU bank latch and the PPU row latch
present before their first clocks? Can resetting the console produce a
new row capture without an intentional nametable access?

**Why it matters.** The 32 KiB bank includes the vectors. A change to the
row latch can redirect the first writes to pattern RAM after a reset.

**What the references say.** [NESdev, mapper 96](https://www.nesdev.org/w/index.php?title=INES_Mapper_096&oldid=24545)
describes the 161, NOR gates and 74 but gives no initial levels
(single-source). The row capture on entry to $2xxx agrees with
`ref: ares@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/fc/cartridge/board/bandai-oeka.cpp:20-25,41-43`.
Neither establishes the power sequence on a cartridge.

**How it could be settled.** Probe PRG A16:A15 and RAM A14:A12 alongside
PPU A13:A8 during repeated cold starts. Select a nonzero row and half,
reset with the PPU address inside and outside $2xxx, and check for a row
clock before the program resumes.

**Current implementation choice.** Start both latches and the decoded
clock low. Retain all three on console reset. Subsequent external address
transitions clock the latch normally. Physical CHR page numbers include
the NOR inversion.
