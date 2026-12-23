---
system: tdo
component: "Reset ROM overlay decode"
question: "Which low-address reads mirror ROM at reset, which write drops the overlay, and does that store reach RAM? (Stage 2 contract settled: `0x0000_0000..=0x00FF_FFFF` write clears regardless of `MSYSBits` and forwards to decoded RAM; hardware confirmation open.)"
impact: high
impact_note: "determines the reset vector and when the firmware can first write RAM"
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1000 — Reset ROM overlay decode

- **Question** — Which low-address reads mirror ROM at reset, which write drops the overlay, and does that store reach RAM?
- **Why it matters** — Determines the reset vector and when the firmware can first write RAM.
- **What the references say** — The Opera Hardware Specification pp. 20–21 describes a ROM shadow over the low decode and a write to any address in the `00XXXXX` range (`0x0000_0000..=0x00FF_FFFF`) to remove it (official). Pinned Opera (`libopera/opera_arm.c:160–177,1993–2002,2128–2140`) shadows 48 MiB (`0x0000_0000..=0x02FF_FFFF`) and forwards the clearing DRAM write. MAME (`src/mame/misc/3do.cpp:393–405`) shadows 2 MiB and consumes the triggering write (single-source per model). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Capture address, write strobes, ROM select and RAM strobes through cold and warm reset. Compare stores at the first and last fitted bank and just outside DRAM.
- **Current implementation choice** — Mirror the selected 1 MiB ROM bank on reads across `0x0000_0000..=0x02FF_FFFF` while active. Clear the overlay on any CPU byte or word write in `0x0000_0000..=0x00FF_FFFF` regardless of the live `MSYSBits` layout (so writes to `0x0000_0000` always drop the overlay even before sizing completes), and forward that store to the `MSYSBits`-decoded physical RAM target if mapped and permitted by fences (Opera forwarding; non-CPU DMA always bypasses the overlay). Exact hardware clear boundaries and first-store RAM visibility remain open.
