---
system: nes
component: "Huang-1, Huang-2, BMW8544 and EJ-006-1"
question: "Which latches receive overlapping writes and which IRQ phases survive mode switches and reset?"
impact: medium
impact_note: "Affects program banks, tile selection and interrupt timing on six unlicensed board variants"
filed_from: "[Board specifications](../../crates/top-cart/src/nes/tier2/huang.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3911 — Gouder bank selection, Flying Star read strobes and EJ-006-1 IRQ

## Questions and impact

Can a supervisor write change a bank in the outgoing controller? Does
a masked interrupt advance while another controller is selected? Which
writes reach the Flying Star latches? A different answer can change the
next instruction, the character data for a sprite or the line of a split.

## Evidence and current model

Numbers refer to the [module references](../../crates/top-cart/src/nes/tier2/huang.rs).
The register descriptions are single-source. The header database [1]
establishes ROM populations only.

- SL-1632 [3] reports conflicting observations about register aliases
  and mirroring. Start in VRC2 mode and decode $8000, $9000, $A000 and
  $A131 exactly. Only the VRC2 mirroring latch drives CIRAM. A write to
  $A131 also reaches the outgoing MMC3 RAM control. Apply the three PAL
  outputs to the physical PPU ranges in both modes.
- SOMARI-P [2] describes separate controller states, MMC3 startup, a
  VRC2 CHR preset and the W/P serial reset distinction. Freeze the MMC3
  counter, pending request and A12 filter while disconnected. Use the
  standard IRQ revision [6]. Extend the $FF CHR preset to SL-1632 and
  use the standard unpopulated VRC2 D0 latch [4] on both designs. These
  pin connections on the clones need confirmation.
- Interpret Huang-2's 8 KiB numbering [2] as discarding bit 0 when
  selecting a 16 KiB pair. Whether odd values can select an unaligned
  pair is unknown. Retain the serial state on selection as on P, and
  use the standard serial write holdoff [5] on all three variants.
- BMW8544 [7] leaves the effect of clearing index bits 7 and 6 open.
  Keep the documented CHR mapping in all cases. With $A001 bit 7 set,
  assume bit 6 blocks index writes but allows a read to transfer the
  last write. No RAM is fitted. The read itself leaves the bus open.
- EJ-006-1 [8] specifies the two count bytes and the five-per-four
  divider. Treat the bytes as a reload latch, with the first subtraction
  four M2 edges after start. Assert once on reaching or crossing zero,
  including the first subtraction from a zero preset. Both stop and
  restart acknowledge the line.
- Use uncontended writes, header H/V mirroring, zeroed unspecified
  latches and MMC1 control $0C. Console reset retains banking, serial
  data and the mode. Clear IRQ state and the serial write holdoff.

## How to settle it

On each Huang revision, write distinct VRC2 and MMC3 banks and trace
PRG and CIRAM pins while sweeping $8xxx–$Axxx. Switch out of MMC3 with
a partial A12 low interval and again with a pending interrupt. Switch
back after several scanlines and measure the next IRQ. Interrupt a serial
load after two bits, then test odd PRG numbers and consecutive writes.
On BMW8544 vary the top index bits and the two RAM enables independently,
sampling CHR pins before and after a CPU read with known bus contents.
On EJ-006-1 measure M2 to IRQ for presets 0, 1, 5, 6 and 256, overwriting
one byte mid-count. Repeat across warm resets and cold starts.
