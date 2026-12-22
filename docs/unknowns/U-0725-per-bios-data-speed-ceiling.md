---
system: ngcd
component: "CD speed ceiling"
question: "What is the highest sustainable data rate per firmware hash and board?"
impact: high
impact_note: "gates unpaced above-native speed options"
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0725 — per bios data speed ceiling

- **Question** — What is the highest sustainable data rate with realistic DMA, IRQ blocking and copy cost for each firmware hash on each supported board?
- **Why it matters** — Exposing an unqualified speed risks missed IRQs, overwritten cache data or silent load corruption.
- **What the references say** — `ref: geolith@b165a0d:src/geo_cd.c:1759-1815` establishes normal speed scheduling (single-source (Geolith)). `ref: fbneo@c6e0c69:src/burn/drv/neogeo/neo_run.cpp:4929-4933` schedules a higher compatibility rate (single-source (FBNeo)). The owner FMV benchmark uses MAME CDZ at 75/s (single-source (owner, emulator-measured)). No source measured a universal BIOS ceiling. Geolith runs its Universe BIOS system type at the CDZ 2× rate on every board (`ref: geolith@b165a0d:src/geo_cd.c:231-234`), so its Universe traces on front and top loaders are not a native-speed reference for those boards.
- **How it could be settled** — Use numbered sectors, exact byte hashes and phase sweeps with stock BIOSes and enhancements off. Record publication, ack, transfer and copy latency, then stress full ring, missed IRQ and paced backpressure separately at each candidate rate.
- **Current implementation choice** — The board/BIOS allowlist qualifies unpaced 1.25× and 1.5× against DMA revision 1. The unpaced 2× probe failed on stock CDZ (reference 746). The [ADR-0016 amendment](../adr/0016-neo-geo-cd-family.md#amendment--flow-controlled-fast-cd-2026-12-12) offers 2×, 4×, 8× and Max with guest flow control. Their results cannot establish an unpaced ceiling.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
