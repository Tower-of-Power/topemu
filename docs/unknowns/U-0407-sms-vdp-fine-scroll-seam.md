---
system: sms / gg
component: "Fine scrolling"
question: "What selects the palette entry for each exposed leading pixel with R0.D5 clear and R8 fine displacement nonzero?"
impact: medium
impact_note: screen edges
filed_from: "SMS specs"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0407 — Uncovered pixels at the left of a scrolled line

**Question.** What selects the palette entry for each exposed leading pixel with R0.D5 clear and R8 fine displacement nonzero? Which column first inhibits vertical scroll at the other edge when R8 is nonzero?

**Why it matters.** Titles without left-column masking can show a seam which follows stored patterns or palette changes.

**What the references say.** MacDonald §9 mentions backdrop or sprite pattern leakage (single-source). sverx's probe implicates both palette-zero entries and pattern data near $2000. MAME's SMS candidate selects between entries 0 and 16 using a bit from tile $100 and a different rule on MD (single-source). No comparative trace covering all variants was found. [MacDonald](https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20Master%20System%20VDP%20documentation.txt), [Left-edge tests](https://www.smspower.org/forums/15653-CommunityEffortRequestHelpDiscoverHowTheVDPHandlesTheLeftmostPixelsWhenScrolling).

For the right-hand lock, MacDonald §9 and MAME compare the rendered column index, while ares compares a horizontally scrolled coordinate (`single-source` for each model). [MAME scroll logic](https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L1048-L1083), [ares scroll logic](https://github.com/ares-emulator/ares/blob/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ms/vdp/background.cpp#L80-L88).

**Implementation evidence.** [`ref: mamedev/mame@14a711c3e117:src/devices/video/315_5124.cpp:962-1008`](https://github.com/mamedev/mame/blob/14a711c3e117de935c521f6d4645c94fc03bbfc4/src/devices/video/315_5124.cpp#L962-L1008).

**How to settle it.** Sweep R8 from 1 to 7, vary one bit at a time in tile $100 and separately move sprite 0's pattern. Give both palette-zero entries and the backdrop distinct colours. Capture all leading dots without overscan on SMS1, SMS2 and PBC. To locate the opposite lock boundary, use uniquely coloured rows, R9 nonzero and R0.D7 set. Vary coarse and fine R8 independently.

**Current implementation choice.** For the SMS2 demo, fill the uncovered background run with entry 0 or 16. Use the tile $100 selector in the cited model, pattern plane 1, bit 3, from the preceding source tile line modulo eight. A set bit selects 16. Composite eligible sprites normally. Native GG crops this run. For both demos compare the rendered tile column to 24 for the right lock, including the fine displacement of that column. `VDP specification` (`crates/top-vdp/src/sms/mod.rs`).
