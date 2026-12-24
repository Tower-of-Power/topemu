---
system: dc
component: "SH-4 multiply-accumulate"
question: "What does MACH hold after a saturated MAC.W, and after a MAC.L with SR.S set?"
impact: low
impact_note: "programs that read MACH after a saturated accumulate"
filed_from: "[SH-4 memory instructions](../../crates/top-sh7750/src/mem.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5206 — MACH after a saturated accumulate on the SH-4

- **Question** — With SR.S set: does MAC.W set bit 0 of MACH when MACL overflows? Does MAC.L keep the old bits 31:16 of MACH, or does it write the sign extension of the 48-bit result there?
- **Why it matters** — Signal processing code normally reads MACL, or the low half of MACH. Code that saves and restores the whole register, or tests bit 0 for overflow, sees the difference.
- **What the references say** — The public SH instruction summary (<https://shared-ptr.com/sh_insns.html>) contradicts itself. Its text for MAC.W says the low bit of MACH is set on overflow, for every family member; its operation listing does so for the SH-1 only (*secondary*, medium for the listing). For MAC.L the text gives the range `0xFFFF800000000000` to `0x00007FFFFFFFFFFF`, a sign-extended result; the listing keeps the upper half of MACH (*secondary*, low). U-0182 asks the MAC.W question for the SH-2.
- **How it could be settled** — A test program on hardware: set S, preload MACH with a pattern, overflow with MAC.W and MAC.L in both directions, store MACH.
- **Current implementation choice** — MAC.W leaves MACH unchanged. MAC.L writes the sign-extended 48-bit result. Not a hack: both follow one of the two readings.
