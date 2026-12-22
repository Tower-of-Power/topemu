---
system: pcfx
component: "HuC6271 (RAINBOW)"
question: "Can the ports be read back, what does offset 0x14 do, and when does a write to scroll, control or the null colour take effect?"
impact: low
impact_note: "diagnostics and mid-frame writes"
filed_from: "[HuC6271 specification](../../crates/top-huc6271/src/lib.rs) and the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs) (issue #660) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1739 — Rainbow port map and write timing

- **Question** — Can the ports be read back, what does offset 0x14 do, and when does a write to scroll, control or the null colour take effect?
- **Why it matters** — Raster effects that change scroll or control during a field depend on the latch point.
- **What the references say** — The reference decodes writes only, stores offset 0x14 with no effect and uses scroll and control at the start of each line (ref). No manual for the chip is known. Pinned citations are in the [HuC6271 specification](../../crates/top-huc6271/src/lib.rs).
- **How it could be settled** — Probe reads of 0x200..0x2FF and write the registers at known positions of a line on a console.
- **Current implementation choice** — Reads return 0; scroll and control are sampled at line start; the null colour is taken at decode time.
