---
system: gba
component: "Game Pak strobes"
question: "Which lanes and cartridge strobes are driven by byte/word writes to ROM and DMA writes to the backup area?"
impact: medium
impact_note: "Flash command and EEPROM transaction decode may depend on the exact strobe."
---
# U-2617 — Game Pak strobes

**Question.** Which lanes and cartridge strobes are driven by byte/word writes to ROM and
DMA writes to the backup area?

**Why it matters.** Flash command and EEPROM transaction decode may depend on the exact
strobe.

**What the references say.** NanoBoyAdvance duplicates ROM byte writes, splits words and
routes backup DMA through the ordinary byte port. GBATEK excludes DMA SRAM access. See the
[board header](../../crates/top-core/src/gba/board.rs) for pinned line citations and the
confidence of the baseline.

**How it could be settled.** Use a programmable cartridge to log address, data and strobes
during a width and DMA-channel sweep.

**Current implementation choice.** Apply board timing, width and lane rules from the
reference.
