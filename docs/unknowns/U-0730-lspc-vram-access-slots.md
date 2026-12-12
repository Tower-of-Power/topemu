<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0730 — CPU VRAM access slots on CD

- **Question** — Which slow and fast VRAM slots accept a CPU access on GRC and GRZ, and what happens to early reads or overlapping writes?
- **Why it matters** — Timed SCB and fix updates can expose stale reads or dropped writes.
- **What the references say** — [SNK, Hardware pp. 7–8](https://www.neogeodev.org/NG.pdf#page=9) gives 12- and 16-cycle safe spacings (official). [Rendering logic](https://wiki.neogeodev.org/index.php?title=Rendering_logic&oldid=9273) sketches shared CPU slots (single-source (NeoGeo Development Wiki)). `ref: Geolith@b165a0df:src/geo_lspc.c:441-470` has immediate access and `ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:76-97` prefetches immediately (single-source each). The actual CD phase and failure rules are unknown.
- **How it could be settled** — Sweep the address-to-read and data-to-data intervals independently through an active line and VBlank. Read back alternating marker words in both VRAM zones and capture the CPU strobe against sync on each ASIC.
- **Current implementation choice** — Immediate Geolith word effects with no extra wait or dropped-write model inside the populated address range. See [§1.1](../specs/neogeo/lspc.md#11-cpu-spacing-and-video-visibility).
