---
system: 32x
component: "SH7604 DIVU undocumented result window"
question: "Are FFFFFF18/1C result latches or direct DVDNTH/DVDNTL aliases? Does writing 1C start division? Do they stall while busy? Does FFFFFF20–3F mirror 00–1F for reads, writes, supported widths and start detection? What are alias overflow results, narrow-access effects, and the interrupt transition when OVFIE is enabled with OVF already set?"
impact: unrated
---
# U-0536 — SH7604 DIVU undocumented result window

- **Question:** Are FFFFFF18/1C result latches or direct DVDNTH/DVDNTL
  aliases? Does writing 1C start division? Do they stall while busy? Does
  FFFFFF20–3F mirror 00–1F for reads, writes, supported widths and start
  detection? What are alias overflow results, narrow-access effects, and the interrupt transition when OVFIE is
  enabled with OVF already set?
- **Why it matters:** The reported Virtua Racing Deluxe projection failure
  reads FFFFFF1C. A completed quotient read is useful independently of the
  unresolved write/start and busy behavior. A full direct-alias implementation
  would commit to behavior the cited manual does not establish.
- **What the references say:** **Official:** Hitachi SH7604 Hardware Manual,
  ADE-602-085C Rev.4.0, [public copy](https://antime.kapsi.fi/sega/files/sh7604.pdf),
  table 10.1 p.289 lists only offsets 00–14. Sections 10.3–10.4 pp.292–294
  specify 39 normal clocks, six overflow clocks, busy-access stalls and
  partial/saturated overflow results for documented registers. They do not
  document these aliases or exact partial bit patterns. **Single-source
  emulator observations:** Ymir keeps distinct result shadows, does not start
  on writes to 1C, and mirrors 20–3F. ares directly aliases H/L and starts on
  1C writes. PicoDrive copies completed results to 18/1C, does not start on
  1C writes, and uses separate storage at 20–3F. The full immutable citations
  and per-event comparison are in the [spec](../../crates/top-sh7604/src/peripherals.rs).
  Completed-result equality is **consensus**; the adopted direct-alias behavior is **single-source (ares)**; Ymir diverges.
  Mirror decoding remains **single-source (Ymir)**. These are not hardware measurements. No published run on
  named hardware settling the disputed cases was found in the manual,
  Ymir DIVU tests, PicoDrive peripheral source or targeted web searches for
  DVDNTUH/DVDNTUL and SH-2 division aliases. Ymir test expectations without
  a published run are not hw-measured evidence.
- **How it could be settled:** Run the spec's synthetic program matrix on a
  named 32X and/or SH7604 board. Seed results, change operands without start,
  write 18/1C and mirror addresses separately, sweep early accesses, then
  exercise overflow with OVFIE both ways. Publish program hash and raw runs.
  Probe widths separately. Record OVFI after late OVFIE enable separately
  from result-register tests. A Saturn result should identify its processor
  and not silently become evidence of 32X bus timing.
- **Current implementation choice:** Under the owner's designated 32X reference
  ruling (2026-12-09), follow ares for the disputed alias semantics:
  **single-source (ares); Ymir diverges**. Offsets 18/1C directly alias H/L;
  writing 18 updates H without starting, while writing 1C starts 64÷32 like
  14. Completed results, including overflow results, are therefore visible
  through both address pairs. Use the immutable ares citation A in the
  [spec](../../crates/top-sh7604/src/peripherals.rs).
  Keep the adopted 20–3F mirror with identical widths and side effects.
  Apply H's busy stall and extra read-cycle rule to the entire decoded
  window. This timing coverage is an explicit inference from the adopted
  decode and H's rule: the sampled references compute immediately and do
  not prove a timed alias stall. OVFI follows OVF AND OVFIE, including late
  enable, as in Ymir. The spec supplies a complete implementation choice;
  this U-entry tracks hardware confirmation, not a blocking decision.

Exact intermediate bit patterns remain [U-0046](U-0046-sh2-divu-intermediate-and-timing-vectors.md); normal rounding/sign remain [U-0184](U-0184-sh2-divu-rounding-and-remainder-sign.md).
