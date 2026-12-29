---
system: arcade
component: "ST-V Boot, low RAM and backup aliases"
question: "What drives the upper halves of the boot and low RAM windows and the unpopulated backup byte lane?"
impact: medium
impact_note: "POST, odd-byte persistence and alias probes"
filed_from: "[ST-V study](../research/stv/README.md) §2"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6041 — ST-V Boot, low RAM and backup aliases

**Question.** What drives the upper halves of the boot and low RAM windows
and the unpopulated backup byte lane?

**Why it matters.** A mirrored write may change live work RAM. An even-lane
value can change a word comparison without changing any saved cell.

**Evidence** ([source key](../research/stv/README.md#references))

M 1063–1068 and MS 219–233 (single-source) mirror low RAM and return zero on
even backup bytes. D 202–292 (single-source) instead repeats boot and
backup, leaves a gap at 00300000 and supplies FF on the even lane.

**How to settle it.** From high RAM, issue uncached byte and word pairs
separated by 80000 for boot, 100000 for low RAM and 10000 for backup. Use
reversible patterns in expendable RAM, vary preceding bus data and observe
selects to distinguish an alias from a floating lane.

**Current choice.** No ST-V driver yet. Start with D on the arcade board. Do
not change the retail decoder from this evidence.
