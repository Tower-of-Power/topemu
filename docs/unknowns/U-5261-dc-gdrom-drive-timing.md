---
system: dc
component: "GD-ROM drive"
question: "How long do spin-up, seeks, sector reads and the intervals between packet phases take on hardware?"
impact: medium
impact_note: "loading times, streaming audio and video, programs that poll the status"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5261 — GD-ROM drive: timing and status phases

- **Question** — Spin-up time, seek time as a function of distance, the read rate across the disc (constant angular velocity), the delay from command to the first data request, and the delays between the phases of a command.
- **Why it matters** — Streaming titles depend on the read rate; boot code polls the status register.
- **Drive specifications** — Sega, *Dreamcast / Dev.Box System Architecture* §4.1.1 p. 218 (`official`), specifies 4× in the normal area, 6–12× at 2,000 rpm in the high-density area and at most 250 ms for one-third-stroke access. That bound alone does not give a seek curve.
- **What the references say** — [Drive timing and pinned sources](../../crates/top-gdrom/src/lib.rs). Sega SPI §§5–7 and the mode settings on p. 47 settle phase order, the 400 ns BSY assertion bound and the default 180 s idle timeout (`official`). Speed codes 1–7 are optional. Which settings work, the speed curve and the time to DRQ remain `unknown`. Flycast in strict mode allows 20 ms for a positioned seek or stop. Its normal DMA pacing changes at 10,240 bytes remaining. WashingtonDC delays PIO by 1/1024 s. Each is `single-source`. Neither supplies a measured spin-up time.
- **How it could be settled** — Timestamp the sixth word, each DRQ or DMA request, DSC and the two interrupts on a console. Compare warm sequential reads at inner and outer tracks with equal-size reads after standby and after short and long seeks. Repeat for each speed setting. Measure G1 separately (U-5244).
- **Current implementation choice** — `top-gdrom::timing` (GD-08) supplies deterministic integer nanosecond durations for each `Wait` and `Motion` phase, and `top-machine-dc` (`schedule.rs`) converts them to board ticks: 1 ms for reset, 100 µs for packet decode, 10 µs for command/block/status handoffs, 1,000 ms for cold spin-up with TOC read, 800 ms for standby wake, 80 ms head settle plus a square-root sled travel curve up to 220 ms at full stroke (~207 ms at one-third stroke, within the 250 ms official bound) plus 150 ms when crossing the GD-ROM density boundary at FAD 45,150, 4× (300 sectors/s) in single-density areas, 6–12× CAV (450–900 sectors/s by spiral radius) in the GD-ROM high-density area capped by the `SetMode` speed setting, and ATA transfer-mode pacing for 32-byte G1 DMA bursts.
