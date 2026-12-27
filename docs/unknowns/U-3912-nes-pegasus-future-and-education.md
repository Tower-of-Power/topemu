---
system: nes
component: "Pegasus, Future Media and educational cartridge wiring"
question: "Which reset intervals, IRQ edges and pattern address lines do these boards use?"
impact: medium
impact_note: "Affects startup, split-screen timing and glyph selection"
filed_from: "[Board compatibility](../compatibility/nes.md) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3912 — Pegasus, Future Media and educational cartridge wiring

## Question and impact

When do the PRG latches leave reset, which events clock the scanline
counter, and how do the PPU strobes address pattern memory? A wrong
interval can skip the menu or move a screen split. A wrong plane or row
can corrupt text. The references below are numbered in each linked spec.

## Evidence and current model

- [Pegasus 104](../../crates/top-cart/src/nes/tier2/pegasus.rs) [1] reports
  an ignored write at M2 cycle 101077, with both registers held in reset
  by the RC network. The actual release time and spread are unknown.
  Hold both latches for 101078 ticks from power-on. Console reset leaves
  the latches and the timer alone. Use open bus for outer selections 5–7.
  Both board revisions may differ in how they decode those selections.
- [Future Media 117](../../crates/top-cart/src/nes/tier2/future_media.rs)
  [2, 3] agree on banks. Only [2] gives distinct latch and load roles.
  Model the MMC3-like scanline interval in [3] with the A12 filter in
  [4], one count per qualified rise while enabled. A loaded zero stays
  silent. At zero, hold the request until acknowledgement and wait for
  another load. Assume no aliases or side effects from $9000–9003,
  $A008–A00F, $F000 or the upper control bits. Clear only IRQ state on
  console reset.
- [PEC-586 257.2](../../crates/top-cart/src/nes/tier2/education.rs) [2]
  describes the A13 edge but does not distinguish reads and writes.
  Sample A9 and A0 even in normal mode, and substitute them for both
  reads and writes in monochrome mode. Save the tape output latch and
  hold the disconnected input low on D1. No tape transport is modelled.
  Leave $5400, $5500 and $5700 inactive. The Russian board has no
  documented register map in [2] and stays refused.
- [Subor Karaoke 514](../../crates/top-cart/src/nes/tier2/education.rs)
  [3] specifies work RAM absent from [1]. Infer the 8 KiB chip when
  omitted. Decode only $8000 and use the CIRAM page on A13 rise as in
  [5]. D6 clear means a vertical arrangement, hence horizontal mirroring.
- [C/E BASIC 560](../../crates/top-cart/src/nes/tier2/education.rs) [4]
  describes mirrored tables but shows A12 connected in Hongda mode 0.
  Use the mode-specific diagram and ordinary 8 KiB offsets on Subor in
  normal mode. Interpret Subor's A8 labels as the plane line A3 given
  the text and pin diagram. Capture shadow bytes on all writes with
  nametable A10 high. Latch on tile reads with A10 low, excluding
  attributes. Reset selects extended mode and retains RAM and tile data.

Other than the cited agreements, the register evidence is single-source.
Use uncontended writes, zero initial latches unless specified and
retention across console reset for 257 and 514.

## How to settle it

Measure PRG enables and latch outputs on both Pegasus revisions during
cold starts, late writes and console resets. On 117 vary the duration
of A12 lows independently of rendering, with separate latch and load
values of zero, one and two. Record IRQ during enable and acknowledgement.
Check data contention and aliases using opposing ROM and CPU values.
Trace the PEC tape ports and pattern RAM enables during monochrome
writes. Probe 514 work RAM and CIRAM select across scroll boundaries.
On both BASIC boards log CHR address and output enables while varying
A3, A8 and A12 independently and interleaving tile and attribute reads.
