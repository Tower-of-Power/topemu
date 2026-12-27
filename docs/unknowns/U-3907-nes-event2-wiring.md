---
system: nes
component: "NES-EVENT2 (555.0)"
question: "Which status pins, RAM controls, CHR address bits and reset signals are wired on the retroUSB reproduction?"
impact: medium
impact_note: "Competition timing, game memory and pattern selection"
filed_from: "[Event2 board](../../crates/top-cart/src/nes/tier2/event2.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3907 — Campus Challenge reproduction wiring

**Question.** Which low bits drive timer reads? What does a write to
$5C00 select? Does $A001 protect game RAM, and can the MMC3 drive ROM A17
in mixed CHR mode? Which registers reset on loss of M2 and which timer
setting did the reproduction ship with?

**Why it matters.** Software polls the competition time between games.
A write to a disabled RAM chip or a pattern from the wrong ROM half can
change the game state even if the program banks are right.

**What the references say.** [NESdev](https://www.nesdev.org/w/index.php?title=NES_2.0_Mapper_555&oldid=8198)
identifies the reproduction without giving its pinout. The following
models agree on the timer enable, page selection and separate 2 KiB RAM.
Their differences are single-source leads, pending a board trace.

- MAME returns zero on the seven low pins, maps the game RAM directly,
  uses a seven-bit CHR mask and defaults to switch setting 4.
  `ref: MAME@7dda01a8b9de916b4f3898af4488b2e496ab0957:src/devices/bus/nes/event.cpp:99-106,195-257,264-282,292-295,314-318`.
- Nestopia and Furbtendulator return $5C before expiry, retain a second
  latch with no identified output and allow bit 7 through to CHR-ROM in
  mixed mode. They keep expiry until the timer is cleared.
  `ref: Nestopia@7b5c87d8dc3c817211545449683d1fcd897324ca:source/core/board/NstBoardEvent.cpp:378-387,435-504`,
  `ref: Furbtendulator@421b811e4cfa4c4c4ee89266fdbedef455ef7ada:src/src-mappers/src/iNES/MMC3-based/mapper555.cpp:4-41,48-64`.
  The latter resets the MMC3 and uses its normal RAM enable and protection
  lines, `src/src-mappers/src/Hardware/h_MMC3.cpp:25-39,196-209` at that revision.

**How it could be settled.** On a reproduction, measure reads across both
status windows with different prior bus values and switch settings. Count
M2 edges through expiry and reset. Vary $5C00 and $A001 while probing RAM
select and write enable, then toggle CHR bit 7 with bit 6 clear in mixed
mode and inspect ROM A17.

**Current implementation choice.** Report $5C or $DC, hold expiry until
cleared and use switch setting 4. Keep $5C00 independent of the timer.
Use MMC3 protection only at $6000–$7FFF and pass bit 7 to ROM in mixed
mode. Reset both latches, the timer and the MMC3 to deterministic cold
values while retaining RAM. No claim is made for the original event PCB.
