---
system: psx
component: graphics
question: "How do palette reads and cached textures behave when GPU-2 selects the unwired video memory bank?"
impact: low
impact_note: "diagnostics enabling 2 MiB addressing on retail consoles"
filed_from: "[GPU note 18](../../crates/top-psx-gpu/src/lib.rs) (#2805)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4528 — GPU-2 texture reads from the unwired bank

- **Question** — Does GP1(09).0 also gate palette row bit 9, and can a previously cached colour survive selection of an absent bank?
- **Why it matters** — Drawing an indexed texture could expose the underlying picture, use a stale colour or sample the low half of video memory.
- **What the references say** — [PSX-SPX, GPU](https://psx-spx.consoledev.net/graphicsprocessingunitgpu/) gives GPU-2 a ten-bit palette row and describes textures disappearing for a high page with GP1(09).0 set on retail boards. Confidence is high for the field width and medium for the missing page. The palette and cache cases are unspecified. GPU-0 has only nine palette row bits and no bank switch.
- **How it could be settled** — Draw direct and indexed textures on a retail late PU-8. Vary the page and palette high bits independently before and after toggling GP1(09), with and without a cache flush. Read back the pixels and time the ready signal.
- **Current implementation choice** — An absent page, or an absent palette for indexed textures, produces no pixels or cache accesses. Ordinary span costs still apply. The mode leaves transfer and display addresses alone.
