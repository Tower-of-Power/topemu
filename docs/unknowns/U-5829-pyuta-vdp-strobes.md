---
system: pyuta
component: "TMS9918A interface"
question: "When do VDP select, CPU data sampling and release occur within a normal or stretched TMS9995 cycle?"
impact: high
filed_from: "[Pyūta Jr. board](../../crates/top-pyuta/src/lib.rs) ([Q10](../research/pyuta-jr/README.md#9-open-hardware-questions))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5829 — Pyūta Jr. video port strobe timing

- **Question** — When do VDP select, CPU data sampling and release occur within a normal or stretched TMS9995 cycle?
- **Why it matters** — Slot eligibility, fast writes, prefetched data and acknowledgement of a new frame depend on these positions.
- **What the references say** — TI [C, figs. 9–10] and [V, §2.1] describe each chip separately (official). The shared model [R1] fits overspeed and status windows to a Z80 reference 18 quarter dots after T2 begins. A no-wait Jr. cycle lasts only eight quarter dots. The MSX measurements do not establish the Jr. offsets.
- **How it could be settled** — AV1 should sweep adjacent writes, reads and frame polling with and without waits. Capture CLKOUT, DBIN, WE, both VDP enables, INT and the data bus. Separate the sample and release edges from VRAM service.
- **Current implementation choice** — Decode one PortAccess and keep the held reply. The machine supplies the timing reference. Exercise the shared chip at safe spacing in synthetic tests without assigning a Z80 phase to the board or shifting the raster.
