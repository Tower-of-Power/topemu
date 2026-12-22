---
system: tdo
component: "CD timing"
question: "What sector, DMA and interrupt cadence and timeout ranges apply per stock firmware and mechanism?"
impact: high
impact_note: boot and streaming timing
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1060 — physical sector cadence, FIFO/DMA service and BIOS timing

- **Question** — What readiness edges, FIFO watermarks, DMA grant/completion edges, and read/seek deadline ranges are observable for each stock firmware hash and drive revision? Which stock ROMs request 1× during boot, and which guest transfer cadences remain reliable?
- **Why it matters** — A buffered sector can drain much faster than the mechanism can acquire the next one. Conflating the two changes boot polling, audio streaming and completion order.
- **What the references say** — The [Panasonic FZ-1 Technical Guide](https://3dodev.com/_media/documentation/manuals/panasonic_fz-1_-_technical_guide_us.pdf) specifies a 32 KB buffer, 1× and 2× support and a 4 MB/s burst (official). The [archived Portfolio MEI and LCCD drivers](https://github.com/trapexit/portfolio_os/tree/bee7b0c8e4287083c73cb5497b658880c9e7af8e/src/app/oper) use different driver and timeout models (official, vendor source). Opera's compensated scheduling and MAME's frame timer differ (single-source for each). See drive notes 2 and 7 for exact references.
- **How it could be settled** — Blocked on hardware. Record command writes, status/data/media edges, FIFO and DMA service and arrival times on cold boot and normal sustained reads with known-good data and audio discs. Record the drive/board revision and BIOS SHA-256. Use emulated timing sweeps separately to establish compatibility limits, including idle intervals and backpressure, while keeping CPU speed stock.
- **Current implementation choice** — Spec only. D5 uses a 2× native data ceiling with meaningful guest 1× requests and independent buffered service. Any higher rate is an enhancement. The per-ROM deadlines and edge timings are unqualified.
