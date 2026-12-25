---
system: pippin
component: "Pippin video"
question: "What are the weights of the convolution filter on interlaced output, which depths use it, and how is it switched?"
impact: medium
impact_note: "the television picture"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5041 — Convolution filter

- **Question** — What are the weights of the convolution filter on interlaced output, which depths use it, and how is it switched?
- **Why it matters** — The television picture.
- **What the references say** — Apple documentation of the period describes a vertical filter against interline flicker. *MacTech* documentation of Apple's earlier *Macintosh Display Card 8•24 GC* (`secondary`, read via search extract 2026-12-25) states that Apple convolution averages each scan line with the line immediately above it and the line immediately below it, and applies only in indexed modes (1 to 8 bpp), not 24-bit direct RGB. Whether Taos (`343S0153`) uses the same three-line kernel weights or supports 16-bit modes is not documented in those extracts. Apple's technical notes, as reproduced on a wiki, list "horizontal and vertical video convolution" and print the driver header `PippinVideo.h` (`PPBD-JSEF002`). The driver has four scan modes: progressive, interlaced, interlaced with convolution, and interlaced with convolution and scaling. The sample program allows the first with a VGA display only and the other three with a television only. So software switches the filter, and interlaced output without it exists. The notes give no weights, no depths and no registers. ClassicMac `980eb68d` has no filter.
- **How it could be settled** — Research ticket R-DOCS; a patent search for the filter.
- **Current implementation choice** — Not implemented. Only the progressive frame is produced.
