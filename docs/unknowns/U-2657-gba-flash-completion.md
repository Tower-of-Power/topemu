---
system: gba
component: "Flash settling and geometry"
question: "What are the per-chip busy windows, status bits and 128 KiB physical sector boundaries?"
impact: unrated
filed_from: "S-GBA-CART (#471)"
---
# U-2657 — GBA Flash settling and geometry

**Question.** What are the per-chip busy windows, status bits and 128 KiB physical sector boundaries?

**Why it matters.** Polling games and timing traces may distinguish chip revisions.

**Evidence.** NanoBoyAdvance commits immediately. mGBA savedata.c 23–31,377–410,779–800 models 650 cycles for program and 30,000 for sector erase, with partial busy polling. GBATEK 4185–4197 gives SDK timeouts and limited measurements. Source pins and confidence are in the [cartridge spec](../../crates/top-core/src/gba/cart/flash.rs).

**How to settle it.** Capture DQ7/DQ6/DQ5 during program, sector erase and chip erase across chips and temperatures.

**Current choice.** Use the NanoBoyAdvance immediate-completion model and 4 KiB model sectors.
