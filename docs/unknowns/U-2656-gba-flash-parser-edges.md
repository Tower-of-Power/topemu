---
system: gba
component: "Flash command recovery and ID aliases"
question: "How do each vendor’s chips handle interrupted unlock sequences and how far do ID addresses alias?"
impact: unrated
filed_from: "S-GBA-CART (#471)"
---
# U-2656 — GBA Flash command recovery and ID aliases

**Question.** How do each vendor’s chips handle interrupted unlock sequences and how far do ID addresses alias?

**Why it matters.** Firmware can retry after a stale unlock or probe address aliases.

**Evidence.** NanoBoyAdvance flash.cc 36–142 recognizes only ID offsets 0/1 and leaves some malformed sequences pending. Mesen2 GbaFlash.h 44–123 mirrors IDs and accepts a lone F0. GBATEK 4110–4168 documents valid sequences and a Macronix timeout escape. Source pins and confidence are in the [cartridge spec](../../crates/top-core/src/gba/cart/flash.rs).

**How to settle it.** Trace readback after injecting incorrect bytes at each phase on each chip.

**Current choice.** Use valid NanoBoyAdvance sequences and specified waits, ignoring unsupported opcodes without a host fault.
