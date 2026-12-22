---
system: gba
component: "Matrix mapper edge cases"
question: "What are the physical Matrix lane decode, startup aperture, transfer latency and invalid-command results?"
impact: unrated
filed_from: "S-GBA-CART (#471)"
---
# U-2664 — GBA Matrix mapper edge cases

**Question.** What are the physical Matrix lane decode, startup aperture, transfer latency and invalid-command results?

**Why it matters.** Video Pak boot and remapping can fail if register writes or initial pages decode differently.

**Evidence.** mGBA matrix.c 14–98 and memory.c 811–817,930–945 provide the modeling baseline. NanoBoyAdvance rom.cc 48–52 rejects oversized images. Source pins and confidence are in the [cartridge spec](../../crates/top-core/src/gba/cart/video_pak.rs).

**How to settle it.** Trace boot/reset and remaps on a Matrix board, including aliases, boundaries and subword writes.

**Current choice.** Use mGBA valid mappings with complete source-range validation and the specified startup aperture.
