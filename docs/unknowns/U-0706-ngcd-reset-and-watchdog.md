---
system: ngcd
component: "Neo Geo CD reset scope and watchdog threshold"
question: "Which state survives power, watchdog, reset pin and firmware restart, and what is the fitted watchdog threshold and reset-pulse duration?"
impact: medium
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0706 — Neo Geo CD reset scope and watchdog threshold

- **Question** — Which state survives power, watchdog, reset pin and firmware restart, and what is the fitted watchdog threshold and reset-pulse duration?
- **Why it matters** — The BIOS reset vector, Z80 hold, card continuity and reproducible timeouts rely on different lifetimes.
- **What the references say** — Geolith cold starts with zero arrays and models 3,244,030 master ticks, but some CD latch fields are omitted on reset and there is a separate hard-reset IRQ. NeoCD clears volatile RAM on reset and uses a roughly 135 ms timeout. MAME holds Z80 reset and halt on machine reset, and FBNeo only applies its frame watchdog to cartridge mode. The [watchdog wiki](https://wiki.neogeodev.org/index.php/Watchdog) marks its detailed timings unverified. These are single-source reset models and timing reports. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Compare cold boot, board reset, watchdog expiry and guest reset on the same board. Record reset/IRQ lines and retained RAM, mailboxes, mask registers and DMA state.
- **Current implementation choice** — Use the reset and retention policy in §3.1, with coherent Z80 hold and BIOS vectors before reset fetch. Keep firmware restart as guest behavior.
