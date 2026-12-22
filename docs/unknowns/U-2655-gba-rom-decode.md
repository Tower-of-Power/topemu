---
system: gba
component: "ROM decode and untouched memory"
question: "Which ROM boards mirror or partially drive their final bus beat, and which startup probes depend on untouched RAM?"
impact: unrated
filed_from: "S-GBA-CART (#471)"
---
# U-2655 — GBA ROM decode and untouched memory

**Question.** Which ROM boards mirror or partially drive their final bus beat, and which startup probes depend on untouched RAM?

**Why it matters.** Classic NES/Famicom Mini and unusual image lengths depend on exact readback.

**Evidence.** GBATEK 3709–3918 and 6151–6164 documents the usual ROM and observed probes. NanoBoyAdvance ROM loader 48–96 uses a catalog mask. mGBA gba.c 425–485 mirrors 1 MiB images four times. Source pins and confidence are in the [cartridge spec](../../crates/top-core/src/gba/cart/mod.rs).

**How to settle it.** Trace halfword reads across actual ROM density boundaries and compare untouched RAM before/after boot.

**Current choice.** Use the catalog mask with address-pattern lanes outside the loaded image. Leave console RAM to the system reset contract.
