---
system: gba
component: "GPIO overlay and readback edges"
question: "How do GPIO boards read their input/output pins and handle byte writes and window aliases?"
impact: unrated
filed_from: "S-GBA-CART (#471)"
---
# U-2659 — GBA GPIO overlay and readback edges

**Question.** How do GPIO boards read their input/output pins and handle byte writes and window aliases?

**Why it matters.** Board-specific read-modify-write code can change rumble or a serial control line.

**Evidence.** GBATEK 4267–4292 describes the four-bit port. NanoBoyAdvance gpio.cc 25–79 returns peripheral output and the input mask. Mesen2 GbaGpio.cpp 16–55 returns merged data and the write mask. Source pins and confidence are in the [cartridge spec](../../crates/top-core/src/gba/cart/gpio.rs).

**How to settle it.** Probe data/direction with each pin driven high/low, then repeat with byte accesses and the other WS windows.

**Current choice.** Use NanoBoyAdvance for its boards and merged readback on gyro/rumble boards.
