---
system: saturn
component: "CPU bus"
question: "How closely do Saturn device charges match hardware, especially SDRAM fills, buffered writes and refresh collisions?"
impact: high
impact_note: "speed of both main processors"
filed_from: "[board](../../crates/top-saturn/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4804 — Access time of each device on the Saturn CPU bus

- **Question** — Which 8, 16 and 32-bit charges and 16-byte fill totals differ on a console? How do A-bus wait inputs, VDP2 slots, successive writes, a change of processor and refresh affect them?
- **Why it matters** — The access times set the speed of both main processors and so the length of every software loop.
- **What the references say** — [R-04, processor access costs](../research/saturn/bus-costs.md#processor-access-costs) gives the per-width estimates and sources. Sega ST-210 pp. 5, 9–10 removes preread, specifies long reads on A and B and corrects refresh enable (official). Hitachi pp. 161, 164 describes the SDRAM burst. Mednafen charges seven clocks for a high RAM fill and zero extra for SMPC (single-source). Ymir times a miss as one access of the requested width. MiSTer groups SMPC with ROM for waits. The hardware costs remain unknown.
- **How it could be settled** — Time repeated legal accesses from cached code with the peer idle. Compare cold lines, hits and four cache-through reads, then vary spacing after stores, A-bus settings, video slots and phase against refresh. Record board revision and clock mode.
- **Current implementation choice** — The board uses R-04 T1, including separate B-bus and high RAM write delays. It charges four full reads per line, hence 28 clocks in high RAM. It still models the withdrawn preread option and has no periodic collision charge.
