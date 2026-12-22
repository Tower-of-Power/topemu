---
system: ngcd
component: "Neo Geo CD no-media and lid-open board responses"
question: "What register bits, status progression, IRQ cadence and transition timing does each board produce with the lid open, empty closed or a disc already inserted?"
impact: high
impact_note: "no-disc boot"
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0711 — Neo Geo CD no-media and lid-open board responses

- **Question** — What register bits, status progression, IRQ cadence and transition timing does each board produce with the lid open, empty closed or a disc already inserted?
- **Why it matters** — The LLE BIOS must reach its player before the full data path is available.
- **What the references say** — Geolith reports closed-lid configuration constants and initializes its mounted-disc path to stopped. Its frontend requires a disc. NeoCD hardcodes model-specific closed-lid polarity, and MAME substitutes a closed region value. The [SNK top-loader manual](https://media.gamemedium.com/Neo-Geo-CD-Manual-Consall.pdf) shows the menu before disc insertion (official for UI). Exact empty/open link replies are unknown. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Capture the startup bus across power-up with closed-empty, open-empty, and mounted media, and open/close during menu idle. Record PCB, firmware SHA-1 and duration to the first usable menu.
- **Current implementation choice** — Closed-empty and open report idle with zero tracks (system.md §6.1, same policy as cd.md). This question overlaps [U-0716](U-0716-mechanism-states-and-boot.md), which owns the drive packet-level state machine; settle both with one capture.
