---
system: ngcd
component: "Neo Geo CD DMA arbitration, cycle cost and completion edge"
question: "When does the DMA own the 68000 bus, when are stores visible, and which edge sets decoder flags or raises a board IRQ?"
impact: medium
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0709 — Neo Geo CD DMA arbitration, cycle cost and completion edge

- **Question** — When does the DMA own the 68000 bus, when are stores visible, and which edge sets decoder flags or raises a board IRQ?
- **Why it matters** — A wrong DMA cost/ordering can appear to work in menu boot yet fail sustained streaming, raster and state continuity.
- **What the references say** — Sanyo ENN3411B documents bus request, grant, grant acknowledge and DMA cycle active pins (official for LC8953). Geolith runs transfers inside the start write and sets a decoder transfer-end flag without a 68000 IRQ. MAME has per-mode idle placeholders and no functional idle charge, and suppresses a separate completion interrupt in its decoder transfer handler. NeoCD updates the busy flag without setting Geolith's transfer-end flag. The [LC8953 wiki](https://wiki.neogeodev.org/index.php/LC8953) mentions a completion IRQ without a named-board trace. These are single-source per reference. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Trace BR, BG, BGACK, AS, UDS, LDS and DTACK, decoder pins and IPL around one-word and sector-length transfers on each controller family. Include a concurrent VBlank and a decoder completion. The test design below gives the full plan.
- **Current implementation choice** — Use Geolith synchronous visibility, writes before decoder completion, and then clear busy. ADR-0016 cost revision 1 reserves the 68000 bus for four clocks per modeled access after the atomic start. [HACK-0023](../hacks/HACK-0023-ngcd-atomic-dma.md) gates this provisional timing and records the hardware measurement issue.

## Test design

Status: queued in the
[hardware lab queue](HARDWARE-LAB-QUEUE.md#neo-geo-cd-ngcd). No Neo Geo CD
board is available to the project, so issue #267 stays open until a capture
exists.

**Boards.** Use at least one LC8953 board (front loader or early top loader)
and one LC98000 board (late top loader). Add CDZ when its controller package is
identified ([U-0700](U-0700-ngcd-board-and-late-top-firmware.md)). For each
board, record the PCB marking, the controller marking and the SHA-1 of the
system ROM.

**Guest program.** Write a synthetic 68000 program loaded from a CD-R. Author
it for this test. It must not contain firmware or game code. The program
starts each transfer from program RAM, then writes a marker word to a fixed
program RAM address so the analyser can trigger on that store. Cover every
mode in the ADR-0016 cost table:

1. a one-word transfer of each mode, to program RAM and to each upload target
   that accepts it, including the narrow (byte-lane) destinations;
2. an armed 1,024-word decoder copy ($FFC5) and a decoder expansion ($FC2D),
   ending in a decoder transfer end;
3. the sector-length copy again with its start placed so that VBlank is raised
   during the transfer;
4. the same programs with the source and destination addresses moved, to
   separate setup cost from per-access cost.

**Signals.** Capture BR, BG, BGACK, AS, UDS, LDS, R/W, DTACK, IPL0–2 and
A1–A23 and D0–D15 on the 68000. Add the decoder interrupt and transfer-request pins. Use
the 68000 clock as the sample reference.

**What to read from the capture.**

- Start cost: clocks from the start-strobe DTACK to the first BR, BG and BGACK
  edge.
- Per-access cost: AS-to-AS spacing and DTACK waits for each access kind.
- Write visibility: the order of destination strobes, and whether a 68000 read
  issued right after BGACK is released sees every written word.
- Completion: which edge clears the busy flag, sets the decoder transfer-end
  flag, or changes IPL. This settles whether there is a separate completion
  interrupt.
- VBlank: when a VBlank raised during the transfer is acknowledged, and
  whether its IACK cycle waits for the bus release.

**Self-measuring fallback.** Without an analyser, the same program can read
the LSPC raster line from LSPCMODE ($3C0006) just before the start strobe and
again after the hold ends. One line is 768 68000 clocks. Revision 1 predicts a
hold of 12,288 clocks (16 lines) for the 1,024-word $FFC5 copy. A line-count
delta therefore tests the sector-length cost, but it cannot resolve one-word
transfers or edge order. The program can also log which interrupt vectors run
after a transfer, to check for a separate completion interrupt.

**Record.** Board and firmware hash, signal edge list per case, destination
read-back and observed data order. Then revise the ADR-0016 cost table as
revision 2 and requalify the affected data rates (ADR-0016, U-0725). Retire
HACK-0023 if the capture supports a per-access model.
