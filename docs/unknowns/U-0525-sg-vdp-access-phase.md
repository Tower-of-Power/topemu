---
system: sg1000 / sc3000
component: "SG VDP access slots"
question: "At which dot is each VRAM transfer or simultaneous status read serviced?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0525 · At which dot is each VRAM transfer or simultaneous status read serviced?

**Why it matters.** Raster-sensitive software can cross a transfer boundary, lose data or miss an interrupt.

**Evidence.** [TI data manual](https://peacockmedia.software/tms/TMS9918datasheet.pdf) §§2.1.5, 2.3 gives mode-dependent bounds and warns of missed frame flags (`official`). [Vermaelen](https://map.grauw.nl/articles/vdp-vram-timing/vdp-timing-2.html) reconstructs slots and identifies unresolved multicolour and sprite fetches (`single-source`). [VATT results](https://aoineko.org/msxgl/index.php?title=VRAM_access_timing) concern MSX hosts. None supplies the full SG/SC CPU-to-VDP phase relation.

**How to settle it.** Sweep paired reads and writes in one-clock increments against sync, capturing /CSR, /CSW, /RAS, /CAS, data and /INT in all modes including line borders, last active line and PAL blank. Test old/new buffer and same-edge acknowledgments.

**Current choice.** Use documented access bounds for conforming software. [HACK-0016](../hacks/HACK-0016-ti-vdp-access-phase.md) gates the provisional service, sprite and status phases in the standalone TI model. Exact overspeed, slot and coincident-edge outcomes remain unknown.
