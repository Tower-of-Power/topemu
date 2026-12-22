---
system: sg1000 / sc3000
component: "SG VDP access slots"
question: "Do the published slot, overspeed and status-read timings hold on Sega's boards?"
impact: medium
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0525 · Do the published slot, overspeed and status-read timings hold on Sega's boards?

**Why it matters.** Raster-sensitive software can cross a transfer boundary, lose data or miss an interrupt.

**Evidence.** [TI data manual](https://peacockmedia.software/tms/TMS9918datasheet.pdf) §§2.1.5, 2.3 gives mode-dependent bounds and warns of missed frame flags (`official`). [Vermaelen](https://map.grauw.nl/articles/vdp-vram-timing/vdp-timing-2.html) and Cega derive the same Graphics and Multicolour slots from a TI diagram (`single-source`). [Overspeed tests](https://github.com/openMSX/openMSX/blob/eb9a806e65/doc/internal/tms99x8-too-fast-writes/README.md) on a TMS9928A and a TMS9918A give the outcome of writes and reads that come too soon, and a [polling test](https://github.com/openMSX/openMSX/blob/70d92a8155/doc/internal/vdp-status-race/msx1/README.md) gives the width of the window in which a status read loses F (`hw-measured` on MSX machines). [VATT](https://aoineko.org/msxgl/index.php?title=VRAM_access_timing) found no write errors at 27 T-states on 17 MSX1 machines (`hw-measured`). No result comes from an SG-1000 or SC-3000.

**Still open.**

1. The position of the slots relative to sync, in every mode. The two reconstructions disagree on the text and refresh slots during horizontal blanking.
2. The position of the lost-flag window relative to the frame edge, and any result for a TMS9929A.
3. A request that finds a waiting request of the other kind, and an address or DRAM-organization change while a request waits.
4. The dots at which the sprite scan and coincidence update the status.

**How to settle it.** On an identified SG-1000 (TMS9918A) and a PAL SC-3000 (TMS9929A), record the board, chip marking and date code.

- *Self-measuring ROM (items 2, 3 and part of 1).* Synchronize to F by polling, then shift a pair of accesses across the line and across the frame edge with a NOP and `INC` delay ladder. The CPU and VDP share a clock on NTSC boards, so the reachable grid is half a dot. Fill VRAM with a marker, issue the pair 12 to 31 T-states apart, read back slowly and count the four outcomes (both stored, first byte replaced, second address unwritten, both). Repeat for write/write, read/read, write/read, read/write, and for a control pair after a write, in all four modes and with the display off. For F, count lost frames per 1000 waits against the position of the read. Show the counts on screen with a checksum, because SG cartridges have no save RAM.
- *Logic analyser (items 1 and 4).* Capture /CSR, /CSW, /RAS, /CAS, the VRAM address bus, composite sync and /INT over lines 190 to 193, the last two lines of the field and one active line per mode. The address of each cycle identifies name, colour, pattern, sprite and CPU cycles.

**Current choice.** S-SG-VDP (`crates/top-vdp/src/ti.rs`) uses the published slots and measured MSX results and names the project conventions for items 3 and 4. This model replaced [HACK-0016](../hacks/HACK-0016-ti-vdp-access-phase.md).
