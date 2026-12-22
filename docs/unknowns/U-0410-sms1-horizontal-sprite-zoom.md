---
system: sms
component: "SMS1 sprite zoom"
question: "For N=1…8 selected sprites at R1.D0=1, which SAT ranks double in width on the 315-5124?"
impact: medium
impact_note: sprite widths
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0410 — SMS1 horizontal sprite zoom by scanline occupancy

**Question.** For N=1…8 selected sprites at R1.D0=1, which SAT ranks double in width on the 315-5124?

**Why it matters.** A wrong width changes both displayed pixels and D5, including the two-sprite VDP revision detector.

**What the references say.** MacDonald describes four double-width sprites among eight. His forum reply applies the first-four rule to lower occupancy. SMS Power! instead gives the first max(0, N−4) matches. sverx’s two-sprite test first confirms vertical stretching, then probes X=0 and X=15 on the same line. Without horizontal doubling of sprite 0 there is no overlap, the expected SMS1 result. [Ryves identifies the linked animation as emulator output](https://benryves.com/journal/2889425). These are `single-source` accounts and a software expectation. No named-hardware sweep of N and rank was found in the cited sources. [MacDonald §10](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20Master%20System%20VDP%20documentation.txt), [forum clarification](https://www.smspower.org/forums/14795-NoEffectBitsOnVDPRegisters), [R1.D0 register note](https://www.smspower.org/Development/VDPRegisters), [two-sprite detector](https://github.com/sverx/SMSTestSuite/blob/985bc04fef6f3dc3c3450fbc84242676f241d316/main.c#L671-L698).

**How to settle it.** On an identified 315-5124 place N solid, horizontally separated sprites on one line. Start with N=2: MacDonald predicts both widen, while the occupancy rule predicts neither widens. At N=8 both rules widen the first four, so that case alone is inconclusive. Measure each width at N=1…8. Vary SAT order independently of X and insert inactive SAT entries. Repeat the two-sprite D5 probe, clear status between trials and use a 315-5246 as the full-zoom control.

**Current implementation choice.** Widen the first max(0, N−4) selected sprites on the 315-5124. Double the height of every selected sprite. SMS2 and GG double both dimensions for all selected sprites. The SMS1 width rule remains provisional. `VDP specification` (`crates/top-vdp/src/sms/mod.rs`).
