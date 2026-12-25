---
system: gba
component: "S-3511A RTC register and serial edges"
question: "What are the exact hour flags, data writes, reset, NVRAM-loss and minute IRQ behavior on each RTC batch?"
impact: medium
filed_from: "S-GBA-CART (#471)"
---
# U-2660 — GBA S-3511A RTC register and serial edges

**Question.** What are the exact hour flags, data writes, reset, NVRAM-loss and minute IRQ behavior on each RTC batch?

**Why it matters.** Time-based game logic, set-clock utilities and tight serial probes rely on these details.

**Evidence.** GBATEK 4316–4376 describes hour flags and strobes. NanoBoyAdvance rtc.cc 41–239 models rising-edge reply and host-clock date reads. mGBA gpio.c 159–327 shifts output on falling edge, and Mesen2 GbaRtc.cpp 78–235 accepts writes. The Seiko S-3511A datasheet is now implemented in `top-s3511a` (PR #4163), with remaining chip-level questions in [U-3540](U-3540-s3511a-factory-test.md), [U-3541](U-3541-s3511a-serial-and-divider-transitions.md) and [U-3542](U-3542-s3511a-command-101.md). Source pins and confidence are in the [cartridge spec](../../crates/top-cart/src/gba/cart/rtc.rs).

**How to settle it.** Exercise midnight/noon, bit-7 power-loss clear, date/time writes and both strobes on a cart while logging SCK and IRQ.

**Current choice.** Keep open for the GBA adoption follow-up (#4359). GBA remains on the NanoBoyAdvance wire/command baseline with deterministic emulated time until the seven behavioural differences listed in #4359 and the `top-cart`/`top-s3511a` composition are decided.
